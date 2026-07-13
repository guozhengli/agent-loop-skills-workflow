use serde_json::json;
use workbench_api::domain::acceptance::{
    AcceptanceDecision, AcceptanceRecord, AcceptanceWriteIntentStatus, ReviewerFinding,
    ReviewerFindingSeverity,
};
use workbench_api::domain::decision::DecisionStatus;
use workbench_api::domain::demand::DemandStatus;
use workbench_api::domain::evidence::EvidenceStatus;
use workbench_api::domain::ids::{
    AcceptanceId, AcceptanceWriteIntentId, DemandId, FeedbackId, KnowledgeCandidateId,
    LoopContractId, PolicyAcknowledgementId, ProjectId, RunId, SourceOfTruthSnapshotId, TaskId,
};
use workbench_api::domain::loop_contract::{
    ContractReadiness, DecisionBoundary, LoopContractStatus,
};
use workbench_api::domain::policy::PolicyReference;
use workbench_api::domain::run::RunStatus;
use workbench_api::domain::task::TaskStatus;
use workbench_api::orchestration::reviewer::{ReviewerResult, ReviewerStatus};

#[test]
fn ids_serialize_as_stable_strings() {
    let project_id = ProjectId::new("project_123");
    let demand_id = DemandId::new("demand_123");
    let acceptance_id = AcceptanceId::new("acceptance_123");
    let acceptance_write_intent_id = AcceptanceWriteIntentId::new("acceptance_write_intent_123");
    let feedback_id = FeedbackId::new("feedback_123");

    assert_eq!(
        serde_json::to_value(project_id).unwrap(),
        json!("project_123")
    );
    assert_eq!(
        serde_json::to_value(demand_id).unwrap(),
        json!("demand_123")
    );
    assert_eq!(
        serde_json::to_value(acceptance_id).unwrap(),
        json!("acceptance_123")
    );
    assert_eq!(
        serde_json::to_value(acceptance_write_intent_id).unwrap(),
        json!("acceptance_write_intent_123")
    );
    assert_eq!(
        serde_json::to_value(feedback_id).unwrap(),
        json!("feedback_123")
    );
}

#[test]
fn statuses_serialize_as_snake_case_contract_values() {
    assert_eq!(
        serde_json::to_value(DemandStatus::Draft).unwrap(),
        json!("draft")
    );
    assert_eq!(
        serde_json::to_value(LoopContractStatus::Confirmed).unwrap(),
        json!("confirmed")
    );
    assert_eq!(
        serde_json::to_value(TaskStatus::Blocked).unwrap(),
        json!("blocked")
    );
    assert_eq!(
        serde_json::to_value(TaskStatus::Verifying).unwrap(),
        json!("verifying")
    );
    assert_eq!(
        serde_json::to_value(TaskStatus::ChangeRequested).unwrap(),
        json!("change_requested")
    );
    assert_eq!(
        serde_json::to_value(RunStatus::Running).unwrap(),
        json!("running")
    );
    assert_eq!(
        serde_json::to_value(EvidenceStatus::Passed).unwrap(),
        json!("passed")
    );
    assert_eq!(
        serde_json::to_value(DecisionStatus::Open).unwrap(),
        json!("open")
    );
}

#[test]
fn acceptance_domain_types_round_trip_with_snake_case_contract_values() {
    let record = AcceptanceRecord {
        id: AcceptanceId::new("acceptance_123"),
        project_id: ProjectId::new("project_123"),
        demand_id: DemandId::new("demand_123"),
        task_id: TaskId::new("task_123"),
        run_id: RunId::new("run_123"),
        policy: PolicyReference {
            policy_id: "fixed_acceptance_loop".to_owned(),
            version: "1".to_owned(),
            content_hash: "policy_hash".to_owned(),
        },
        policy_acknowledgement_id: PolicyAcknowledgementId::new("policy_ack_123"),
        decision: AcceptanceDecision::ChangeRequested,
        reason: Some("verification evidence is incomplete".to_owned()),
        source_snapshot_id: SourceOfTruthSnapshotId::new("sot_123"),
        source_snapshot_hash: "source_hash".to_owned(),
        task_context_hash: "context_hash".to_owned(),
        loop_contract_id: LoopContractId::new("contract_123"),
        loop_contract_hash: "contract_hash".to_owned(),
        evidence_manifest_hash: "evidence_hash".to_owned(),
        change_summary_hash: "change_hash".to_owned(),
        reviewer_result_hash: "reviewer_hash".to_owned(),
        knowledge_candidate_id: Some(KnowledgeCandidateId::new("knowledge_123")),
        record_path: "acceptance/acceptance_123.json".to_owned(),
        record_hash: "record_hash".to_owned(),
        created_at: "2026-07-13T12:00:00Z".to_owned(),
    };

    let value = serde_json::to_value(&record).unwrap();

    assert_eq!(value["decision"], json!("change_requested"));
    assert_eq!(
        serde_json::to_value(AcceptanceDecision::Accepted).unwrap(),
        json!("accepted")
    );
    assert_eq!(
        serde_json::to_value(AcceptanceWriteIntentStatus::Prepared).unwrap(),
        json!("prepared")
    );
    assert_eq!(
        serde_json::to_value(AcceptanceWriteIntentStatus::Failed).unwrap(),
        json!("failed")
    );
    assert_eq!(
        serde_json::from_value::<AcceptanceRecord>(value).unwrap(),
        record
    );
}

#[test]
fn reviewer_findings_round_trip_without_breaking_legacy_results() {
    let finding = ReviewerFinding {
        severity: ReviewerFindingSeverity::Blocking,
        criterion: "all acceptance checks pass".to_owned(),
        message: "the integration test failed".to_owned(),
        evidence_refs: vec!["evidence:test-output".to_owned()],
    };
    let finding_value = serde_json::to_value(&finding).unwrap();

    assert_eq!(finding_value["severity"], json!("blocking"));
    assert_eq!(
        serde_json::to_value(ReviewerFindingSeverity::Warning).unwrap(),
        json!("warning")
    );
    assert_eq!(
        serde_json::from_value::<ReviewerFinding>(finding_value).unwrap(),
        finding
    );

    let legacy = json!({
        "status": "changes_requested",
        "findings": ["repair the failing acceptance check"],
        "summary": "repair the failing acceptance check",
        "criterion_results": {},
        "evidence_results": {}
    });
    let result: ReviewerResult = serde_json::from_value(legacy).unwrap();

    assert_eq!(result.status, ReviewerStatus::ChangesRequested);
    assert_eq!(
        result.findings,
        vec!["repair the failing acceptance check".to_owned()]
    );
    assert!(result.finding_details.is_empty());
    assert!(ReviewerResult::approved("approved")
        .finding_details
        .is_empty());
    assert!(ReviewerResult::changes_requested(vec!["repair"])
        .finding_details
        .is_empty());
    assert!(ReviewerResult::blocked("blocked")
        .finding_details
        .is_empty());
}

#[test]
fn reviewer_result_serializes_non_empty_structured_findings() {
    let finding = ReviewerFinding {
        severity: ReviewerFindingSeverity::Blocking,
        criterion: "all acceptance checks pass".to_owned(),
        message: "the integration test failed".to_owned(),
        evidence_refs: vec!["evidence:test-output".to_owned()],
    };
    let mut result = ReviewerResult::changes_requested(vec!["repair the integration test"]);
    result.finding_details = vec![finding.clone()];

    let value = serde_json::to_value(&result).unwrap();

    assert_eq!(
        value["finding_details"],
        json!([{
            "severity": "blocking",
            "criterion": "all acceptance checks pass",
            "message": "the integration test failed",
            "evidence_refs": ["evidence:test-output"]
        }])
    );
    assert_eq!(
        serde_json::from_value::<ReviewerResult>(value)
            .unwrap()
            .finding_details,
        vec![finding]
    );
}

#[test]
fn contract_readiness_defaults_to_no_execution_authority() {
    let readiness = ContractReadiness::default();
    let boundary = DecisionBoundary::default();

    assert!(!readiness.ready_for_confirmation());
    assert!(!boundary.allows_execution);
}
