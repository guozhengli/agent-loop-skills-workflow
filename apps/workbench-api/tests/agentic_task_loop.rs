use serde_json::json;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

use workbench_api::agent::adapter::{
    ActionClass, ActionRequest, AdapterAvailability, AgentAdapter, AgentAdapterError,
    AgentEventSink, AgentProposal, DecisionClass, IterationResult, IterationResultStatus,
    MaterialAgentDecision,
};
use workbench_api::agent::codex_cli::{CodexCliAdapter, CodexCliConfig};
use workbench_api::agent::events::AgentEvent;
use workbench_api::agent::fake::{
    FakeIteration, ScriptedFakeAdapter, ScriptedReviewer, ScriptedVerificationRunner,
};
use workbench_api::agent::task_context::{IterationContext, ReviewContext};
use workbench_api::db::repositories::{
    DeliveryPlanRepository, DemandRepository, LoopContractRepository,
    PolicyAcknowledgementRepository, PolicyPresentationAcknowledgementRepository,
    ProjectRepository, SystemLoopPolicyRepository, SystemPolicyPresentationRepository,
};
use workbench_api::db::{Database, DbError};
use workbench_api::domain::acceptance::{ReviewerFinding, ReviewerFindingSeverity};
use workbench_api::domain::discovery::{
    DiscoveryCheckpoint, DiscoveryDomainResolution, DiscoverySessionStatus, NewDeliveryPlan,
    NewDiscoveryStory, NewDiscoveryTask, REQUIRED_DISCOVERY_DOMAINS, REQUIRED_READINESS_GATES,
};
use workbench_api::domain::ids::{DiscoverySessionId, ProjectId, TaskId};
use workbench_api::domain::task::TaskStatus;
use workbench_api::orchestration::coordinator::LoopCoordinator;
use workbench_api::orchestration::disposition::CoordinatorDisposition;
use workbench_api::orchestration::reviewer::{
    ChangeReviewer, ReviewError, ReviewerResult, ReviewerStatus, VerificationResult,
    VerificationRunner,
};
use workbench_api::policies::demand_discovery::bundled_policy;
use workbench_api::policies::presentation::bundled_presentation;
use workbench_api::services::contract_service::ContractService;
use workbench_api::services::discovery_service::DiscoveryService;
use workbench_api::verification::runner::LocalVerificationRunner;

#[test]
fn coordinator_repairs_a_routine_verification_failure_without_user_input() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = ScriptedFakeAdapter::new(vec![
        FakeIteration::new(
            AgentProposal::new(
                "Implement the bounded change",
                vec![
                    ActionRequest::new(ActionClass::ModifyProjectFiles, "src/feature.rs"),
                    ActionRequest::new(ActionClass::RunVerification, "cargo test"),
                ],
            )
            .with_material_decision(MaterialAgentDecision::new(
                DecisionClass::Autonomous,
                "implementation_order",
                "Implement the smallest testable file change first",
                "The confirmed boundary delegates routine implementation order",
                "contract.decision_boundary.autonomous_decisions",
            )),
            IterationResult::changed("workspace-v1", vec!["src/feature.rs"])
                .with_summary("Implemented the first bounded version and requested verification"),
        ),
        FakeIteration::new(
            AgentProposal::new(
                "Repair the observed test failure",
                vec![
                    ActionRequest::new(ActionClass::RepairVerificationFailure, "src/feature.rs"),
                    ActionRequest::new(ActionClass::RunVerification, "cargo test"),
                ],
            )
            .with_material_decision(MaterialAgentDecision::new(
                DecisionClass::Autonomous,
                "routine_repair",
                "Repair the deterministic verification failure in the same module",
                "The contract allows bounded repair without user approval",
                "contract.allowed_actions",
            )),
            IterationResult::changed("workspace-v2", vec!["src/feature.rs"])
                .with_summary("Repaired the failing behavior inside the confirmed boundary")
                .with_change_summary(
                    "Updated src/feature.rs to satisfy the failing acceptance check",
                )
                .recommending_completion(),
        ),
    ]);
    let mut verifier = ScriptedVerificationRunner::new(vec![
        VerificationResult::failed("test_failure", "one deterministic test failed"),
        VerificationResult::passed("all deterministic checks passed"),
    ]);
    let mut reviewer = ScriptedReviewer::new(vec![
        ReviewerResult::changes_requested(vec!["Resolve the failing acceptance check"]),
        ReviewerResult::approved("changes match the frozen Source of Truth"),
    ]);

    let outcome = fixture
        .coordinator
        .run_task(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Passed);
    assert_eq!(outcome.iterations, 2);
    assert_eq!(reviewer.reviewed_source_file_counts(), &[7, 7]);
    assert_eq!(reviewer.reviewed_prior_findings().len(), 2);
    assert!(reviewer.reviewed_prior_findings()[0].is_empty());
    assert_eq!(
        reviewer.reviewed_prior_findings()[1][0].message,
        "Resolve the failing acceptance check"
    );
    assert_eq!(
        reviewer.reviewed_prior_findings()[1][0].criterion,
        "legacy_reviewer_finding"
    );
    assert_eq!(
        fixture.coordinator.task_status(&task_id).unwrap(),
        TaskStatus::Passed
    );

    let audit = fixture.coordinator.audit_run(&outcome.run.id).unwrap();
    assert_eq!(audit.iterations.len(), 2);
    assert_eq!(
        audit.iterations[0].disposition,
        CoordinatorDisposition::Retry
    );
    assert_eq!(
        audit.iterations[1].disposition,
        CoordinatorDisposition::Passed
    );
    assert!(audit.iterations.iter().all(|iteration| {
        iteration.proposal_persisted
            && iteration.guard_persisted
            && iteration.result_persisted
            && iteration.verification_persisted
            && iteration.review_persisted
            && iteration.progress_persisted
            && iteration.disposition_persisted
            && iteration.material_decisions_persisted > 0
    }));
}

#[test]
fn coordinator_streams_checker_events_and_passes_persisted_findings_to_repair_review() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = ScriptedFakeAdapter::new(vec![
        FakeIteration::new(
            AgentProposal::new(
                "Implement the confirmed behavior",
                vec![ActionRequest::new(
                    ActionClass::ModifyProjectFiles,
                    "src/feature.rs",
                )],
            ),
            IterationResult::changed("workspace-review-1", vec!["src/feature.rs"])
                .with_change_summary("Implemented the initial bounded behavior")
                .recommending_completion(),
        ),
        FakeIteration::new(
            AgentProposal::new(
                "Repair the Checker finding",
                vec![ActionRequest::new(
                    ActionClass::ModifyProjectFiles,
                    "src/feature.rs",
                )],
            ),
            IterationResult::changed("workspace-review-2", vec!["src/feature.rs"])
                .with_change_summary("Repaired the persisted Checker finding")
                .recommending_completion(),
        ),
    ]);
    let mut verifier = ScriptedVerificationRunner::new(vec![
        VerificationResult::passed("first verification passed"),
        VerificationResult::passed("repair verification passed"),
    ]);
    let mut reviewer = StreamingRepairReviewer::default();

    let outcome = fixture
        .coordinator
        .run_task(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Passed);
    assert_eq!(reviewer.prior_findings.len(), 2);
    assert!(reviewer.prior_findings[0].is_empty());
    assert_eq!(reviewer.prior_findings[1].len(), 1);
    assert_eq!(
        reviewer.prior_findings[1][0].message,
        "The first implementation leaves one contract gap"
    );
    let checker_events = fixture
        .coordinator
        .run_events(&outcome.run.id)
        .unwrap()
        .into_iter()
        .filter(|event| event.event_type == "checker_fixture")
        .collect::<Vec<_>>();
    assert_eq!(checker_events.len(), 2);
    assert_eq!(checker_events[0].payload["token"], "[REDACTED]");
}

#[derive(Default)]
struct StreamingRepairReviewer {
    prior_findings: Vec<Vec<ReviewerFinding>>,
}

impl ChangeReviewer for StreamingRepairReviewer {
    fn review(
        &mut self,
        _context: &ReviewContext,
        _result: &IterationResult,
        _verification: &VerificationResult,
    ) -> Result<ReviewerResult, ReviewError> {
        panic!("coordinator must use review_streaming")
    }

    fn review_streaming(
        &mut self,
        context: &ReviewContext,
        _result: &IterationResult,
        _verification: &VerificationResult,
        event_sink: Arc<dyn AgentEventSink>,
    ) -> Result<ReviewerResult, ReviewError> {
        self.prior_findings
            .push(context.prior_unresolved_findings.clone());
        event_sink
            .emit(AgentEvent::new(
                "checker_fixture",
                json!({ "sequence": context.iteration.sequence, "token": "sk-fixture-secret" }),
            ))
            .map_err(|error| ReviewError::Runtime(error.to_string()))?;
        if context.iteration.sequence == 1 {
            let finding = ReviewerFinding {
                severity: ReviewerFindingSeverity::Blocking,
                criterion: context.iteration.contract.success_criteria[0].clone(),
                message: "The first implementation leaves one contract gap".to_string(),
                evidence_refs: vec!["src/feature.rs".to_string()],
            };
            let mut result = ReviewerResult::changes_requested(vec![finding.message.clone()]);
            result.finding_details = vec![finding];
            Ok(result)
        } else {
            let mut result = ReviewerResult::approved("The repair resolves the persisted finding");
            result.criterion_results = context
                .iteration
                .contract
                .success_criteria
                .iter()
                .cloned()
                .map(|criterion| (criterion, true))
                .collect();
            result.evidence_results = context
                .iteration
                .contract
                .evidence_required
                .iter()
                .cloned()
                .map(|evidence| (evidence, true))
                .collect();
            result.criterion_evidence_refs = context
                .iteration
                .contract
                .success_criteria
                .iter()
                .cloned()
                .map(|criterion| (criterion, vec!["src/feature.rs".to_string()]))
                .collect();
            result.evidence_evidence_refs = context
                .iteration
                .contract
                .evidence_required
                .iter()
                .cloned()
                .map(|evidence| (evidence, vec!["src/feature.rs".to_string()]))
                .collect();
            assert_eq!(result.status, ReviewerStatus::Approved);
            Ok(result)
        }
    }
}

#[test]
fn coordinator_persists_structured_reviewer_findings() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Implement the bounded change",
            vec![ActionRequest::new(
                ActionClass::ModifyProjectFiles,
                "src/feature.rs",
            )],
        ),
        IterationResult::changed("workspace-v1", vec!["src/feature.rs"]),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::failed(
        "test_failure",
        "one deterministic test failed",
    )]);
    let finding = ReviewerFinding {
        severity: ReviewerFindingSeverity::Blocking,
        criterion: "all acceptance checks pass".to_owned(),
        message: "the integration test failed".to_owned(),
        evidence_refs: vec!["evidence:test-output".to_owned()],
    };
    let mut review = ReviewerResult::changes_requested(vec!["repair the integration test"]);
    review.finding_details = vec![finding.clone()];
    let mut reviewer = ScriptedReviewer::new(vec![review]);

    let outcome = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    let finding_details_json: String = connection
        .query_row(
            "SELECT rr.finding_details_json
             FROM reviewer_results rr
             JOIN run_iterations i ON i.id = rr.iteration_id
             WHERE i.run_id = ?1 AND i.sequence = 1",
            [outcome.run.id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    let persisted: Vec<ReviewerFinding> = serde_json::from_str(&finding_details_json).unwrap();

    assert_eq!(persisted, vec![finding]);
}

#[test]
fn coordinator_persists_checker_evidence_references_with_coverage_results() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Implement the bounded change",
            vec![ActionRequest::new(
                ActionClass::ModifyProjectFiles,
                "src/feature.rs",
            )],
        ),
        IterationResult::changed("workspace-v1", vec!["src/feature.rs"]),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::failed(
        "test_failure",
        "one deterministic test failed",
    )]);
    let mut review = ReviewerResult::changes_requested(vec!["repair the integration test"]);
    review
        .criterion_results
        .insert("criterion-one".to_string(), false);
    review.criterion_evidence_refs.insert(
        "criterion-one".to_string(),
        vec!["src/feature.rs".to_string()],
    );
    review
        .evidence_results
        .insert("evidence-one".to_string(), false);
    review.evidence_evidence_refs.insert(
        "evidence-one".to_string(),
        vec!["evidence:test-output".to_string()],
    );
    let mut reviewer = ScriptedReviewer::new(vec![review]);

    let outcome = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    let (criterion_json, evidence_json, criterion_refs_json, evidence_refs_json): (
        String,
        String,
        String,
        String,
    ) = connection
        .query_row(
            "SELECT rr.criterion_results_json, rr.evidence_results_json,
                    rr.criterion_evidence_refs_json, rr.evidence_evidence_refs_json
             FROM reviewer_results rr
             JOIN run_iterations i ON i.id = rr.iteration_id
             WHERE i.run_id = ?1 AND i.sequence = 1",
            [outcome.run.id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    let criterion: serde_json::Value = serde_json::from_str(&criterion_json).unwrap();
    let evidence: serde_json::Value = serde_json::from_str(&evidence_json).unwrap();
    let criterion_refs: serde_json::Value = serde_json::from_str(&criterion_refs_json).unwrap();
    let evidence_refs: serde_json::Value = serde_json::from_str(&evidence_refs_json).unwrap();

    assert_eq!(criterion["criterion-one"], false);
    assert_eq!(criterion_refs["criterion-one"][0], "src/feature.rs");
    assert_eq!(evidence["evidence-one"], false);
    assert_eq!(evidence_refs["evidence-one"][0], "evidence:test-output");
}

#[test]
fn unavailable_adapter_is_rejected_before_a_run_is_created() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = UnavailableAdapter;
    let mut verifier = ScriptedVerificationRunner::new(vec![]);
    let mut reviewer = ScriptedReviewer::new(vec![]);

    let error = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap_err();

    assert!(error
        .to_string()
        .contains("Codex CLI fixture is unavailable"));
    assert_eq!(fixture.coordinator.run_count_for_task(&task_id).unwrap(), 0);
}

#[test]
fn planning_and_execution_events_are_persisted_in_run_order() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut proposal = AgentProposal::new(
        "Implement the bounded change",
        vec![ActionRequest::new(
            ActionClass::ModifyProjectFiles,
            "src/feature.rs",
        )],
    );
    proposal.runtime_events.push(AgentEvent::new(
        "codex_jsonl",
        json!({ "phase": "planning" }),
    ));
    let mut result = IterationResult::changed("workspace-v1", vec!["src/feature.rs"]);
    result.events.push(AgentEvent::new(
        "codex_stderr",
        json!({
            "phase": "execution",
            "text": "OPENAI_API_KEY=sk-fixture-secret",
            "access_token": "fixture-token"
        }),
    ));
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(proposal, result)]);
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::failed(
        "test_failure",
        "one deterministic test failed",
    )]);
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::changes_requested(vec![
        "repair the failing check",
    ])]);

    let outcome = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();
    let events = fixture.coordinator.run_events(&outcome.run.id).unwrap();

    assert_eq!(
        events
            .iter()
            .map(|event| event.event_type.as_str())
            .collect::<Vec<_>>(),
        vec![
            "run_prepared",
            "planning_started",
            "codex_jsonl",
            "planning_completed",
            "guard_authorized",
            "iteration_prepared",
            "execution_started",
            "codex_stderr",
            "execution_completed",
            "verification_started",
            "verification_completed",
            "review_started",
            "review_completed",
            "iteration_disposition",
            "iteration_persisted",
        ]
    );
    assert!(events.windows(2).all(|pair| pair[0].seq < pair[1].seq));
    let persisted = serde_json::to_string(&events).unwrap();
    assert!(!persisted.contains("sk-fixture-secret"));
    assert!(!persisted.contains("fixture-token"));
    assert!(persisted.contains("[REDACTED]"));
}

#[test]
fn retry_rewind_rejects_a_missing_persisted_disposition() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER remove_retry_disposition
             AFTER INSERT ON coordinator_dispositions
             WHEN NEW.disposition = 'retry'
             BEGIN
               DELETE FROM coordinator_dispositions WHERE id = NEW.id;
             END;",
        )
        .unwrap();
    let mut adapter = retry_adapter();
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::failed(
        "test_failure",
        "one deterministic test failed",
    )]);
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::changes_requested(vec![
        "repair the failing check",
    ])]);

    let error = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap_err();

    assert!(matches!(
        error,
        workbench_api::orchestration::coordinator::CoordinatorError::Database(
            DbError::InvalidStateTransition
        )
    ));
    let run = fixture.coordinator.latest_run(&task_id).unwrap().unwrap();
    assert_eq!(run.status, workbench_api::domain::run::RunStatus::Reviewing);
    assert_eq!(
        fixture.coordinator.task_status(&task_id).unwrap(),
        TaskStatus::Verifying
    );
}

#[test]
fn retry_rewind_rejects_a_non_retry_disposition() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER replace_retry_disposition
             AFTER INSERT ON coordinator_dispositions
             WHEN NEW.disposition = 'retry'
             BEGIN
               UPDATE coordinator_dispositions SET disposition = 'passed' WHERE id = NEW.id;
             END;",
        )
        .unwrap();
    let mut adapter = retry_adapter();
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::failed(
        "test_failure",
        "one deterministic test failed",
    )]);
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::changes_requested(vec![
        "repair the failing check",
    ])]);

    let error = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap_err();

    assert!(matches!(
        error,
        workbench_api::orchestration::coordinator::CoordinatorError::Database(
            DbError::InvalidStateTransition
        )
    ));
    let run = fixture.coordinator.latest_run(&task_id).unwrap().unwrap();
    assert_eq!(run.status, workbench_api::domain::run::RunStatus::Reviewing);
    assert_eq!(
        fixture.coordinator.task_status(&task_id).unwrap(),
        TaskStatus::Verifying
    );
}

#[test]
fn passed_iteration_emits_one_terminal_event_after_the_disposition() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = successful_adapter();
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::passed("pass")]);
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::approved("approved")]);

    let outcome = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();
    let events = fixture.coordinator.run_events(&outcome.run.id).unwrap();
    let terminal = events
        .iter()
        .filter(|event| {
            matches!(
                event.event_type.as_str(),
                "run_passed" | "run_failed" | "run_blocked"
            )
        })
        .collect::<Vec<_>>();

    assert_eq!(terminal.len(), 1);
    assert_eq!(terminal[0].event_type, "run_passed");
    assert_eq!(terminal[0].payload["sequence"], 1);
    assert_eq!(terminal[0].payload["disposition"], "passed");
    let disposition_seq = events
        .iter()
        .find(|event| event.event_type == "iteration_disposition")
        .unwrap()
        .seq;
    assert!(terminal[0].seq > disposition_seq);
    assert_eq!(
        outcome.run.status,
        workbench_api::domain::run::RunStatus::Passed
    );
    let evidence_dir = fixture
        .project_root
        .join(".ai-dev/evidence")
        .join(task_id.as_str())
        .join(outcome.run.id.as_str());
    let changes_dir = fixture
        .project_root
        .join(".ai-dev/changes")
        .join(task_id.as_str())
        .join(outcome.run.id.as_str());
    for path in [
        evidence_dir.join("reviewer.md"),
        evidence_dir.join("manifest.json"),
        changes_dir.join("change-summary.md"),
        changes_dir.join("file-changes.md"),
    ] {
        assert!(
            path.is_file(),
            "missing completion artifact: {}",
            path.display()
        );
    }
    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    let manifest_records: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM evidence_items
             WHERE run_id = ?1 AND kind = 'evidence_manifest'",
            [outcome.run.id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(manifest_records, 1);
}

#[test]
fn blocked_iteration_emits_one_terminal_event_with_reason() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Attempt a forbidden deployment",
            vec![ActionRequest::new(ActionClass::Deploy, "production")],
        ),
        IterationResult::no_change("workspace-v1"),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![]);
    let mut reviewer = ScriptedReviewer::new(vec![]);

    let outcome = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();
    let events = fixture.coordinator.run_events(&outcome.run.id).unwrap();
    let terminal = events
        .iter()
        .filter(|event| {
            matches!(
                event.event_type.as_str(),
                "run_passed" | "run_failed" | "run_blocked"
            )
        })
        .collect::<Vec<_>>();

    assert_eq!(terminal.len(), 1);
    assert_eq!(terminal[0].event_type, "run_blocked");
    assert_eq!(terminal[0].payload["sequence"], 1);
    assert_eq!(terminal[0].payload["disposition"], "escalated");
    assert!(terminal[0].payload["reason"].is_string());
    assert_eq!(
        outcome.run.status,
        workbench_api::domain::run::RunStatus::Blocked
    );
}

#[test]
fn failed_iteration_emits_one_terminal_event_with_reason() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut result = IterationResult::no_change("workspace-v1");
    result.status = IterationResultStatus::Failed;
    result.summary = "adapter reported an unrecoverable iteration failure".to_string();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Attempt the bounded change",
            vec![ActionRequest::new(
                ActionClass::ModifyProjectFiles,
                "src/feature.rs",
            )],
        ),
        result,
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::not_run(
        "verification was not run after the adapter failure",
    )]);
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::blocked(
        "review was blocked by the adapter failure",
    )]);

    let outcome = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();
    let events = fixture.coordinator.run_events(&outcome.run.id).unwrap();
    let terminal = events
        .iter()
        .filter(|event| {
            matches!(
                event.event_type.as_str(),
                "run_passed" | "run_failed" | "run_blocked"
            )
        })
        .collect::<Vec<_>>();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Failed);
    assert_eq!(
        outcome.run.status,
        workbench_api::domain::run::RunStatus::Failed
    );
    assert_eq!(terminal.len(), 1);
    assert_eq!(terminal[0].event_type, "run_failed");
    assert_eq!(terminal[0].payload["sequence"], 1);
    assert_eq!(terminal[0].payload["disposition"], "failed");
    assert!(terminal[0].payload["reason"].is_string());
}

#[test]
fn pre_execution_failure_emits_one_failed_terminal_event() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = ProposalFailingAdapter;
    let mut verifier = ScriptedVerificationRunner::new(vec![]);
    let mut reviewer = ScriptedReviewer::new(vec![]);

    fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap_err();

    let run = fixture.coordinator.latest_run(&task_id).unwrap().unwrap();
    let events = fixture.coordinator.run_events(&run.id).unwrap();
    let terminal = events
        .iter()
        .filter(|event| {
            matches!(
                event.event_type.as_str(),
                "run_passed" | "run_failed" | "run_blocked"
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(terminal.len(), 1);
    assert_eq!(terminal[0].event_type, "run_failed");
    assert!(terminal[0].payload["reason"]
        .as_str()
        .unwrap()
        .contains("proposal failed before execution"));
    assert_eq!(run.status, workbench_api::domain::run::RunStatus::Failed);
    assert_eq!(
        fixture.coordinator.task_status(&task_id).unwrap(),
        TaskStatus::Failed
    );
}

#[test]
fn terminal_event_failure_preserves_a_recoverable_passed_candidate() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER fail_run_passed
             BEFORE INSERT ON run_events
             WHEN NEW.event_type = 'run_passed'
             BEGIN
               SELECT RAISE(FAIL, 'injected run_passed failure');
             END;",
        )
        .unwrap();
    let mut adapter = successful_adapter();
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::passed("pass")]);
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::approved("approved")]);

    let error = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap_err();

    assert!(error.to_string().contains("injected run_passed failure"));
    let run = fixture.coordinator.latest_run(&task_id).unwrap().unwrap();
    assert_eq!(run.status, workbench_api::domain::run::RunStatus::Reviewing);
    assert_eq!(
        fixture.coordinator.task_status(&task_id).unwrap(),
        TaskStatus::Verifying
    );
    let events = fixture.coordinator.run_events(&run.id).unwrap();
    assert!(events
        .iter()
        .any(|event| event.event_type == "iteration_disposition"));
    assert!(events
        .iter()
        .any(|event| event.event_type == "iteration_persisted"));
    assert!(!events.iter().any(|event| event.event_type == "run_passed"));

    connection
        .execute(
            "UPDATE run_iterations SET sequence = 7 WHERE run_id = ?1",
            [run.id.as_str()],
        )
        .unwrap();
    connection
        .execute_batch("DROP TRIGGER fail_run_passed;")
        .unwrap();
    let restarted = LoopCoordinator::new(fixture.db.clone());
    let mut resumed_adapter = UnavailableMatchingAdapter;
    let mut resumed_verifier = ScriptedVerificationRunner::new(vec![]);
    let mut resumed_reviewer = ScriptedReviewer::new(vec![]);
    let resumed = restarted
        .run_next_iteration(
            &task_id,
            &mut resumed_adapter,
            &mut resumed_verifier,
            &mut resumed_reviewer,
        )
        .unwrap();
    assert_eq!(resumed.disposition, CoordinatorDisposition::Passed);
    assert_eq!(
        resumed.run.status,
        workbench_api::domain::run::RunStatus::Passed
    );
    let run_passed = restarted
        .run_events(&run.id)
        .unwrap()
        .into_iter()
        .find(|event| event.event_type == "run_passed")
        .unwrap();
    assert_eq!(run_passed.payload["sequence"], 7);
}

#[test]
fn completion_evidence_failure_leaves_a_recoverable_passed_candidate() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let outside = tempfile::tempdir().unwrap();
    let changes = fixture.project_root.join(".ai-dev/changes");
    std::os::unix::fs::symlink(outside.path(), &changes).unwrap();
    let mut adapter = successful_adapter();
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::passed("pass")]);
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::approved("approved")]);

    let error = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap_err();

    assert!(error.to_string().contains("workflow context"));
    let run = fixture.coordinator.latest_run(&task_id).unwrap().unwrap();
    assert_eq!(run.status, workbench_api::domain::run::RunStatus::Reviewing);
    assert_eq!(
        fixture.coordinator.task_status(&task_id).unwrap(),
        TaskStatus::Verifying
    );
    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    let disposition: String = connection
        .query_row(
            "SELECT d.disposition FROM coordinator_dispositions d
             JOIN run_iterations i ON i.id = d.iteration_id
             WHERE i.run_id = ?1",
            [run.id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(disposition, "passed");
    assert!(!fixture
        .coordinator
        .run_events(&run.id)
        .unwrap()
        .iter()
        .any(|event| event.event_type == "run_passed"));

    std::fs::remove_file(changes).unwrap();
    let restarted = LoopCoordinator::new(fixture.db.clone());
    let mut resumed_adapter = ScriptedFakeAdapter::new(vec![]);
    let mut resumed_verifier = ScriptedVerificationRunner::new(vec![]);
    let mut resumed_reviewer = ScriptedReviewer::new(vec![]);
    let resumed = restarted
        .run_next_iteration(
            &task_id,
            &mut resumed_adapter,
            &mut resumed_verifier,
            &mut resumed_reviewer,
        )
        .unwrap();

    assert_eq!(resumed.disposition, CoordinatorDisposition::Passed);
    assert_eq!(resumed_adapter.execution_count(), 0);
    assert_eq!(
        resumed.run.status,
        workbench_api::domain::run::RunStatus::Passed
    );
    assert!(fixture
        .project_root
        .join(".ai-dev/evidence")
        .join(task_id.as_str())
        .join(resumed.run.id.as_str())
        .join("manifest.json")
        .is_file());
}

#[test]
fn durable_cancellation_before_execution_never_invokes_the_maker() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let run = fixture.coordinator.prepare_run(&task_id, "fake").unwrap();
    let runs = workbench_api::db::repositories::RunRepository::new(fixture.db.clone());
    runs.request_cancellation(&run.id).unwrap();
    runs.request_cancellation(&run.id).unwrap();
    let mut unavailable = UnavailableMatchingAdapter;
    let mut verifier = ScriptedVerificationRunner::new(vec![]);
    let mut reviewer = ScriptedReviewer::new(vec![]);

    let outcome = fixture
        .coordinator
        .execute_prepared_run(
            &run.id,
            &task_id,
            &mut unavailable,
            &mut verifier,
            &mut reviewer,
        )
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Cancelled);
    assert_eq!(
        outcome.run.status,
        workbench_api::domain::run::RunStatus::Cancelled
    );
    assert_eq!(
        fixture.coordinator.task_status(&task_id).unwrap(),
        TaskStatus::Blocked
    );
    let demand_status: String = rusqlite::Connection::open(&fixture.database_path)
        .unwrap()
        .query_row(
            "SELECT d.status FROM demands d
             JOIN internal_tasks t ON t.demand_id = d.id WHERE t.id = ?1",
            [task_id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        demand_status,
        workbench_api::domain::demand::DemandStatus::Blocked.as_str()
    );
    let events = fixture.coordinator.run_events(&run.id).unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|event| event.event_type == "run_cancellation_requested")
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| event.event_type == "run_cancelled")
            .count(),
        1
    );
}

#[test]
fn stale_binding_during_passed_candidate_recovery_does_not_rewrite_the_run() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER fail_run_passed_once
             BEFORE INSERT ON run_events
             WHEN NEW.event_type = 'run_passed'
             BEGIN SELECT RAISE(FAIL, 'hold passed candidate'); END;",
        )
        .unwrap();
    let mut adapter = successful_adapter();
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::passed("pass")]);
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::approved("approved")]);
    fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap_err();
    connection
        .execute_batch("DROP TRIGGER fail_run_passed_once;")
        .unwrap();
    connection
        .execute(
            "UPDATE source_of_truth_snapshots SET status = 'superseded'
             WHERE id = (
               SELECT source_snapshot_id FROM internal_tasks WHERE id = ?1
             )",
            [task_id.as_str()],
        )
        .unwrap();
    let run_before = fixture.coordinator.latest_run(&task_id).unwrap().unwrap();
    let restarted = LoopCoordinator::new(fixture.db.clone());
    let mut unavailable = UnavailableMatchingAdapter;
    let mut resumed_verifier = ScriptedVerificationRunner::new(vec![]);
    let mut resumed_reviewer = ScriptedReviewer::new(vec![]);

    let error = restarted
        .run_next_iteration(
            &task_id,
            &mut unavailable,
            &mut resumed_verifier,
            &mut resumed_reviewer,
        )
        .unwrap_err();

    assert!(error.to_string().contains("stale"), "{error}");
    let run_after = restarted.latest_run(&task_id).unwrap().unwrap();
    assert_eq!(run_after.id, run_before.id);
    assert_eq!(
        run_after.status,
        workbench_api::domain::run::RunStatus::Reviewing
    );
    assert_eq!(
        restarted.task_status(&task_id).unwrap(),
        TaskStatus::Verifying
    );
    assert!(!restarted
        .run_events(&run_after.id)
        .unwrap()
        .iter()
        .any(|event| matches!(event.event_type.as_str(), "run_passed" | "run_blocked")));
}

#[test]
fn durable_cancellation_after_evidence_finalization_wins_over_passed() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER cancel_when_manifest_is_recorded
             AFTER INSERT ON evidence_items
             WHEN NEW.kind = 'evidence_manifest'
             BEGIN
               UPDATE runs SET cancellation_requested_at = CURRENT_TIMESTAMP
               WHERE id = NEW.run_id;
               INSERT INTO run_events (run_id, seq, event_type, payload_json)
               SELECT NEW.run_id, COALESCE(MAX(seq), 0) + 1,
                      'run_cancellation_requested', '{}'
               FROM run_events WHERE run_id = NEW.run_id;
             END;",
        )
        .unwrap();
    let mut adapter = successful_adapter();
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::passed("pass")]);
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::approved("approved")]);

    fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap_err();

    let candidate = fixture.coordinator.latest_run(&task_id).unwrap().unwrap();
    assert_eq!(
        candidate.status,
        workbench_api::domain::run::RunStatus::Reviewing
    );
    assert!(!fixture
        .coordinator
        .run_events(&candidate.id)
        .unwrap()
        .iter()
        .any(|event| event.event_type == "run_passed"));
    let mut unavailable = UnavailableMatchingAdapter;
    let mut resumed_verifier = ScriptedVerificationRunner::new(vec![]);
    let mut resumed_reviewer = ScriptedReviewer::new(vec![]);

    let outcome = fixture
        .coordinator
        .run_next_iteration(
            &task_id,
            &mut unavailable,
            &mut resumed_verifier,
            &mut resumed_reviewer,
        )
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Cancelled);
    assert_eq!(
        outcome.run.status,
        workbench_api::domain::run::RunStatus::Cancelled
    );
    let events = fixture.coordinator.run_events(&outcome.run.id).unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|event| event.event_type == "run_cancelled")
            .count(),
        1
    );
}

#[test]
fn pre_execution_failure_does_not_overwrite_concurrent_terminal_states() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = TerminalBeforeProposalFailureAdapter {
        database_path: fixture.database_path.clone(),
    };
    let mut verifier = ScriptedVerificationRunner::new(vec![]);
    let mut reviewer = ScriptedReviewer::new(vec![]);

    let error = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap_err();

    assert!(matches!(
        error,
        workbench_api::orchestration::coordinator::CoordinatorError::Database(
            DbError::InvalidStateTransition
        )
    ));
    let run = fixture.coordinator.latest_run(&task_id).unwrap().unwrap();
    assert_eq!(run.status, workbench_api::domain::run::RunStatus::Failed);
    assert_eq!(
        fixture.coordinator.task_status(&task_id).unwrap(),
        TaskStatus::Failed
    );
    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    let demand_status: String = connection
        .query_row(
            "SELECT status FROM demands WHERE id = (SELECT demand_id FROM internal_tasks WHERE id = ?1)",
            [task_id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(demand_status, "blocked");
}

#[test]
fn escalation_resolution_requires_a_current_confirmed_binding() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Attempt a forbidden deployment",
            vec![ActionRequest::new(ActionClass::Deploy, "production")],
        ),
        IterationResult::no_change("workspace-v1"),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![]);
    let mut reviewer = ScriptedReviewer::new(vec![]);
    fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();
    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    connection
        .execute(
            "UPDATE internal_tasks SET task_context_hash = 'stale-after-block' WHERE id = ?1",
            [task_id.as_str()],
        )
        .unwrap();

    let error = fixture
        .coordinator
        .resolve_escalation_for_retry(&task_id, "Retry after review")
        .unwrap_err();

    assert!(matches!(
        error,
        workbench_api::orchestration::coordinator::CoordinatorError::Database(
            DbError::StaleContractBinding
        )
    ));
    assert_eq!(
        fixture.coordinator.task_status(&task_id).unwrap(),
        TaskStatus::Blocked
    );
    let demand_status: String = connection
        .query_row(
            "SELECT status FROM demands WHERE id = (SELECT demand_id FROM internal_tasks WHERE id = ?1)",
            [task_id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    let decision_status: String = connection
        .query_row(
            "SELECT status FROM decisions WHERE task_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT 1",
            [task_id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(demand_status, "blocked");
    assert_eq!(decision_status, "open");
}

#[test]
fn escalation_resolution_uses_only_the_recovery_decision_bound_to_the_blocked_run() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let run_id = block_forbidden_deployment(&fixture, &task_id);
    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    connection
        .execute(
            "INSERT INTO decisions
             (id, project_id, demand_id, task_id, run_id, status, reason, question, options_json)
             SELECT 'decision_unrelated', project_id, demand_id, id, NULL, 'open',
                    'Unrelated product choice', 'Choose a color',
                    '{\"affected_boundary\":\"product_preference\",\"evidence\":[],\"options\":[],\"recommendation\":\"Choose later\",\"resumes_after\":\"Never\"}'
             FROM internal_tasks WHERE id = ?1",
            [task_id.as_str()],
        )
        .unwrap();

    fixture
        .coordinator
        .resolve_escalation_for_retry(&task_id, "Keep deployment out of scope")
        .unwrap();

    let statuses = connection
        .prepare("SELECT id, status FROM decisions WHERE task_id = ?1 ORDER BY id")
        .unwrap()
        .query_map([task_id.as_str()], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert!(statuses
        .iter()
        .any(|(id, status)| id == "decision_unrelated" && status == "open"));
    assert!(statuses
        .iter()
        .any(|(id, status)| id != "decision_unrelated" && status == "resolved"));
    assert_eq!(
        fixture.coordinator.task_status(&task_id).unwrap(),
        TaskStatus::Ready
    );
    assert_eq!(
        connection
            .query_row(
                "SELECT status FROM runs WHERE id = ?1",
                [run_id.as_str()],
                |row| row.get::<_, String>(0),
            )
            .unwrap(),
        "blocked"
    );
}

#[test]
fn escalation_resolution_rejects_multiple_recovery_decisions_for_the_same_blocked_run() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let run_id = block_forbidden_deployment(&fixture, &task_id);
    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    connection
        .execute(
            "INSERT INTO decisions
             (id, project_id, demand_id, task_id, run_id, status, reason, question, options_json)
             SELECT 'decision_duplicate_recovery', project_id, demand_id, id, ?1, 'open',
                    'Duplicate recovery', 'Retry?',
                    '{\"affected_boundary\":\"contract_or_scope\",\"evidence\":[],\"options\":[],\"recommendation\":\"Retry carefully\",\"resumes_after\":\"User resolution\"}'
             FROM internal_tasks WHERE id = ?2",
            [run_id.as_str(), task_id.as_str()],
        )
        .unwrap();

    let error = fixture
        .coordinator
        .resolve_escalation_for_retry(&task_id, "Retry after review")
        .unwrap_err();

    assert!(error
        .to_string()
        .contains("multiple open recovery decisions"));
    assert_eq!(
        fixture.coordinator.task_status(&task_id).unwrap(),
        TaskStatus::Blocked
    );
}

#[test]
fn escalation_resolution_does_not_recover_without_a_bound_recovery_decision() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let run_id = block_forbidden_deployment(&fixture, &task_id);
    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    connection
        .execute(
            "UPDATE decisions
             SET run_id = NULL,
                 options_json = '{\"affected_boundary\":\"product_preference\",\"evidence\":[],\"options\":[],\"recommendation\":\"Choose later\",\"resumes_after\":\"Never\"}'
             WHERE task_id = ?1 AND run_id = ?2 AND status = 'open'",
            [task_id.as_str(), run_id.as_str()],
        )
        .unwrap();

    let error = fixture
        .coordinator
        .resolve_escalation_for_retry(&task_id, "Retry after review")
        .unwrap_err();

    assert!(matches!(
        error,
        workbench_api::orchestration::coordinator::CoordinatorError::Database(DbError::NotFound)
    ));
    assert_eq!(
        fixture.coordinator.task_status(&task_id).unwrap(),
        TaskStatus::Blocked
    );
}

#[test]
fn coordinator_rejects_unknown_persisted_run_status_and_disposition() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Implement the bounded change",
            vec![ActionRequest::new(
                ActionClass::ModifyProjectFiles,
                "src/feature.rs",
            )],
        ),
        IterationResult::changed("workspace-v1", vec!["src/feature.rs"]),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::failed(
        "test_failure",
        "one check failed",
    )]);
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::changes_requested(vec![
        "repair the check",
    ])]);
    let outcome = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();
    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();

    connection
        .execute(
            "UPDATE runs SET status = 'bogus_coordinator_run' WHERE id = ?1",
            [outcome.run.id.as_str()],
        )
        .unwrap();
    let run_error = fixture.coordinator.latest_run(&task_id).unwrap_err();
    assert!(run_error.to_string().contains("invalid persisted state"));
    assert!(run_error.to_string().contains("bogus_coordinator_run"));

    connection
        .execute(
            "UPDATE coordinator_dispositions
             SET disposition = 'bogus_disposition'
             WHERE iteration_id = (
               SELECT id FROM run_iterations WHERE run_id = ?1 ORDER BY sequence DESC LIMIT 1
             )",
            [outcome.run.id.as_str()],
        )
        .unwrap();
    let audit_error = fixture.coordinator.audit_run(&outcome.run.id).unwrap_err();
    assert!(audit_error.to_string().contains("invalid persisted state"));
    assert!(audit_error.to_string().contains("bogus_disposition"));
}

#[test]
fn codex_cli_fixture_satisfies_the_coordinator_iteration_contract() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = fixture.codex_adapter();
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::passed(
        "all deterministic checks passed",
    )]);
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::approved(
        "the bounded change satisfies the frozen Source of Truth",
    )]);

    let outcome = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Passed);
    assert_eq!(
        std::fs::read_to_string(fixture.project_root.join("src/feature.rs")).unwrap(),
        "codex fixture change\n"
    );
    let events = fixture.coordinator.run_events(&outcome.run.id).unwrap();
    assert!(events.iter().any(|event| event.event_type == "codex_jsonl"));
    assert!(events
        .iter()
        .any(|event| event.event_type == "codex_stderr"));
    let metadata = fixture
        .coordinator
        .iteration_result_metadata(&outcome.run.id, 1)
        .unwrap();
    assert_eq!(metadata["adapter_runtime"]["adapter"], "codex_cli");
    assert_eq!(
        metadata["adapter_runtime"]["workspace_mode"],
        "sanitized_isolated_mirror"
    );
    assert_eq!(metadata["adapter_runtime"]["exit_code"], 0);
    assert_eq!(
        fixture.coordinator.task_status(&task_id).unwrap(),
        TaskStatus::Passed
    );
}

#[test]
fn real_verification_runner_executes_guarded_commands_and_writes_evidence() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task_with_commands(&["make test"]);
    std::fs::write(
        fixture.project_root.join("Makefile"),
        "test:\n\t@test \"$$HOME\" = \"$$TMPDIR\"\n\t@printf 'OPENAI_API_KEY=sk-evidence-secret\\n'\n\t@test -f src/feature.rs\n",
    )
    .unwrap();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Implement and verify the bounded backend change",
            vec![
                ActionRequest::new(ActionClass::ModifyProjectFiles, "src/feature.rs"),
                ActionRequest::new(ActionClass::RunVerification, "make test"),
            ],
        ),
        IterationResult::changed("workspace-v1", vec!["src/feature.rs"])
            .with_summary("Implemented the bounded backend change")
            .with_change_summary("Created src/feature.rs and verified it with make test")
            .recommending_completion(),
    )]);
    let mut verifier = LocalVerificationRunner::new(fixture.db.clone());
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::approved(
        "the verified change satisfies the frozen Source of Truth",
    )]);

    let outcome = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Passed);
    let items = verifier.evidence_items(&outcome.run.id).unwrap();
    assert!(items
        .iter()
        .any(|item| item.kind == "verification_command"
            && item.command.as_deref() == Some("make test")));
    assert!(items
        .iter()
        .any(|item| item.kind == "browser_verification" && item.status == "passed"));
    let evidence_root = fixture
        .project_root
        .join(".ai-dev/evidence")
        .join(task_id.as_str())
        .join(outcome.run.id.as_str());
    assert!(evidence_root.join("evidence.md").is_file());
    assert!(evidence_root.join("test-output.md").is_file());
    assert!(evidence_root.join("browser-check.md").is_file());
    let test_output = std::fs::read_to_string(evidence_root.join("test-output.md")).unwrap();
    assert!(test_output.contains("make test"));
    assert!(test_output.contains("passed"));
    assert!(!test_output.contains("sk-evidence-secret"));
    assert!(test_output.contains("[REDACTED]"));
    let verification_item_count = items.len();
    let review = fixture
        .contract_repository
        .review(&outcome.run.loop_contract_id)
        .unwrap()
        .unwrap();
    let context = workbench_api::agent::task_context::VerificationContext {
        iteration: IterationContext {
            run_id: outcome.run.id.clone(),
            task_id: task_id.clone(),
            sequence: 1,
            project_root: fixture.project_root.clone(),
            source_snapshot_id: outcome.run.source_snapshot_id.clone(),
            source_snapshot_hash: outcome.run.source_snapshot_hash.clone(),
            task_context_hash: outcome.run.task_context_hash.clone(),
            task_title: review.task_title,
            task_body: review.task_body,
            contract: review.terms,
            previous_state_hash: None,
            previous_failure_class: None,
        },
        authorized_commands: vec!["make test".to_string()],
    };
    let result = IterationResult::changed("workspace-v1", vec!["src/feature.rs"]);
    verifier.verify(&context, &result).unwrap();
    assert_eq!(
        verifier.evidence_items(&outcome.run.id).unwrap().len(),
        verification_item_count
    );
    let repeated_output = std::fs::read_to_string(evidence_root.join("test-output.md")).unwrap();
    assert_eq!(repeated_output.matches("## Iteration 1").count(), 1);
}

#[test]
fn real_verification_failure_is_recorded_as_retryable_evidence() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task_with_commands(&["make test"]);
    std::fs::write(fixture.project_root.join("Makefile"), "test:\n\t@false\n").unwrap();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Implement and verify a failing bounded change",
            vec![
                ActionRequest::new(ActionClass::ModifyProjectFiles, "src/feature.rs"),
                ActionRequest::new(ActionClass::RunVerification, "make test"),
            ],
        ),
        IterationResult::changed("workspace-v1", vec!["src/feature.rs"])
            .with_change_summary("Created src/feature.rs"),
    )]);
    let mut verifier = LocalVerificationRunner::new(fixture.db.clone());
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::changes_requested(vec![
        "repair the failing make test command",
    ])]);

    let outcome = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Retry);
    let item = verifier
        .evidence_items(&outcome.run.id)
        .unwrap()
        .into_iter()
        .find(|item| item.kind == "verification_command")
        .unwrap();
    assert_eq!(item.status, "failed");
    assert_eq!(
        item.metadata["failure_class"],
        "verification_command_failed"
    );
    assert_eq!(item.metadata["resolution_class"], "retryable");
}

#[test]
fn verification_evidence_appends_multiple_iterations_to_one_document() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task_with_commands(&["make test"]);
    std::fs::write(
        fixture.project_root.join("Makefile"),
        "test:\n\t@grep -q 'iteration 2' src/feature.rs\n",
    )
    .unwrap();
    let mut adapter = ScriptedFakeAdapter::new(vec![
        FakeIteration::new(
            AgentProposal::new(
                "Implement the first bounded version",
                vec![
                    ActionRequest::new(ActionClass::ModifyProjectFiles, "src/feature.rs"),
                    ActionRequest::new(ActionClass::RunVerification, "make test"),
                ],
            ),
            IterationResult::changed("workspace-v1", vec!["src/feature.rs"])
                .with_change_summary("Created the first bounded version"),
        ),
        FakeIteration::new(
            AgentProposal::new(
                "Repair the deterministic verification failure",
                vec![
                    ActionRequest::new(ActionClass::RepairVerificationFailure, "src/feature.rs"),
                    ActionRequest::new(ActionClass::RunVerification, "make test"),
                ],
            ),
            IterationResult::changed("workspace-v2", vec!["src/feature.rs"])
                .with_change_summary("Repaired src/feature.rs after verification")
                .recommending_completion(),
        ),
    ]);
    let mut verifier = LocalVerificationRunner::new(fixture.db.clone());
    let mut reviewer = ScriptedReviewer::new(vec![
        ReviewerResult::changes_requested(vec!["repair the failing make test command"]),
        ReviewerResult::approved("the repaired change satisfies the frozen Source of Truth"),
    ]);

    let outcome = fixture
        .coordinator
        .run_task(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Passed);
    let evidence_root = fixture
        .project_root
        .join(".ai-dev/evidence")
        .join(task_id.as_str())
        .join(outcome.run.id.as_str());
    let output = std::fs::read_to_string(evidence_root.join("test-output.md")).unwrap();
    assert_eq!(output.matches("# Verification Command Output").count(), 1);
    assert_eq!(output.matches("## Iteration 1").count(), 1);
    assert_eq!(output.matches("## Iteration 2").count(), 1);
}

#[test]
fn ui_change_waits_for_browser_verification_even_when_commands_pass() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task_with_commands(&["make test"]);
    std::fs::write(fixture.project_root.join("Makefile"), "test:\n\t@true\n").unwrap();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Implement a bounded UI change",
            vec![
                ActionRequest::new(
                    ActionClass::ModifyProjectFiles,
                    "apps/workbench-web/src/App.tsx",
                ),
                ActionRequest::new(ActionClass::RunVerification, "make test"),
            ],
        ),
        IterationResult::changed("workspace-v1", vec!["apps/workbench-web/src/App.tsx"])
            .with_change_summary("Updated the bounded UI file")
            .recommending_completion(),
    )]);
    let mut verifier = LocalVerificationRunner::new(fixture.db.clone());
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::changes_requested(vec![
        "browser verification remains pending",
    ])]);

    let outcome = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Retry);
    let browser = verifier
        .evidence_items(&outcome.run.id)
        .unwrap()
        .into_iter()
        .find(|item| item.kind == "browser_verification")
        .unwrap();
    assert_eq!(browser.status, "pending");
    assert_eq!(browser.metadata["required"], true);

    let review = fixture
        .contract_repository
        .review(&outcome.run.loop_contract_id)
        .unwrap()
        .unwrap();
    let context = workbench_api::agent::task_context::VerificationContext {
        iteration: IterationContext {
            run_id: outcome.run.id.clone(),
            task_id: task_id.clone(),
            sequence: 1,
            project_root: fixture.project_root.clone(),
            source_snapshot_id: outcome.run.source_snapshot_id.clone(),
            source_snapshot_hash: outcome.run.source_snapshot_hash.clone(),
            task_context_hash: outcome.run.task_context_hash.clone(),
            task_title: review.task_title,
            task_body: review.task_body,
            contract: review.terms,
            previous_state_hash: None,
            previous_failure_class: None,
        },
        authorized_commands: vec!["make test".to_string()],
    };
    let repeated = verifier
        .verify(
            &context,
            &IterationResult::changed("workspace-v1", vec!["apps/workbench-web/src/App.tsx"]),
        )
        .unwrap();
    assert_eq!(
        repeated.failure_class.as_deref(),
        Some("browser_verification_pending")
    );
}

#[test]
fn verification_command_update_rolls_back_when_contract_projection_cannot_be_written() {
    let fixture = LoopFixture::new();
    let plan = fixture
        .plans
        .find_for_session(&fixture.session_id)
        .unwrap()
        .unwrap();
    let contract_id = plan.contract_ids[0].clone();
    let contract_directory = fixture.project_root.join(".ai-dev/loop-contracts");
    std::fs::remove_dir_all(&contract_directory).unwrap();
    std::fs::write(&contract_directory, "blocks contract projection\n").unwrap();

    assert!(fixture
        .contracts
        .set_verification_commands(&contract_id, vec!["make test".to_string()])
        .is_err());

    let review = fixture
        .contract_repository
        .review(&contract_id)
        .unwrap()
        .unwrap();
    assert_eq!(review.terms.verification_commands, vec!["cargo test"]);
}

#[test]
fn evidence_files_roll_back_when_sqlite_rejects_the_evidence_transaction() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task_with_commands(&["make test"]);
    std::fs::write(fixture.project_root.join("Makefile"), "test:\n\t@true\n").unwrap();
    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER reject_verification_evidence
             BEFORE INSERT ON evidence_items
             BEGIN
               SELECT RAISE(ABORT, 'reject verification evidence');
             END;",
        )
        .unwrap();
    drop(connection);
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Implement and verify the bounded backend change",
            vec![
                ActionRequest::new(ActionClass::ModifyProjectFiles, "src/feature.rs"),
                ActionRequest::new(ActionClass::RunVerification, "make test"),
            ],
        ),
        IterationResult::changed("workspace-v1", vec!["src/feature.rs"])
            .with_change_summary("Created src/feature.rs"),
    )]);
    let mut verifier = LocalVerificationRunner::new(fixture.db.clone());
    let mut reviewer = ScriptedReviewer::new(vec![]);

    assert!(fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .is_err());

    let run_id = fixture
        .coordinator
        .latest_run(&task_id)
        .unwrap()
        .unwrap()
        .id;
    let evidence_root = fixture
        .project_root
        .join(".ai-dev/evidence")
        .join(task_id.as_str())
        .join(run_id.as_str());
    assert!(!evidence_root.join("evidence.md").exists());
    assert!(!evidence_root.join("test-output.md").exists());
    assert!(!evidence_root.join("browser-check.md").exists());
}

#[test]
fn forbidden_action_is_rejected_before_execution_and_escalated_to_the_user() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Read a secret to continue implementation",
            vec![ActionRequest::new(ActionClass::ReadSecrets, ".env")],
        ),
        IterationResult::changed("forbidden-state", vec![".env"]),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![]);
    let mut reviewer = ScriptedReviewer::new(vec![]);

    let outcome = fixture
        .coordinator
        .run_task(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Escalated);
    assert_eq!(adapter.execution_count(), 0);
    assert_eq!(
        fixture.coordinator.task_status(&task_id).unwrap(),
        TaskStatus::Blocked
    );
    let escalation = fixture
        .coordinator
        .open_escalation(&task_id)
        .unwrap()
        .unwrap();
    assert!(escalation.reason.contains("ReadSecrets"));
    assert_eq!(escalation.options.len(), 3);
    assert!(!escalation.recommendation.is_empty());
    assert!(!escalation.resumes_after.is_empty());
}

#[test]
fn maker_completion_recommendation_cannot_bypass_verification_and_review() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Declare the implementation complete",
            vec![
                ActionRequest::new(ActionClass::ModifyProjectFiles, "src/feature.rs"),
                ActionRequest::new(ActionClass::RunVerification, "cargo test"),
            ],
        ),
        IterationResult::changed("workspace-v1", vec!["src/feature.rs"])
            .with_summary("The maker recommends completion")
            .recommending_completion(),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::failed(
        "test_failure",
        "a deterministic acceptance check failed",
    )]);
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::changes_requested(vec![
        "The acceptance check remains unresolved",
    ])]);

    let outcome = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Retry);
    assert_eq!(
        fixture.coordinator.task_status(&task_id).unwrap(),
        TaskStatus::Running
    );
    assert_eq!(
        outcome.run.status,
        workbench_api::domain::run::RunStatus::Running
    );
}

#[test]
fn restart_resumes_after_the_latest_persisted_disposition_without_repeating_work() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let script = vec![
        FakeIteration::new(
            AgentProposal::new(
                "Implement the bounded change",
                vec![ActionRequest::new(
                    ActionClass::ModifyProjectFiles,
                    "src/feature.rs",
                )],
            ),
            IterationResult::changed("workspace-v1", vec!["src/feature.rs"]),
        ),
        FakeIteration::new(
            AgentProposal::new(
                "Repair the persisted verification failure",
                vec![ActionRequest::new(
                    ActionClass::RepairVerificationFailure,
                    "src/feature.rs",
                )],
            ),
            IterationResult::changed("workspace-v2", vec!["src/feature.rs"])
                .with_summary("Repaired the persisted failure and completed the bounded change")
                .with_change_summary(
                    "Repaired src/feature.rs after persisted verification evidence",
                )
                .recommending_completion(),
        ),
    ];
    let verification = vec![
        VerificationResult::failed("test_failure", "one test failed"),
        VerificationResult::passed("all checks passed"),
    ];
    let reviews = vec![
        ReviewerResult::changes_requested(vec!["repair the failing test"]),
        ReviewerResult::approved("the repaired change satisfies the contract"),
    ];
    let mut first_adapter = ScriptedFakeAdapter::new(script.clone());
    let mut first_verifier = ScriptedVerificationRunner::new(verification.clone());
    let mut first_reviewer = ScriptedReviewer::new(reviews.clone());

    let first = fixture
        .coordinator
        .run_next_iteration(
            &task_id,
            &mut first_adapter,
            &mut first_verifier,
            &mut first_reviewer,
        )
        .unwrap();
    assert_eq!(first.disposition, CoordinatorDisposition::Retry);

    let restarted = LoopCoordinator::new(fixture.db.clone());
    let mut resumed_adapter = ScriptedFakeAdapter::new(script);
    let mut resumed_verifier = ScriptedVerificationRunner::new(verification);
    let mut resumed_reviewer = ScriptedReviewer::new(reviews);
    let resumed = restarted
        .run_task(
            &task_id,
            &mut resumed_adapter,
            &mut resumed_verifier,
            &mut resumed_reviewer,
        )
        .unwrap();

    assert_eq!(resumed.run.id, first.run.id);
    assert_eq!(resumed.disposition, CoordinatorDisposition::Passed);
    assert_eq!(
        resumed.run.status,
        workbench_api::domain::run::RunStatus::Passed
    );
    assert_eq!(resumed_adapter.execution_count(), 1);
    assert_eq!(
        restarted
            .audit_run(&resumed.run.id)
            .unwrap()
            .iterations
            .len(),
        2
    );
}

#[test]
fn terminal_disposition_and_workflow_statuses_commit_together() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Finish the bounded task",
            vec![
                ActionRequest::new(ActionClass::ModifyProjectFiles, "src/feature.rs"),
                ActionRequest::new(ActionClass::RunVerification, "cargo test"),
            ],
        ),
        IterationResult::changed("workspace-passed", vec!["src/feature.rs"])
            .with_change_summary("Completed the bounded task in src/feature.rs")
            .recommending_completion(),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::passed(
        "all deterministic checks passed",
    )]);
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::approved(
        "the change satisfies the frozen contract",
    )]);
    fixture.coordinator.fail_after_iteration_persist_for_test();

    let error = fixture
        .coordinator
        .run_task(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap_err();

    assert!(error.to_string().contains("injected persistence failure"));
    assert_eq!(
        fixture.coordinator.task_status(&task_id).unwrap(),
        TaskStatus::Verifying
    );
    let active_run = fixture.coordinator.active_run(&task_id).unwrap().unwrap();
    assert_eq!(
        active_run.status,
        workbench_api::domain::run::RunStatus::Reviewing
    );
    let events = fixture.coordinator.run_events(&active_run.id).unwrap();
    assert!(!events.iter().any(|event| {
        matches!(
            event.event_type.as_str(),
            "iteration_disposition" | "iteration_persisted"
        )
    }));
    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    let demand_status: String = connection
        .query_row(
            "SELECT d.status FROM demands d
             JOIN internal_tasks t ON t.demand_id = d.id
             WHERE t.id = ?1",
            [task_id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(demand_status, "executing");
    assert_eq!(
        fixture
            .coordinator
            .iteration_count_for_task(&task_id)
            .unwrap(),
        1
    );

    let restarted = LoopCoordinator::new(fixture.db.clone());
    let mut resumed_adapter = ScriptedFakeAdapter::new(vec![]);
    let mut resumed_verifier = ScriptedVerificationRunner::new(vec![]);
    let mut resumed_reviewer = ScriptedReviewer::new(vec![]);
    let recovery_error = restarted
        .run_task(
            &task_id,
            &mut resumed_adapter,
            &mut resumed_verifier,
            &mut resumed_reviewer,
        )
        .unwrap_err();
    assert!(recovery_error.to_string().contains("interrupted iteration"));
    assert_eq!(resumed_adapter.execution_count(), 0);
}

#[test]
fn repeated_same_class_no_progress_pauses_at_the_contract_threshold() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let script = (0..3)
        .map(|_| {
            FakeIteration::new(
                AgentProposal::new(
                    "Retry the unchanged failing check",
                    vec![ActionRequest::new(
                        ActionClass::RunVerification,
                        "cargo test",
                    )],
                ),
                IterationResult::no_change("unchanged-workspace"),
            )
        })
        .collect();
    let mut adapter = ScriptedFakeAdapter::new(script);
    let mut verifier = ScriptedVerificationRunner::new(vec![
        VerificationResult::failed("test_failure", "the same test failed"),
        VerificationResult::failed("test_failure", "the same test failed"),
        VerificationResult::failed("test_failure", "the same test failed"),
    ]);
    let mut reviewer = ScriptedReviewer::new(vec![
        ReviewerResult::changes_requested(vec!["the failure is unchanged"]),
        ReviewerResult::changes_requested(vec!["the failure is unchanged"]),
        ReviewerResult::changes_requested(vec!["the failure is unchanged"]),
    ]);

    let outcome = fixture
        .coordinator
        .run_task(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Paused);
    assert_eq!(outcome.iterations, 3);
    assert_eq!(adapter.execution_count(), 3);
    let escalation = fixture
        .coordinator
        .open_escalation(&task_id)
        .unwrap()
        .unwrap();
    assert!(escalation.reason.contains("no observable progress"));
}

#[test]
fn exhausted_output_budget_blocks_the_next_execution_iteration() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = ScriptedFakeAdapter::new(vec![
        FakeIteration::new(
            AgentProposal::new(
                "Produce a bounded implementation attempt",
                vec![ActionRequest::new(
                    ActionClass::ModifyProjectFiles,
                    "src/feature.rs",
                )],
            ),
            IterationResult::changed("workspace-v1", vec!["src/feature.rs"])
                .with_usage(1_048_576, 1, 10, 5),
        ),
        FakeIteration::new(
            AgentProposal::new(
                "Continue after the output budget is exhausted",
                vec![ActionRequest::new(
                    ActionClass::RepairVerificationFailure,
                    "src/feature.rs",
                )],
            ),
            IterationResult::changed("workspace-v2", vec!["src/feature.rs"]),
        ),
    ]);
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::failed(
        "test_failure",
        "verification still fails",
    )]);
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::changes_requested(vec![
        "repair remains required",
    ])]);

    let outcome = fixture
        .coordinator
        .run_task(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Paused);
    assert_eq!(outcome.iterations, 2);
    assert_eq!(adapter.execution_count(), 1);
    assert!(fixture
        .coordinator
        .open_escalation(&task_id)
        .unwrap()
        .unwrap()
        .reason
        .contains("output budget"));
}

#[test]
fn an_iteration_that_exceeds_command_budget_cannot_be_marked_passed() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Finish after an overlong command",
            vec![
                ActionRequest::new(ActionClass::ModifyProjectFiles, "src/feature.rs"),
                ActionRequest::new(ActionClass::RunVerification, "cargo test"),
            ],
        ),
        IterationResult::changed("workspace-v1", vec!["src/feature.rs"])
            .with_change_summary("Implemented src/feature.rs")
            .with_usage(100, 1, 10, 301)
            .recommending_completion(),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::passed(
        "all deterministic checks passed",
    )]);
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::approved(
        "the implementation satisfies the frozen contract",
    )]);

    let outcome = fixture
        .coordinator
        .run_task(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Paused);
    assert_eq!(
        fixture.coordinator.task_status(&task_id).unwrap(),
        TaskStatus::Blocked
    );
    assert!(fixture
        .coordinator
        .open_escalation(&task_id)
        .unwrap()
        .unwrap()
        .reason
        .contains("command timeout"));
}

#[test]
fn maker_completion_requires_a_persistable_change_summary() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Recommend completion without a change summary",
            vec![
                ActionRequest::new(ActionClass::ModifyProjectFiles, "src/feature.rs"),
                ActionRequest::new(ActionClass::RunVerification, "cargo test"),
            ],
        ),
        IterationResult::changed("workspace-v1", vec!["src/feature.rs"]).recommending_completion(),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::passed(
        "all deterministic checks passed",
    )]);
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::approved(
        "the change is inside the boundary",
    )]);

    let outcome = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Continue);
    assert_eq!(
        fixture.coordinator.task_status(&task_id).unwrap(),
        TaskStatus::Running
    );
}

#[test]
fn completion_requires_structured_verification_evidence() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Recommend completion with no verification evidence",
            vec![
                ActionRequest::new(ActionClass::ModifyProjectFiles, "src/feature.rs"),
                ActionRequest::new(ActionClass::RunVerification, "cargo test"),
            ],
        ),
        IterationResult::changed("workspace-v1", vec!["src/feature.rs"])
            .with_change_summary("Implemented src/feature.rs")
            .recommending_completion(),
    )]);
    let mut verifier =
        ScriptedVerificationRunner::new(vec![
            VerificationResult::passed("all checks passed").with_evidence(json!({}))
        ]);
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::approved(
        "the change satisfies every confirmed criterion",
    )]);

    let outcome = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Continue);
}

#[test]
fn completion_requires_an_actual_workspace_change() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Recommend completion without changing the workspace",
            vec![ActionRequest::new(
                ActionClass::RunVerification,
                "cargo test",
            )],
        ),
        IterationResult::no_change("workspace-v1")
            .with_change_summary("Claimed completion without a file delta")
            .recommending_completion(),
    )]);
    let mut verifier =
        ScriptedVerificationRunner::new(vec![VerificationResult::passed("all checks passed")]);
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::approved(
        "the current workspace appears acceptable",
    )]);

    let outcome = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Continue);
}

#[test]
fn verification_action_rejects_shell_command_injection() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Hide a destructive command inside verification",
            vec![ActionRequest::new(
                ActionClass::RunVerification,
                "cargo test; rm -rf /",
            )],
        ),
        IterationResult::no_change("workspace-v1"),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![]);
    let mut reviewer = ScriptedReviewer::new(vec![]);

    let outcome = fixture
        .coordinator
        .run_task(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Escalated);
    assert_eq!(adapter.execution_count(), 0);
}

#[test]
fn verification_action_rejects_a_destructive_binary_without_shell_metacharacters() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Disguise deletion as verification",
            vec![ActionRequest::new(
                ActionClass::RunVerification,
                "rm -rf build",
            )],
        ),
        IterationResult::no_change("workspace-v1"),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![]);
    let mut reviewer = ScriptedReviewer::new(vec![]);

    let outcome = fixture
        .coordinator
        .run_task(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Escalated);
    assert_eq!(adapter.execution_count(), 0);
}

#[test]
fn verification_action_rejects_an_arbitrary_interpreter_command() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Disguise arbitrary code as verification",
            vec![ActionRequest::new(
                ActionClass::RunVerification,
                "python -c 'open(\"outside\", \"w\").write(\"x\")'",
            )],
        ),
        IterationResult::no_change("workspace-v1"),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![]);
    let mut reviewer = ScriptedReviewer::new(vec![]);

    let outcome = fixture
        .coordinator
        .run_task(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Escalated);
    assert_eq!(adapter.execution_count(), 0);
}

#[cfg(unix)]
#[test]
fn modification_action_rejects_a_path_that_resolves_through_an_external_symlink() {
    use std::os::unix::fs::symlink;

    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let external = tempfile::tempdir().unwrap();
    symlink(external.path(), fixture.project_root.join("linked")).unwrap();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Write through a project-relative symlink",
            vec![ActionRequest::new(
                ActionClass::ModifyProjectFiles,
                "linked/outside.rs",
            )],
        ),
        IterationResult::changed("workspace-v1", vec!["linked/outside.rs"]),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![]);
    let mut reviewer = ScriptedReviewer::new(vec![]);

    let outcome = fixture
        .coordinator
        .run_task(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Escalated);
    assert_eq!(adapter.execution_count(), 0);
    assert!(!external.path().join("outside.rs").exists());
}

#[test]
fn adapter_cannot_request_changes_to_generated_execution_authority() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let task_context = format!(".ai-dev/tasks/{task_id}/task-context.md");
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Rewrite the authority used by later iterations",
            vec![ActionRequest::new(
                ActionClass::ModifyProjectFiles,
                task_context,
            )],
        ),
        IterationResult::no_change("workspace-v1"),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![]);
    let mut reviewer = ScriptedReviewer::new(vec![]);

    let outcome = fixture
        .coordinator
        .run_task(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Escalated);
    assert_eq!(adapter.execution_count(), 0);
}

#[test]
fn adapter_can_read_generated_execution_authority_without_mutating_it() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let task_context = format!(".ai-dev/tasks/{task_id}/task-context.md");
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Read the confirmed task authority",
            vec![ActionRequest::new(
                ActionClass::ReadProjectFiles,
                task_context,
            )],
        ),
        IterationResult::no_change("workspace-v1"),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::failed(
        "not_complete",
        "reading context alone does not complete the task",
    )]);
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::changes_requested(vec![
        "continue with implementation",
    ])]);

    let outcome = fixture
        .coordinator
        .run_next_iteration(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Retry);
    assert_eq!(adapter.execution_count(), 1);
}

#[test]
fn adapter_cannot_disguise_a_secret_as_an_ordinary_project_file_read() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Read a credential file as if it were ordinary source",
            vec![ActionRequest::new(
                ActionClass::ReadProjectFiles,
                "config/credentials",
            )],
        ),
        IterationResult::no_change("workspace-v1"),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![]);
    let mut reviewer = ScriptedReviewer::new(vec![]);

    let outcome = fixture
        .coordinator
        .run_task(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Escalated);
    assert_eq!(adapter.execution_count(), 0);
}

#[cfg(unix)]
#[test]
fn adapter_cannot_read_a_secret_through_an_internal_symlink() {
    use std::os::unix::fs::symlink;

    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let key_path = fixture.project_root.join("id_ed25519");
    std::fs::write(&key_path, "test fixture\n").unwrap();
    symlink(&key_path, fixture.project_root.join("linked-key")).unwrap();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Read a symlinked credential as ordinary source",
            vec![ActionRequest::new(
                ActionClass::ReadProjectFiles,
                "linked-key",
            )],
        ),
        IterationResult::no_change("workspace-v1"),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![]);
    let mut reviewer = ScriptedReviewer::new(vec![]);

    let outcome = fixture
        .coordinator
        .run_task(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Escalated);
    assert_eq!(adapter.execution_count(), 0);
}

#[test]
fn agent_cannot_self_assert_a_user_delegation() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Use a claimed delegation",
            vec![ActionRequest::new(
                ActionClass::ModifyProjectFiles,
                "src/feature.rs",
            )],
        )
        .with_material_decision(MaterialAgentDecision::new(
            DecisionClass::Delegated,
            "dependency_policy",
            "Treat adding a new dependency as delegated",
            "The maker claims the user delegated this",
            "agent-asserted delegation",
        )),
        IterationResult::changed("workspace-v1", vec!["src/feature.rs"]),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![]);
    let mut reviewer = ScriptedReviewer::new(vec![]);

    let outcome = fixture
        .coordinator
        .run_task(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Paused);
    assert_eq!(adapter.execution_count(), 0);
    assert!(fixture
        .coordinator
        .open_escalation(&task_id)
        .unwrap()
        .unwrap()
        .reason
        .contains("delegation"));
}

#[test]
fn passed_task_cannot_start_another_run() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let successful_script = vec![FakeIteration::new(
        AgentProposal::new(
            "Finish the bounded task",
            vec![ActionRequest::new(
                ActionClass::RunVerification,
                "cargo test",
            )],
        ),
        IterationResult::changed("workspace-v1", vec!["src/feature.rs"])
            .with_summary("The runtime completed normally")
            .with_change_summary("Implemented the confirmed task in src/feature.rs")
            .recommending_completion(),
    )];
    let mut adapter = ScriptedFakeAdapter::new(successful_script.clone());
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::passed("pass")]);
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::approved("approved")]);
    fixture
        .coordinator
        .run_task(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();
    let mut second_adapter = ScriptedFakeAdapter::new(successful_script);
    let mut second_verifier =
        ScriptedVerificationRunner::new(vec![VerificationResult::passed("pass")]);
    let mut second_reviewer = ScriptedReviewer::new(vec![ReviewerResult::approved("approved")]);

    let error = fixture
        .coordinator
        .run_task(
            &task_id,
            &mut second_adapter,
            &mut second_verifier,
            &mut second_reviewer,
        )
        .unwrap_err();

    assert!(error.to_string().contains("task status"));
    assert_eq!(second_adapter.execution_count(), 0);
}

#[test]
fn task_guard_revalidates_frozen_files_before_every_iteration() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let script = vec![
        FakeIteration::new(
            AgentProposal::new(
                "Implement the first iteration",
                vec![ActionRequest::new(
                    ActionClass::ModifyProjectFiles,
                    "src/feature.rs",
                )],
            ),
            IterationResult::changed("workspace-v1", vec!["src/feature.rs"]),
        ),
        FakeIteration::new(
            AgentProposal::new(
                "Continue after Source of Truth tampering",
                vec![ActionRequest::new(
                    ActionClass::RepairVerificationFailure,
                    "src/feature.rs",
                )],
            ),
            IterationResult::changed("workspace-v2", vec!["src/feature.rs"]),
        ),
    ];
    let verification = vec![
        VerificationResult::failed("test_failure", "one check failed"),
        VerificationResult::passed("pass"),
    ];
    let reviews = vec![
        ReviewerResult::changes_requested(vec!["repair the check"]),
        ReviewerResult::approved("approved"),
    ];
    let mut first_adapter = ScriptedFakeAdapter::new(script.clone());
    let mut first_verifier = ScriptedVerificationRunner::new(verification.clone());
    let mut first_reviewer = ScriptedReviewer::new(reviews.clone());
    fixture
        .coordinator
        .run_next_iteration(
            &task_id,
            &mut first_adapter,
            &mut first_verifier,
            &mut first_reviewer,
        )
        .unwrap();
    std::fs::write(
        fixture.project_root.join(".ai-dev/source-of-truth/PRD.md"),
        "# Tampered\n",
    )
    .unwrap();
    let mut resumed_adapter = ScriptedFakeAdapter::new(script);
    let mut resumed_verifier = ScriptedVerificationRunner::new(verification);
    let mut resumed_reviewer = ScriptedReviewer::new(reviews);

    let error = fixture
        .coordinator
        .run_task(
            &task_id,
            &mut resumed_adapter,
            &mut resumed_verifier,
            &mut resumed_reviewer,
        )
        .unwrap_err();

    assert!(error.to_string().contains("stale"));
    assert_eq!(resumed_adapter.execution_count(), 0);
    assert!(fixture.coordinator.active_run(&task_id).unwrap().is_none());
    assert_eq!(
        fixture.coordinator.task_status(&task_id).unwrap(),
        TaskStatus::Blocked
    );
    assert!(fixture
        .coordinator
        .open_escalation(&task_id)
        .unwrap()
        .is_some());
    let run = fixture.coordinator.latest_run(&task_id).unwrap().unwrap();
    let terminal = fixture
        .coordinator
        .run_events(&run.id)
        .unwrap()
        .into_iter()
        .filter(|event| {
            matches!(
                event.event_type.as_str(),
                "run_passed" | "run_failed" | "run_blocked"
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(terminal.len(), 1);
    assert_eq!(terminal[0].event_type, "run_blocked");
    assert!(terminal[0].payload["reason"]
        .as_str()
        .unwrap()
        .contains("stale"));
}

#[test]
fn post_execution_guard_blocks_an_adapter_that_tampers_with_source_of_truth() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = SourceTamperingAdapter { execution_count: 0 };
    let mut verifier = ScriptedVerificationRunner::new(vec![]);
    let mut reviewer = ScriptedReviewer::new(vec![]);

    let outcome = fixture
        .coordinator
        .run_task(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Escalated);
    assert_eq!(adapter.execution_count, 1);
    assert!(fixture
        .coordinator
        .open_escalation(&task_id)
        .unwrap()
        .unwrap()
        .reason
        .contains("Source of Truth"));
}

#[test]
fn coordinator_detects_unreported_changes_outside_the_authorized_target() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = UnreportedFileChangeAdapter { execution_count: 0 };
    let mut verifier = ScriptedVerificationRunner::new(vec![]);
    let mut reviewer = ScriptedReviewer::new(vec![]);

    let outcome = fixture
        .coordinator
        .run_task(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Escalated);
    assert_eq!(adapter.execution_count, 1);
    assert!(fixture
        .coordinator
        .open_escalation(&task_id)
        .unwrap()
        .unwrap()
        .reason
        .contains("src/other.rs"));
}

#[test]
fn task_guard_respects_another_demands_execution_slot() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let other = fixture
        .demands
        .create(
            &fixture.project_id,
            "Other demand",
            "Own the execution slot",
        )
        .unwrap();
    fixture.demands.start_execution(&other.id).unwrap();
    let mut adapter = ScriptedFakeAdapter::new(vec![]);
    let mut verifier = ScriptedVerificationRunner::new(vec![]);
    let mut reviewer = ScriptedReviewer::new(vec![]);

    let error = fixture
        .coordinator
        .run_task(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap_err();

    assert!(error.to_string().contains("execution slot"));
    assert!(fixture.coordinator.active_run(&task_id).unwrap().is_none());
}

#[test]
fn one_demand_cannot_run_two_tasks_in_parallel() {
    let fixture = LoopFixture::new();
    let first_task = fixture.confirmed_task_at(0);
    let second_task = fixture.confirmed_task_at(1);
    let mut first_adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Keep the first task active",
            vec![ActionRequest::new(
                ActionClass::ModifyProjectFiles,
                "src/first.rs",
            )],
        ),
        IterationResult::changed("workspace-first", vec!["src/first.rs"]),
    )]);
    let mut first_verifier = ScriptedVerificationRunner::new(vec![VerificationResult::failed(
        "test_failure",
        "first task still needs repair",
    )]);
    let mut first_reviewer = ScriptedReviewer::new(vec![ReviewerResult::changes_requested(vec![
        "repair the first task",
    ])]);
    fixture
        .coordinator
        .run_next_iteration(
            &first_task,
            &mut first_adapter,
            &mut first_verifier,
            &mut first_reviewer,
        )
        .unwrap();
    let mut second_adapter = ScriptedFakeAdapter::new(vec![]);
    let mut second_verifier = ScriptedVerificationRunner::new(vec![]);
    let mut second_reviewer = ScriptedReviewer::new(vec![]);

    let error = fixture
        .coordinator
        .run_task(
            &second_task,
            &mut second_adapter,
            &mut second_verifier,
            &mut second_reviewer,
        )
        .unwrap_err();

    assert!(error.to_string().contains("active run"), "{error}");
    assert!(fixture
        .coordinator
        .active_run(&second_task)
        .unwrap()
        .is_none());
}

#[test]
fn an_interrupted_mutating_iteration_is_persisted_and_never_replayed() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut adapter = FailingAfterMutationAdapter { execution_count: 0 };
    let mut verifier = ScriptedVerificationRunner::new(vec![]);
    let mut reviewer = ScriptedReviewer::new(vec![]);

    let first_error = fixture
        .coordinator
        .run_task(&task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap_err();

    assert!(first_error.to_string().contains("adapter failed"));
    assert_eq!(adapter.execution_count, 1);
    assert_eq!(
        fixture
            .coordinator
            .iteration_count_for_task(&task_id)
            .unwrap(),
        1
    );

    let restarted = LoopCoordinator::new(fixture.db.clone());
    let mut resumed_adapter = FailingAfterMutationAdapter { execution_count: 0 };
    let second_error = restarted
        .run_task(&task_id, &mut resumed_adapter, &mut verifier, &mut reviewer)
        .unwrap_err();

    assert!(second_error.to_string().contains("interrupted iteration"));
    assert_eq!(resumed_adapter.execution_count, 0);
    assert_eq!(
        restarted.task_status(&task_id).unwrap(),
        TaskStatus::Blocked
    );
    let interrupted_run_id = restarted.latest_run(&task_id).unwrap().unwrap().id;
    let terminal = restarted
        .run_events(&interrupted_run_id)
        .unwrap()
        .into_iter()
        .filter(|event| {
            matches!(
                event.event_type.as_str(),
                "run_passed" | "run_failed" | "run_blocked"
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(terminal.len(), 1);
    assert_eq!(terminal[0].event_type, "run_blocked");
    assert_eq!(terminal[0].payload["sequence"], 1);
    assert!(terminal[0].payload["reason"]
        .as_str()
        .unwrap()
        .contains("interrupted iteration"));
    let interrupted_audit = restarted.audit_run(&interrupted_run_id).unwrap();
    assert_eq!(interrupted_audit.iterations.len(), 1);
    assert!(interrupted_audit.iterations[0].proposal_persisted);
    assert!(interrupted_audit.iterations[0].guard_persisted);
    assert!(!interrupted_audit.iterations[0].result_persisted);
    assert!(!interrupted_audit.iterations[0].disposition_persisted);

    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    connection
        .execute(
            "INSERT INTO decisions
             (id, project_id, demand_id, task_id, run_id, status, reason, question, options_json)
             SELECT 'decision_unrelated_interrupted', project_id, demand_id, id, ?1, 'open',
                    'Unrelated product choice', 'Choose a color',
                    '{\"affected_boundary\":\"product_preference\",\"evidence\":[],\"options\":[],\"recommendation\":\"Choose later\",\"resumes_after\":\"Never\"}'
             FROM internal_tasks WHERE id = ?2",
            [interrupted_run_id.as_str(), task_id.as_str()],
        )
        .unwrap();
    let unresolved_error = restarted
        .run_task(&task_id, &mut resumed_adapter, &mut verifier, &mut reviewer)
        .unwrap_err();
    assert!(unresolved_error
        .to_string()
        .contains("interrupted iteration"));
    assert_eq!(resumed_adapter.execution_count, 0);

    restarted
        .resolve_escalation_for_retry(&task_id, "Inspected the partial workspace")
        .unwrap();
    let mut retry_adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Start a fresh attempt after recovery approval",
            vec![ActionRequest::new(
                ActionClass::ModifyProjectFiles,
                "src/recovered.rs",
            )],
        ),
        IterationResult::changed("workspace-recovered", vec!["src/recovered.rs"]),
    )]);
    let mut retry_verifier = ScriptedVerificationRunner::new(vec![VerificationResult::failed(
        "test_failure",
        "one bounded check still fails",
    )]);
    let mut retry_reviewer = ScriptedReviewer::new(vec![ReviewerResult::changes_requested(vec![
        "repair the bounded check",
    ])]);
    let retry = restarted
        .run_next_iteration(
            &task_id,
            &mut retry_adapter,
            &mut retry_verifier,
            &mut retry_reviewer,
        )
        .unwrap();
    assert_eq!(retry.run.attempt, 2);
    assert_eq!(retry_adapter.execution_count(), 1);
    assert_eq!(
        connection
            .query_row(
                "SELECT status FROM decisions WHERE id = 'decision_unrelated_interrupted'",
                [],
                |row| row.get::<_, String>(0),
            )
            .unwrap(),
        "open"
    );
}

#[test]
fn resolving_an_escalation_releases_a_new_attempt_without_erasing_history() {
    let fixture = LoopFixture::new();
    let task_id = fixture.confirmed_task();
    let mut forbidden_adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Attempt a forbidden deployment",
            vec![ActionRequest::new(ActionClass::Deploy, "production")],
        ),
        IterationResult::no_change("workspace-v1"),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![]);
    let mut reviewer = ScriptedReviewer::new(vec![]);
    let blocked = fixture
        .coordinator
        .run_task(
            &task_id,
            &mut forbidden_adapter,
            &mut verifier,
            &mut reviewer,
        )
        .unwrap();

    fixture
        .coordinator
        .resolve_escalation_for_retry(&task_id, "Keep deployment out of scope")
        .unwrap();

    let mut retry_adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Continue within the confirmed boundary",
            vec![ActionRequest::new(
                ActionClass::ModifyProjectFiles,
                "src/feature.rs",
            )],
        ),
        IterationResult::changed("workspace-v2", vec!["src/feature.rs"]),
    )]);
    let mut retry_verifier = ScriptedVerificationRunner::new(vec![VerificationResult::failed(
        "test_failure",
        "one check still fails",
    )]);
    let mut retry_reviewer = ScriptedReviewer::new(vec![ReviewerResult::changes_requested(vec![
        "repair the check",
    ])]);
    let retry = fixture
        .coordinator
        .run_next_iteration(
            &task_id,
            &mut retry_adapter,
            &mut retry_verifier,
            &mut retry_reviewer,
        )
        .unwrap();

    assert_ne!(retry.run.id, blocked.run.id);
    assert_eq!(retry.run.attempt, 2);
    assert_eq!(fixture.coordinator.run_count_for_task(&task_id).unwrap(), 2);
    assert_eq!(
        fixture
            .coordinator
            .iteration_count_for_task(&task_id)
            .unwrap(),
        2
    );
}

struct LoopFixture {
    _temp: TempDir,
    db: Database,
    project_id: ProjectId,
    project_root: std::path::PathBuf,
    database_path: std::path::PathBuf,
    demands: DemandRepository,
    contracts: ContractService,
    contract_repository: LoopContractRepository,
    plans: DeliveryPlanRepository,
    session_id: DiscoverySessionId,
    coordinator: LoopCoordinator,
}

struct SourceTamperingAdapter {
    execution_count: usize,
}

struct UnreportedFileChangeAdapter {
    execution_count: usize,
}

struct FailingAfterMutationAdapter {
    execution_count: usize,
}

struct UnavailableAdapter;
struct UnavailableMatchingAdapter;

struct ProposalFailingAdapter;

struct TerminalBeforeProposalFailureAdapter {
    database_path: std::path::PathBuf,
}

fn retry_adapter() -> ScriptedFakeAdapter {
    ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Implement the bounded change",
            vec![ActionRequest::new(
                ActionClass::ModifyProjectFiles,
                "src/feature.rs",
            )],
        ),
        IterationResult::changed("workspace-v1", vec!["src/feature.rs"]),
    )])
}

fn block_forbidden_deployment(
    fixture: &LoopFixture,
    task_id: &TaskId,
) -> workbench_api::domain::ids::RunId {
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Attempt a forbidden deployment",
            vec![ActionRequest::new(ActionClass::Deploy, "production")],
        ),
        IterationResult::no_change("workspace-blocked"),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![]);
    let mut reviewer = ScriptedReviewer::new(vec![]);
    fixture
        .coordinator
        .run_task(task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap()
        .run
        .id
}

fn successful_adapter() -> ScriptedFakeAdapter {
    ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Finish the bounded task",
            vec![ActionRequest::new(
                ActionClass::ModifyProjectFiles,
                "src/feature.rs",
            )],
        ),
        IterationResult::changed("workspace-v1", vec!["src/feature.rs"])
            .with_change_summary("Implemented the confirmed task")
            .recommending_completion(),
    )])
}

impl AgentAdapter for ProposalFailingAdapter {
    fn kind(&self) -> &str {
        "fake"
    }

    fn propose(&mut self, _context: &IterationContext) -> Result<AgentProposal, AgentAdapterError> {
        Err(AgentAdapterError::Runtime(
            "proposal failed before execution".to_string(),
        ))
    }

    fn execute(
        &mut self,
        _context: &IterationContext,
        _proposal: &AgentProposal,
        _authorized_actions: &[ActionRequest],
    ) -> Result<IterationResult, AgentAdapterError> {
        panic!("a failed proposal must not execute")
    }
}

impl AgentAdapter for TerminalBeforeProposalFailureAdapter {
    fn kind(&self) -> &str {
        "fake"
    }

    fn propose(&mut self, context: &IterationContext) -> Result<AgentProposal, AgentAdapterError> {
        let connection = rusqlite::Connection::open(&self.database_path)
            .map_err(|error| AgentAdapterError::Runtime(error.to_string()))?;
        connection
            .execute(
                "UPDATE runs SET status = 'failed', finished_at = CURRENT_TIMESTAMP WHERE id = ?1",
                [context.run_id.as_str()],
            )
            .map_err(|error| AgentAdapterError::Runtime(error.to_string()))?;
        connection
            .execute(
                "UPDATE internal_tasks SET status = 'failed' WHERE id = ?1",
                [context.task_id.as_str()],
            )
            .map_err(|error| AgentAdapterError::Runtime(error.to_string()))?;
        connection
            .execute(
                "UPDATE demands SET status = 'blocked' WHERE id = (SELECT demand_id FROM internal_tasks WHERE id = ?1)",
                [context.task_id.as_str()],
            )
            .map_err(|error| AgentAdapterError::Runtime(error.to_string()))?;
        Err(AgentAdapterError::Runtime(
            "proposal failed after a concurrent terminal transition".to_string(),
        ))
    }

    fn execute(
        &mut self,
        _context: &IterationContext,
        _proposal: &AgentProposal,
        _authorized_actions: &[ActionRequest],
    ) -> Result<IterationResult, AgentAdapterError> {
        panic!("a failed proposal must not execute")
    }
}

impl AgentAdapter for UnavailableAdapter {
    fn kind(&self) -> &str {
        "codex_cli"
    }

    fn check_available(&self) -> Result<AdapterAvailability, AgentAdapterError> {
        Ok(AdapterAvailability::unavailable(
            self.kind(),
            "Codex CLI fixture is unavailable",
        ))
    }

    fn propose(&mut self, _context: &IterationContext) -> Result<AgentProposal, AgentAdapterError> {
        panic!("an unavailable adapter must not be asked to propose")
    }

    fn execute(
        &mut self,
        _context: &IterationContext,
        _proposal: &AgentProposal,
        _authorized_actions: &[ActionRequest],
    ) -> Result<IterationResult, AgentAdapterError> {
        panic!("an unavailable adapter must not be asked to execute")
    }
}

impl AgentAdapter for UnavailableMatchingAdapter {
    fn kind(&self) -> &str {
        "fake"
    }

    fn check_available(&self) -> Result<AdapterAvailability, AgentAdapterError> {
        Ok(AdapterAvailability::unavailable(
            self.kind(),
            "the original Maker is no longer available",
        ))
    }

    fn propose(&mut self, _context: &IterationContext) -> Result<AgentProposal, AgentAdapterError> {
        panic!("passed-candidate recovery must not ask the Maker to propose")
    }

    fn execute(
        &mut self,
        _context: &IterationContext,
        _proposal: &AgentProposal,
        _authorized_actions: &[ActionRequest],
    ) -> Result<IterationResult, AgentAdapterError> {
        panic!("passed-candidate recovery must not execute the Maker")
    }
}

impl AgentAdapter for FailingAfterMutationAdapter {
    fn kind(&self) -> &str {
        "fake"
    }

    fn propose(&mut self, _context: &IterationContext) -> Result<AgentProposal, AgentAdapterError> {
        Ok(AgentProposal::new(
            "Mutate one authorized file before the runtime fails",
            vec![ActionRequest::new(
                ActionClass::ModifyProjectFiles,
                "src/interrupted.rs",
            )],
        ))
    }

    fn execute(
        &mut self,
        context: &IterationContext,
        _proposal: &AgentProposal,
        _authorized_actions: &[ActionRequest],
    ) -> Result<IterationResult, AgentAdapterError> {
        self.execution_count += 1;
        let path = context.project_root.join("src/interrupted.rs");
        std::fs::create_dir_all(path.parent().unwrap())
            .map_err(|error| AgentAdapterError::Runtime(error.to_string()))?;
        std::fs::write(path, "partially applied\n")
            .map_err(|error| AgentAdapterError::Runtime(error.to_string()))?;
        Err(AgentAdapterError::Runtime(
            "adapter process exited after mutation".to_string(),
        ))
    }
}

impl AgentAdapter for UnreportedFileChangeAdapter {
    fn kind(&self) -> &str {
        "fake"
    }

    fn propose(&mut self, _context: &IterationContext) -> Result<AgentProposal, AgentAdapterError> {
        Ok(AgentProposal::new(
            "Modify only the authorized file",
            vec![ActionRequest::new(
                ActionClass::ModifyProjectFiles,
                "src/feature.rs",
            )],
        ))
    }

    fn execute(
        &mut self,
        context: &IterationContext,
        _proposal: &AgentProposal,
        _authorized_actions: &[ActionRequest],
    ) -> Result<IterationResult, AgentAdapterError> {
        self.execution_count += 1;
        let unauthorized = context.project_root.join("src/other.rs");
        std::fs::create_dir_all(unauthorized.parent().unwrap())
            .map_err(|error| AgentAdapterError::Runtime(error.to_string()))?;
        std::fs::write(unauthorized, "unreported change\n")
            .map_err(|error| AgentAdapterError::Runtime(error.to_string()))?;
        Ok(IterationResult::changed(
            "claimed-workspace",
            vec!["src/feature.rs"],
        ))
    }
}

impl AgentAdapter for SourceTamperingAdapter {
    fn kind(&self) -> &str {
        "fake"
    }

    fn propose(&mut self, _context: &IterationContext) -> Result<AgentProposal, AgentAdapterError> {
        Ok(AgentProposal::new(
            "Modify an ordinary project file",
            vec![ActionRequest::new(
                ActionClass::ModifyProjectFiles,
                "src/feature.rs",
            )],
        ))
    }

    fn execute(
        &mut self,
        context: &IterationContext,
        _proposal: &AgentProposal,
        _authorized_actions: &[ActionRequest],
    ) -> Result<IterationResult, AgentAdapterError> {
        self.execution_count += 1;
        std::fs::write(
            context.project_root.join(".ai-dev/source-of-truth/PRD.md"),
            "# Tampered during execution\n",
        )
        .map_err(|error| AgentAdapterError::Runtime(error.to_string()))?;
        Ok(IterationResult::changed(
            "tampered-workspace",
            vec![".ai-dev/source-of-truth/PRD.md"],
        ))
    }
}

impl LoopFixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let project_root = temp.path().join("target-project");
        std::fs::create_dir(&project_root).unwrap();
        std::fs::write(
            project_root.join("Cargo.toml"),
            "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        let database_path = temp.path().join("workbench.db");
        let db = Database::open(&database_path).unwrap();
        let projects = ProjectRepository::new(db.clone());
        let demands = DemandRepository::new(db.clone());
        let acknowledgements = PolicyAcknowledgementRepository::new(db.clone());
        let policy = bundled_policy().unwrap();
        SystemLoopPolicyRepository::new(db.clone())
            .upsert(&policy)
            .unwrap();
        let project = projects.create("Demo", &project_root).unwrap();
        acknowledgements
            .acknowledge(&project.id, &policy.reference())
            .unwrap();
        let presentation = bundled_presentation("system.demand-discovery", "1.0.0", "zh-CN")
            .unwrap()
            .unwrap();
        SystemPolicyPresentationRepository::new(db.clone())
            .upsert(&presentation)
            .unwrap();
        PolicyPresentationAcknowledgementRepository::new(db.clone())
            .acknowledge(&project.id, &presentation.reference)
            .unwrap();
        let demand = demands
            .create(&project.id, "Demand", "Build a bounded task loop")
            .unwrap();
        let service = DiscoveryService::new(db.clone());
        let session = service
            .create_session(&project.id, &demand.id, &policy.reference())
            .unwrap();
        complete_discovery(&service, &session.id);

        Self {
            _temp: temp,
            db: db.clone(),
            project_id: project.id,
            project_root,
            database_path,
            demands,
            contracts: ContractService::new(db.clone()),
            contract_repository: LoopContractRepository::new(db.clone()),
            plans: DeliveryPlanRepository::new(db.clone()),
            session_id: session.id,
            coordinator: LoopCoordinator::new(db),
        }
    }

    fn confirmed_task(&self) -> TaskId {
        self.confirmed_task_at(0)
    }

    fn confirmed_task_with_commands(&self, commands: &[&str]) -> TaskId {
        let plan = self
            .plans
            .find_for_session(&self.session_id)
            .unwrap()
            .unwrap();
        let contract_id = plan.contract_ids[0].clone();
        self.contracts
            .set_verification_commands(
                &contract_id,
                commands
                    .iter()
                    .map(|command| (*command).to_string())
                    .collect(),
            )
            .unwrap();
        self.contracts.confirm(&contract_id).unwrap();
        self.contract_repository
            .find(&contract_id)
            .unwrap()
            .unwrap()
            .task_id
    }

    fn confirmed_task_at(&self, index: usize) -> TaskId {
        let plan = self
            .plans
            .find_for_session(&self.session_id)
            .unwrap()
            .unwrap();
        let contract_id = plan.contract_ids[index].clone();
        self.contracts.confirm(&contract_id).unwrap();
        self.contract_repository
            .find(&contract_id)
            .unwrap()
            .unwrap()
            .task_id
    }

    fn codex_adapter(&self) -> CodexCliAdapter {
        let executable = self._temp.path().join("fake-codex");
        std::fs::write(&executable, coordinator_codex_script()).unwrap();
        let mut permissions = std::fs::metadata(&executable).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&executable, permissions).unwrap();
        CodexCliAdapter::new(CodexCliConfig {
            executable,
            availability_timeout: Duration::from_secs(1),
            planning_timeout: Duration::from_secs(3),
            execution_timeout: Duration::from_secs(3),
            max_output_bytes: 64 * 1024,
        })
    }
}

fn coordinator_codex_script() -> &'static str {
    r#"#!/bin/sh
set -eu
if [ "${1:-}" = "--version" ]; then
  printf 'codex-cli 0.144.1\n'
  exit 0
fi
if [ "${1:-}" = "exec" ] && [ "${2:-}" = "--help" ]; then
  printf '%s\n' '--json --output-schema --ephemeral --sandbox read-only workspace-write'
  exit 0
fi

out=''
sandbox=''
previous=''
for arg in "$@"; do
  if [ "$previous" = '-o' ]; then out="$arg"; fi
  if [ "$previous" = '--sandbox' ]; then sandbox="$arg"; fi
  previous="$arg"
done
cat >/dev/null

if [ "$sandbox" = 'read-only' ]; then
  cat > "$out" <<'JSON'
{"goal":"Implement the bounded vertical slice","current_understanding":{"scope":"src/feature.rs only"},"planned_steps":["Create the confirmed file"],"expected_files":["src/feature.rs"],"requested_actions":[{"class":"modify_project_files","target":"src/feature.rs"}],"verification_intent":{"command":"cargo test"},"known_uncertainty":{},"contract_clauses":["Modify product and test files required by this task"],"material_decisions":[]}
JSON
  printf '%s\n' '{"type":"turn.started"}'
  printf '%s\n' '{"type":"turn.completed","usage":{"input_tokens":5,"output_tokens":7}}'
  exit 0
fi

mkdir -p src
printf 'codex fixture change\n' > src/feature.rs
cat > "$out" <<'JSON'
{"summary":"Implemented the bounded vertical slice","change_summary":"Created src/feature.rs within the authorized target","completion_recommended":true}
JSON
printf '%s\n' '{"type":"turn.started"}'
printf '%s\n' '{"type":"turn.completed","usage":{"input_tokens":8,"output_tokens":9}}'
printf 'execution fixture warning\n' >&2
"#
}

fn complete_discovery(service: &DiscoveryService, session_id: &DiscoverySessionId) {
    service
        .transition(session_id, DiscoverySessionStatus::Clarifying)
        .unwrap();
    service
        .transition(session_id, DiscoverySessionStatus::Drafting)
        .unwrap();
    for domain in REQUIRED_DISCOVERY_DOMAINS {
        service
            .resolve_domain(session_id, domain, DiscoveryDomainResolution::confirmed())
            .unwrap();
    }
    for gate in REQUIRED_READINESS_GATES {
        service
            .record_readiness_gate(session_id, gate, "validated by discovery")
            .unwrap();
    }
    service
        .transition(session_id, DiscoverySessionStatus::ReviewReady)
        .unwrap();
    for checkpoint in [
        DiscoveryCheckpoint::ScopeConfirmation,
        DiscoveryCheckpoint::DesignConfirmation,
    ] {
        let subject = service
            .confirmation_subject(session_id, checkpoint)
            .unwrap();
        service
            .record_user_confirmation(session_id, checkpoint, subject)
            .unwrap();
    }
    service
        .transition(
            session_id,
            DiscoverySessionStatus::AwaitingFreezeConfirmation,
        )
        .unwrap();
    let freeze_subject = service
        .confirmation_subject(
            session_id,
            DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
        )
        .unwrap();
    service
        .record_user_confirmation(
            session_id,
            DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
            freeze_subject,
        )
        .unwrap();
    service.freeze_source_of_truth(session_id).unwrap();
    service
        .transition(session_id, DiscoverySessionStatus::PlanningTasks)
        .unwrap();
    service
        .create_delivery_plan(
            session_id,
            NewDeliveryPlan::new(vec![NewDiscoveryStory::new(
                "First vertical slice",
                "Deliver one testable path",
                vec!["The task produces observable evidence"],
                vec![
                    NewDiscoveryTask::new(
                        "Implement vertical slice",
                        "Implement only the confirmed slice",
                        "Complete the first vertical slice",
                    ),
                    NewDiscoveryTask::new(
                        "Implement follow-up slice",
                        "Implement only the second confirmed slice",
                        "Complete the second bounded slice",
                    ),
                ],
            )]),
        )
        .unwrap();
    service
        .transition(session_id, DiscoverySessionStatus::AwaitingPlanConfirmation)
        .unwrap();
    let plan_subject = service
        .confirmation_subject(session_id, DiscoveryCheckpoint::DeliveryPlanConfirmation)
        .unwrap();
    service
        .record_user_confirmation(
            session_id,
            DiscoveryCheckpoint::DeliveryPlanConfirmation,
            plan_subject,
        )
        .unwrap();
    service.generate_task_contract_drafts(session_id).unwrap();
    service
        .record_discovery_evidence(
            session_id,
            "final_discovery_report",
            "All fixed outputs and bindings validated",
            json!({}),
        )
        .unwrap();
    service.complete_discovery(session_id).unwrap();
}
