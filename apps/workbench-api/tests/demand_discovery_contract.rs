use std::fs;

use serde_json::json;
use tempfile::TempDir;
use workbench_api::db::repositories::{
    DemandRepository, InternalTaskRepository, LoopContractRepository,
    PolicyAcknowledgementRepository, PolicyPresentationAcknowledgementRepository,
    ProjectRepository, SystemLoopPolicyRepository, SystemPolicyPresentationRepository,
};
use workbench_api::db::Database;
use workbench_api::domain::discovery::{
    ConfirmationSubject, DiscoveryCheckpoint, DiscoveryDomain, DiscoveryDomainResolution,
    DiscoveryDomainStatus, DiscoveryInteractionInput, DiscoveryReadinessGate,
    DiscoverySessionStatus, NewDeliveryPlan, NewDiscoveryStory, NewDiscoveryTask,
    REQUIRED_DISCOVERY_DOMAINS, REQUIRED_READINESS_GATES,
};
use workbench_api::policies::demand_discovery::{bundled_policy, bundled_rules};
use workbench_api::policies::presentation::bundled_presentation;
use workbench_api::services::discovery_service::{DiscoveryService, DiscoveryServiceError};

#[test]
fn session_creation_seeds_fixed_domains_and_policy_confirmation() {
    let fixture = Fixture::new();
    let session = fixture.create_session();

    let domains = fixture.service.domain_states(&session.id).unwrap();

    assert_eq!(domains.len(), REQUIRED_DISCOVERY_DOMAINS.len());
    assert!(domains
        .iter()
        .all(|domain| domain.status == DiscoveryDomainStatus::Unresolved));
    let gates = fixture.service.readiness_gates(&session.id).unwrap();
    assert_eq!(gates.len(), REQUIRED_READINESS_GATES.len());
    assert!(gates.iter().all(|gate| !gate.passed));
    assert!(fixture
        .service
        .has_confirmation(&session.id, DiscoveryCheckpoint::PolicyAcknowledgement)
        .unwrap());
}

#[test]
fn bundled_policy_rules_match_the_fixed_runtime_contract() {
    let rules = bundled_rules().unwrap();

    assert_eq!(rules.authority, ["planning_read", "planning_write"]);
    assert!(!rules.allow_project_execution);
    assert_eq!(
        rules.allowed_domain_statuses,
        [
            "confirmed",
            "not_applicable_with_reason",
            "blocked_for_user_decision",
        ]
    );
    assert!(rules.readiness.all_required());
}

#[test]
fn session_creation_file_failure_rolls_back_database_state_for_retry() {
    let db = Database::open_in_memory().unwrap();
    let projects = ProjectRepository::new(db.clone());
    let demands = DemandRepository::new(db.clone());
    let policies = SystemLoopPolicyRepository::new(db.clone());
    let acknowledgements = PolicyAcknowledgementRepository::new(db.clone());
    let root = tempfile::tempdir().unwrap();
    let project_root = root.path().join("project-root");
    fs::write(&project_root, "temporarily not a directory").unwrap();
    let project = projects.create("Demo", &project_root).unwrap();
    let demand = demands
        .create(&project.id, "Demand", "Build a local workbench")
        .unwrap();
    let policy = bundled_policy().unwrap();
    policies.upsert(&policy).unwrap();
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
    let service = DiscoveryService::new(db);

    let error = service
        .create_session(&project.id, &demand.id, &policy.reference())
        .unwrap_err();

    assert!(matches!(error, DiscoveryServiceError::FileSystem(_)));
    assert_eq!(
        service.find_demand(&demand.id).unwrap().status,
        workbench_api::domain::demand::DemandStatus::Draft
    );

    fs::remove_file(&project_root).unwrap();
    fs::create_dir(&project_root).unwrap();
    let retried = service
        .create_session(&project.id, &demand.id, &policy.reference())
        .unwrap();
    assert_eq!(retried.status, DiscoverySessionStatus::Created);
}

#[test]
fn session_creation_writes_the_fixed_discovery_artifact_set() {
    let fixture = Fixture::new();
    let session = fixture.create_session();

    let validation = fixture.service.validate_artifacts(&session.id).unwrap();

    assert!(validation.valid, "{:?}", validation.issues);
    assert_eq!(validation.checked_files, 13);
}

#[test]
fn discovery_state_machine_rejects_skipped_states() {
    let fixture = Fixture::new();
    let session = fixture.create_session();

    let error = fixture
        .service
        .transition(&session.id, DiscoverySessionStatus::Drafting)
        .unwrap_err();
    assert!(error.is_invalid_discovery_transition());

    fixture
        .service
        .transition(&session.id, DiscoverySessionStatus::Clarifying)
        .unwrap();
    fixture
        .service
        .transition(&session.id, DiscoverySessionStatus::Drafting)
        .unwrap();

    assert_eq!(
        fixture.service.find_session(&session.id).unwrap().status,
        DiscoverySessionStatus::Drafting
    );
}

#[test]
fn review_ready_requires_every_fixed_domain_to_be_resolved() {
    let fixture = Fixture::new();
    let session = fixture.create_session();
    fixture.advance_to_drafting(&session.id);

    for domain in REQUIRED_DISCOVERY_DOMAINS
        .iter()
        .copied()
        .filter(|domain| *domain != DiscoveryDomain::RisksAssumptions)
    {
        fixture
            .service
            .resolve_domain(&session.id, domain, DiscoveryDomainResolution::confirmed())
            .unwrap();
    }

    fixture.pass_all_readiness_gates(&session.id);
    let error = fixture
        .service
        .transition(&session.id, DiscoverySessionStatus::ReviewReady)
        .unwrap_err();
    assert!(error.is_discovery_gate_not_satisfied());

    fixture
        .service
        .resolve_domain(
            &session.id,
            DiscoveryDomain::RisksAssumptions,
            DiscoveryDomainResolution::not_applicable("No migration or compatibility risk"),
        )
        .unwrap();
    fixture
        .service
        .transition(&session.id, DiscoverySessionStatus::ReviewReady)
        .unwrap();
}

#[test]
fn review_ready_requires_all_fixed_readiness_gates() {
    let fixture = Fixture::new();
    let session = fixture.create_session();
    fixture.advance_to_drafting(&session.id);
    for domain in REQUIRED_DISCOVERY_DOMAINS {
        fixture
            .service
            .resolve_domain(&session.id, domain, DiscoveryDomainResolution::confirmed())
            .unwrap();
    }
    for gate in REQUIRED_READINESS_GATES
        .iter()
        .copied()
        .filter(|gate| *gate != DiscoveryReadinessGate::CrossFileConsistency)
    {
        fixture
            .service
            .record_readiness_gate(&session.id, gate, "validated")
            .unwrap();
    }

    let error = fixture
        .service
        .transition(&session.id, DiscoverySessionStatus::ReviewReady)
        .unwrap_err();
    assert!(error.is_discovery_gate_not_satisfied());

    fixture
        .service
        .record_readiness_gate(
            &session.id,
            DiscoveryReadinessGate::CrossFileConsistency,
            "scope and terminology are consistent",
        )
        .unwrap();
    fixture
        .service
        .transition(&session.id, DiscoverySessionStatus::ReviewReady)
        .unwrap();
}

#[test]
fn review_ready_rejects_missing_or_structurally_invalid_artifacts() {
    let fixture = Fixture::new();
    let session = fixture.create_session();
    fixture.advance_to_drafting(&session.id);
    for domain in REQUIRED_DISCOVERY_DOMAINS {
        fixture
            .service
            .resolve_domain(&session.id, domain, DiscoveryDomainResolution::confirmed())
            .unwrap();
    }
    fixture.pass_all_readiness_gates(&session.id);

    let prd_path = fixture
        .project
        .root_path
        .join(".ai-dev")
        .join("demands")
        .join(session.demand_id.as_str())
        .join("source-of-truth-draft")
        .join("PRD.md");
    fs::write(&prd_path, "# PRD\n\nIncomplete\n").unwrap();

    let error = fixture
        .service
        .transition(&session.id, DiscoverySessionStatus::ReviewReady)
        .unwrap_err();

    assert!(error.is_discovery_gate_not_satisfied());
    let validation = fixture.service.validate_artifacts(&session.id).unwrap();
    assert!(!validation.valid);
    assert!(validation
        .issues
        .iter()
        .any(|issue| issue.path.ends_with("PRD.md")));
}

#[test]
fn not_applicable_and_blocked_domains_require_a_reason() {
    let fixture = Fixture::new();
    let session = fixture.create_session();
    fixture
        .service
        .transition(&session.id, DiscoverySessionStatus::Clarifying)
        .unwrap();

    let missing_reason = fixture
        .service
        .resolve_domain(
            &session.id,
            DiscoveryDomain::UiUx,
            DiscoveryDomainResolution::not_applicable(""),
        )
        .unwrap_err();
    assert!(missing_reason.is_invalid_domain_resolution());

    let missing_blocker = fixture
        .service
        .resolve_domain(
            &session.id,
            DiscoveryDomain::SecurityPermissions,
            DiscoveryDomainResolution::blocked("   "),
        )
        .unwrap_err();
    assert!(missing_blocker.is_invalid_domain_resolution());
}

#[test]
fn domain_and_readiness_updates_require_an_active_discovery_stage() {
    let fixture = Fixture::new();
    let session = fixture.create_session();

    let domain_error = fixture
        .service
        .resolve_domain(
            &session.id,
            DiscoveryDomain::ProductIntent,
            DiscoveryDomainResolution::confirmed(),
        )
        .unwrap_err();
    assert!(domain_error.is_invalid_discovery_transition());

    let gate_error = fixture
        .service
        .record_readiness_gate(
            &session.id,
            DiscoveryReadinessGate::StructuralValidation,
            "Too early",
        )
        .unwrap_err();
    assert!(gate_error.is_invalid_discovery_transition());
}

#[test]
fn freeze_path_requires_scope_design_and_freeze_confirmations() {
    let fixture = Fixture::new();
    let session = fixture.ready_for_review();

    let missing_scope = fixture
        .service
        .transition(
            &session.id,
            DiscoverySessionStatus::AwaitingFreezeConfirmation,
        )
        .unwrap_err();
    assert!(missing_scope.is_discovery_gate_not_satisfied());

    let scope_subject = fixture
        .service
        .confirmation_subject(&session.id, DiscoveryCheckpoint::ScopeConfirmation)
        .unwrap();
    fixture
        .service
        .record_user_confirmation(
            &session.id,
            DiscoveryCheckpoint::ScopeConfirmation,
            scope_subject,
        )
        .unwrap();
    let missing_design = fixture
        .service
        .transition(
            &session.id,
            DiscoverySessionStatus::AwaitingFreezeConfirmation,
        )
        .unwrap_err();
    assert!(missing_design.is_discovery_gate_not_satisfied());

    let design_subject = fixture
        .service
        .confirmation_subject(&session.id, DiscoveryCheckpoint::DesignConfirmation)
        .unwrap();
    fixture
        .service
        .record_user_confirmation(
            &session.id,
            DiscoveryCheckpoint::DesignConfirmation,
            design_subject,
        )
        .unwrap();
    fixture
        .service
        .transition(
            &session.id,
            DiscoverySessionStatus::AwaitingFreezeConfirmation,
        )
        .unwrap();

    let missing_freeze = fixture
        .service
        .freeze_source_of_truth(&session.id)
        .unwrap_err();
    assert!(missing_freeze.is_discovery_gate_not_satisfied());

    let draft_hash = fixture.service.draft_content_hash(&session.id).unwrap();
    fixture
        .service
        .record_user_confirmation(
            &session.id,
            DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
            ConfirmationSubject::new(
                "source_of_truth_draft",
                session.demand_id.as_str(),
                draft_hash,
            ),
        )
        .unwrap();
    let snapshot = fixture.service.freeze_source_of_truth(&session.id).unwrap();

    assert_eq!(snapshot.discovery_session_id.as_ref(), Some(&session.id));
    assert_eq!(snapshot.policy.as_ref(), Some(&fixture.policy.reference()));
    assert!(fixture
        .service
        .current_projection_matches(&fixture.demand.id)
        .unwrap());
    assert_eq!(
        fixture.service.find_session(&session.id).unwrap().status,
        DiscoverySessionStatus::Frozen
    );
}

#[test]
fn draft_change_after_freeze_confirmation_invalidates_confirmation() {
    let fixture = Fixture::new();
    let session = fixture.awaiting_freeze_confirmation();
    let draft_hash = fixture.service.draft_content_hash(&session.id).unwrap();
    fixture
        .service
        .record_user_confirmation(
            &session.id,
            DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
            ConfirmationSubject::new(
                "source_of_truth_draft",
                session.demand_id.as_str(),
                draft_hash,
            ),
        )
        .unwrap();
    assert!(fixture
        .service
        .has_current_confirmation(
            &session.id,
            DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
        )
        .unwrap());

    let prd_path = fixture
        .project
        .root_path
        .join(".ai-dev")
        .join("demands")
        .join(session.demand_id.as_str())
        .join("source-of-truth-draft")
        .join("PRD.md");
    fs::write(&prd_path, "# PRD\n\nChanged after confirmation\n").unwrap();

    assert!(!fixture
        .service
        .has_current_confirmation(
            &session.id,
            DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
        )
        .unwrap());

    let error = fixture
        .service
        .freeze_source_of_truth(&session.id)
        .unwrap_err();

    assert!(error.is_discovery_gate_not_satisfied());
    assert_eq!(
        fixture.service.find_session(&session.id).unwrap().status,
        DiscoverySessionStatus::AwaitingFreezeConfirmation
    );
    assert!(fixture
        .service
        .current_snapshot(&fixture.demand.id)
        .unwrap()
        .is_none());

    let replacement_hash = fixture.service.draft_content_hash(&session.id).unwrap();
    fixture
        .service
        .record_user_confirmation(
            &session.id,
            DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
            ConfirmationSubject::new(
                "source_of_truth_draft",
                session.demand_id.as_str(),
                replacement_hash,
            ),
        )
        .unwrap();
    assert!(fixture
        .service
        .has_current_confirmation(
            &session.id,
            DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
        )
        .unwrap());

    let snapshot = fixture.service.freeze_source_of_truth(&session.id).unwrap();
    assert_eq!(
        fixture
            .service
            .confirmation_count(
                &session.id,
                DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
            )
            .unwrap(),
        2
    );
    assert_eq!(
        fixture
            .service
            .current_snapshot(&fixture.demand.id)
            .unwrap()
            .unwrap()
            .id,
        snapshot.id
    );
}

#[test]
fn frozen_checkpoint_remains_confirmed_after_the_draft_becomes_historical() {
    let fixture = Fixture::new();
    let session = fixture.frozen_session();
    let prd_path = fixture
        .project
        .root_path
        .join(".ai-dev")
        .join("demands")
        .join(session.demand_id.as_str())
        .join("source-of-truth-draft")
        .join("PRD.md");
    fs::write(&prd_path, "# Historical draft\n\nChanged after freeze\n").unwrap();

    assert!(fixture
        .service
        .has_current_confirmation(
            &session.id,
            DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
        )
        .unwrap());
}

#[test]
fn three_consecutive_no_progress_interactions_block_the_session() {
    let fixture = Fixture::new();
    let session = fixture.create_session();
    fixture
        .service
        .transition(&session.id, DiscoverySessionStatus::Clarifying)
        .unwrap();

    for sequence in 1..=3 {
        fixture
            .service
            .record_interaction(
                &session.id,
                DiscoveryInteractionInput::new(
                    "question_answer",
                    json!({"sequence": sequence}),
                    Some(DiscoveryDomain::Architecture),
                    false,
                ),
            )
            .unwrap();
    }

    let blocked = fixture.service.find_session(&session.id).unwrap();
    assert_eq!(blocked.status, DiscoverySessionStatus::Blocked);
    assert_eq!(blocked.no_progress_count, 3);
    assert_eq!(fixture.service.open_decision_count(&session.id).unwrap(), 1);

    let discovery_log = fs::read_to_string(fixture.demand_file(&session, "discovery.md")).unwrap();
    assert!(discovery_log.contains("question_answer"));
    assert!(discovery_log.contains("Architecture"));
    let decisions_log = fs::read_to_string(fixture.demand_file(&session, "decisions.md")).unwrap();
    assert!(decisions_log.contains("How should discovery proceed?"));
}

#[test]
fn user_resolution_resumes_a_blocked_session_without_erasing_history() {
    let fixture = Fixture::new();
    let session = fixture.create_session();
    fixture
        .service
        .transition(&session.id, DiscoverySessionStatus::Clarifying)
        .unwrap();
    fixture
        .service
        .resolve_domain(
            &session.id,
            DiscoveryDomain::Architecture,
            DiscoveryDomainResolution::blocked("Persistence ownership needs a user decision"),
        )
        .unwrap();

    fixture
        .service
        .resolve_blocker(
            &session.id,
            Some((
                DiscoveryDomain::Architecture,
                DiscoveryDomainResolution::confirmed(),
            )),
            "User confirmed SQLite ownership in the local backend",
        )
        .unwrap();

    let resumed = fixture.service.find_session(&session.id).unwrap();
    assert_eq!(resumed.status, DiscoverySessionStatus::Clarifying);
    assert_eq!(resumed.no_progress_count, 0);
    assert_eq!(fixture.service.open_decision_count(&session.id).unwrap(), 0);
    assert_eq!(
        fixture
            .service
            .resolved_decision_count(&session.id)
            .unwrap(),
        1
    );
    assert_eq!(
        fixture
            .service
            .domain_states(&session.id)
            .unwrap()
            .into_iter()
            .find(|state| state.domain == DiscoveryDomain::Architecture)
            .unwrap()
            .status,
        DiscoveryDomainStatus::Confirmed
    );
    let readiness = fs::read_to_string(fixture.demand_file(&session, "readiness.md")).unwrap();
    assert!(readiness.contains("`architecture`: confirmed"));
    let decisions = fs::read_to_string(fixture.demand_file(&session, "decisions.md")).unwrap();
    assert!(decisions.contains("resolved"));
    assert!(decisions.contains("SQLite ownership"));
}

#[test]
fn forbidden_operation_records_policy_violation() {
    let fixture = Fixture::new();
    let session = fixture.create_session();

    fixture
        .service
        .authorize_operation(&session.id, "write_demand_draft")
        .unwrap();

    let error = fixture
        .service
        .authorize_operation(&session.id, "execute_arbitrary_command")
        .unwrap_err();

    assert!(error.is_discovery_policy_violation());
    assert_eq!(
        fixture.service.find_session(&session.id).unwrap().status,
        DiscoverySessionStatus::PolicyViolation
    );
}

#[test]
fn stale_or_unbundled_policy_reference_cannot_start_discovery() {
    let fixture = Fixture::new();
    let mut stale_policy = fixture.policy.reference();
    stale_policy.content_hash = "stale_hash".to_string();

    let error = fixture
        .service
        .create_session(&fixture.project.id, &fixture.demand.id, &stale_policy)
        .unwrap_err();

    assert!(error.is_stale_discovery_policy());
}

#[test]
fn one_demand_cannot_have_two_active_discovery_sessions() {
    let fixture = Fixture::new();
    fixture.create_session();

    let error = fixture
        .service
        .create_session(
            &fixture.project.id,
            &fixture.demand.id,
            &fixture.policy.reference(),
        )
        .unwrap_err();

    assert!(error.is_active_discovery_exists());
}

#[test]
fn checkpoints_can_only_be_confirmed_in_their_fixed_stage() {
    let fixture = Fixture::new();
    let session = fixture.create_session();

    let too_early = fixture
        .service
        .record_user_confirmation(
            &session.id,
            DiscoveryCheckpoint::ScopeConfirmation,
            ConfirmationSubject::new("demand_scope", fixture.demand.id.as_str(), "scope_hash"),
        )
        .unwrap_err();
    assert!(too_early.is_discovery_gate_not_satisfied());

    let review_ready = fixture.ready_for_review_from(session);
    let scope_subject = fixture
        .service
        .confirmation_subject(&review_ready.id, DiscoveryCheckpoint::ScopeConfirmation)
        .unwrap();
    fixture
        .service
        .record_user_confirmation(
            &review_ready.id,
            DiscoveryCheckpoint::ScopeConfirmation,
            scope_subject,
        )
        .unwrap();
    let design_subject = fixture
        .service
        .confirmation_subject(&review_ready.id, DiscoveryCheckpoint::DesignConfirmation)
        .unwrap();
    fixture
        .service
        .record_user_confirmation(
            &review_ready.id,
            DiscoveryCheckpoint::DesignConfirmation,
            design_subject,
        )
        .unwrap();

    let freeze_too_early = fixture
        .service
        .record_user_confirmation(
            &review_ready.id,
            DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
            ConfirmationSubject::new("source_of_truth_draft", "draft_001", "draft_hash"),
        )
        .unwrap_err();
    assert!(freeze_too_early.is_discovery_gate_not_satisfied());
}

#[test]
fn scope_and_design_confirmations_reject_unrelated_hashes() {
    let fixture = Fixture::new();
    let session = fixture.ready_for_review();

    let error = fixture
        .service
        .record_user_confirmation(
            &session.id,
            DiscoveryCheckpoint::ScopeConfirmation,
            ConfirmationSubject::new("scope_review", session.demand_id.as_str(), "wrong_hash"),
        )
        .unwrap_err();

    assert!(error.is_discovery_gate_not_satisfied());
}

#[test]
fn changing_design_files_after_confirmation_requires_reconfirmation() {
    let fixture = Fixture::new();
    let session = fixture.ready_for_review();
    let scope_subject = fixture
        .service
        .confirmation_subject(&session.id, DiscoveryCheckpoint::ScopeConfirmation)
        .unwrap();
    let design_subject = fixture
        .service
        .confirmation_subject(&session.id, DiscoveryCheckpoint::DesignConfirmation)
        .unwrap();
    fixture
        .service
        .record_user_confirmation(
            &session.id,
            DiscoveryCheckpoint::ScopeConfirmation,
            scope_subject,
        )
        .unwrap();
    fixture
        .service
        .record_user_confirmation(
            &session.id,
            DiscoveryCheckpoint::DesignConfirmation,
            design_subject,
        )
        .unwrap();

    let architecture_path = fixture
        .project
        .root_path
        .join(".ai-dev")
        .join("demands")
        .join(session.demand_id.as_str())
        .join("source-of-truth-draft")
        .join("ARCHITECTURE.md");
    let mut architecture = fs::read_to_string(&architecture_path).unwrap();
    architecture.push_str("\nChanged after design confirmation.\n");
    fs::write(&architecture_path, architecture).unwrap();

    let error = fixture
        .service
        .transition(
            &session.id,
            DiscoverySessionStatus::AwaitingFreezeConfirmation,
        )
        .unwrap_err();

    assert!(error.is_discovery_gate_not_satisfied());
}

#[test]
fn blocking_a_required_domain_blocks_session_and_creates_decision() {
    let fixture = Fixture::new();
    let session = fixture.create_session();
    fixture
        .service
        .transition(&session.id, DiscoverySessionStatus::Clarifying)
        .unwrap();

    fixture
        .service
        .resolve_domain(
            &session.id,
            DiscoveryDomain::SecurityPermissions,
            DiscoveryDomainResolution::blocked("Filesystem authority needs a user decision"),
        )
        .unwrap();

    assert_eq!(
        fixture.service.find_session(&session.id).unwrap().status,
        DiscoverySessionStatus::Blocked
    );
    assert_eq!(fixture.service.open_decision_count(&session.id).unwrap(), 1);
}

#[test]
fn session_milestones_update_the_demand_state() {
    let fixture = Fixture::new();
    let session = fixture.ready_for_review();

    assert_eq!(
        fixture
            .service
            .find_demand(&fixture.demand.id)
            .unwrap()
            .status,
        workbench_api::domain::demand::DemandStatus::ReviewReady
    );

    let session = fixture.awaiting_freeze_confirmation_from(session);
    let draft_hash = fixture.service.draft_content_hash(&session.id).unwrap();
    fixture
        .service
        .record_user_confirmation(
            &session.id,
            DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
            ConfirmationSubject::new(
                "source_of_truth_draft",
                session.demand_id.as_str(),
                draft_hash,
            ),
        )
        .unwrap();
    fixture.service.freeze_source_of_truth(&session.id).unwrap();

    assert_eq!(
        fixture
            .service
            .find_demand(&fixture.demand.id)
            .unwrap()
            .status,
        workbench_api::domain::demand::DemandStatus::Frozen
    );
}

#[test]
fn delivery_plan_requires_testable_acceptance_criteria() {
    let fixture = Fixture::new();
    let session = fixture.frozen_session();
    fixture
        .service
        .transition(&session.id, DiscoverySessionStatus::PlanningTasks)
        .unwrap();

    let error = fixture
        .service
        .create_delivery_plan(
            &session.id,
            NewDeliveryPlan::new(vec![NewDiscoveryStory::new(
                "Story",
                "Body",
                Vec::<String>::new(),
                vec![NewDiscoveryTask::new("Task", "Body", "Implement task")],
            )]),
        )
        .unwrap_err();

    assert!(error.is_discovery_gate_not_satisfied());
}

#[test]
fn discovery_completion_requires_bound_plan_confirmation_and_evidence() {
    let fixture = Fixture::new();
    let session = fixture.frozen_session();
    fixture
        .service
        .transition(&session.id, DiscoverySessionStatus::PlanningTasks)
        .unwrap();
    let plan = fixture
        .service
        .create_delivery_plan(&session.id, Fixture::minimal_plan())
        .unwrap();
    assert!(plan.contract_ids.is_empty());
    assert_eq!(
        fixture
            .service
            .plan_draft_contract_count(&session.id)
            .unwrap(),
        0
    );
    fixture
        .service
        .transition(
            &session.id,
            DiscoverySessionStatus::AwaitingPlanConfirmation,
        )
        .unwrap();

    let missing_confirmation = fixture.service.complete_discovery(&session.id).unwrap_err();
    assert!(missing_confirmation.is_discovery_gate_not_satisfied());

    fixture
        .service
        .record_user_confirmation(
            &session.id,
            DiscoveryCheckpoint::DeliveryPlanConfirmation,
            ConfirmationSubject::new("delivery_plan", plan.id.as_str(), &plan.content_hash),
        )
        .unwrap();
    let plan = fixture
        .service
        .generate_task_contract_drafts(&session.id)
        .unwrap();
    assert!(fixture
        .service
        .execution_artifacts_match(&session.id)
        .unwrap());
    let task_dir = fixture
        .project
        .root_path
        .join(".ai-dev/tasks")
        .join(plan.task_ids[0].as_str());
    for file_name in [
        "task.md",
        "task-context.md",
        "progress.md",
        "findings.md",
        "decisions.md",
    ] {
        assert!(task_dir.join(file_name).is_file());
    }
    let contract_path = fixture
        .project
        .root_path
        .join(".ai-dev/loop-contracts")
        .join(format!("{}.md", plan.contract_ids[0].as_str()));
    let contract_markdown = fs::read_to_string(contract_path).unwrap();
    assert!(contract_markdown.contains("## Allowed Actions"));
    assert!(contract_markdown.contains("## Decision Boundary"));
    assert!(contract_markdown.contains("## Execution Budgets"));
    let missing_evidence = fixture.service.complete_discovery(&session.id).unwrap_err();
    assert!(missing_evidence.is_discovery_gate_not_satisfied());

    fixture
        .service
        .record_discovery_evidence(
            &session.id,
            "question_answer_log",
            "An early audit record exists",
            json!({}),
        )
        .unwrap();
    let wrong_evidence = fixture.service.complete_discovery(&session.id).unwrap_err();
    assert!(wrong_evidence.is_discovery_gate_not_satisfied());

    fixture
        .service
        .record_discovery_evidence(
            &session.id,
            "final_discovery_report",
            "All fixed outputs, confirmations, and bindings validated",
            json!({"snapshot_id": plan.source_snapshot_id.as_str()}),
        )
        .unwrap();
    fixture.service.complete_discovery(&session.id).unwrap();

    assert_eq!(
        fixture.service.find_session(&session.id).unwrap().status,
        DiscoverySessionStatus::Completed
    );
    assert_eq!(
        fixture
            .service
            .find_demand(&fixture.demand.id)
            .unwrap()
            .status,
        workbench_api::domain::demand::DemandStatus::Planned
    );
    assert_eq!(fixture.service.plan_task_count(&session.id).unwrap(), 1);
    assert_eq!(
        fixture
            .service
            .plan_draft_contract_count(&session.id)
            .unwrap(),
        1
    );
    fixture.contracts.confirm(&plan.contract_ids[0]).unwrap();
}

#[test]
fn changed_task_binding_invalidates_delivery_plan_confirmation() {
    let fixture = Fixture::new();
    let session = fixture.frozen_session();
    fixture
        .service
        .transition(&session.id, DiscoverySessionStatus::PlanningTasks)
        .unwrap();
    let plan = fixture
        .service
        .create_delivery_plan(&session.id, Fixture::minimal_plan())
        .unwrap();
    fixture
        .service
        .transition(
            &session.id,
            DiscoverySessionStatus::AwaitingPlanConfirmation,
        )
        .unwrap();
    fixture
        .service
        .record_user_confirmation(
            &session.id,
            DiscoveryCheckpoint::DeliveryPlanConfirmation,
            ConfirmationSubject::new("delivery_plan", plan.id.as_str(), &plan.content_hash),
        )
        .unwrap();
    let plan = fixture
        .service
        .generate_task_contract_drafts(&session.id)
        .unwrap();
    fixture
        .service
        .record_discovery_evidence(
            &session.id,
            "final_discovery_report",
            "Validated before task changed",
            json!({}),
        )
        .unwrap();
    fixture
        .tasks
        .update_context_hash(&plan.task_ids[0], "changed_context_hash")
        .unwrap();

    let error = fixture.service.complete_discovery(&session.id).unwrap_err();

    assert!(error.is_discovery_gate_not_satisfied());
}

#[test]
fn tampered_frozen_snapshot_prevents_discovery_completion() {
    let fixture = Fixture::new();
    let session = fixture.frozen_session();
    let snapshot = fixture
        .service
        .current_snapshot(&fixture.demand.id)
        .unwrap()
        .unwrap();
    fixture
        .service
        .transition(&session.id, DiscoverySessionStatus::PlanningTasks)
        .unwrap();
    fixture
        .service
        .create_delivery_plan(&session.id, Fixture::minimal_plan())
        .unwrap();
    fixture
        .service
        .transition(
            &session.id,
            DiscoverySessionStatus::AwaitingPlanConfirmation,
        )
        .unwrap();
    let plan_subject = fixture
        .service
        .confirmation_subject(&session.id, DiscoveryCheckpoint::DeliveryPlanConfirmation)
        .unwrap();
    fixture
        .service
        .record_user_confirmation(
            &session.id,
            DiscoveryCheckpoint::DeliveryPlanConfirmation,
            plan_subject,
        )
        .unwrap();
    let plan = fixture
        .service
        .generate_task_contract_drafts(&session.id)
        .unwrap();
    fixture
        .service
        .record_discovery_evidence(
            &session.id,
            "final_discovery_report",
            "Validated before snapshot tampering",
            json!({"plan_id": plan.id.as_str()}),
        )
        .unwrap();
    fs::write(&snapshot.prd_path, "# PRD\n\nTampered frozen content\n").unwrap();

    let error = fixture.service.complete_discovery(&session.id).unwrap_err();

    assert!(error.is_discovery_gate_not_satisfied());
}

#[test]
fn tampered_current_projection_prevents_discovery_completion() {
    let fixture = Fixture::new();
    let session = fixture.frozen_session();
    fixture
        .service
        .transition(&session.id, DiscoverySessionStatus::PlanningTasks)
        .unwrap();
    fixture
        .service
        .create_delivery_plan(&session.id, Fixture::minimal_plan())
        .unwrap();
    fixture
        .service
        .transition(
            &session.id,
            DiscoverySessionStatus::AwaitingPlanConfirmation,
        )
        .unwrap();
    let plan_subject = fixture
        .service
        .confirmation_subject(&session.id, DiscoveryCheckpoint::DeliveryPlanConfirmation)
        .unwrap();
    fixture
        .service
        .record_user_confirmation(
            &session.id,
            DiscoveryCheckpoint::DeliveryPlanConfirmation,
            plan_subject,
        )
        .unwrap();
    let plan = fixture
        .service
        .generate_task_contract_drafts(&session.id)
        .unwrap();
    fixture
        .service
        .record_discovery_evidence(
            &session.id,
            "final_discovery_report",
            "Validated before current projection tampering",
            json!({"plan_id": plan.id.as_str()}),
        )
        .unwrap();
    fs::write(
        fixture
            .project
            .root_path
            .join(".ai-dev/source-of-truth/PRD.md"),
        "# PRD\n\nProjection changed\n",
    )
    .unwrap();

    let error = fixture.service.complete_discovery(&session.id).unwrap_err();

    assert!(error.is_discovery_gate_not_satisfied());
}

#[test]
fn tampered_task_contract_projection_prevents_discovery_completion() {
    let fixture = Fixture::new();
    let session = fixture.frozen_session();
    fixture
        .service
        .transition(&session.id, DiscoverySessionStatus::PlanningTasks)
        .unwrap();
    fixture
        .service
        .create_delivery_plan(&session.id, Fixture::minimal_plan())
        .unwrap();
    fixture
        .service
        .transition(
            &session.id,
            DiscoverySessionStatus::AwaitingPlanConfirmation,
        )
        .unwrap();
    let plan_subject = fixture
        .service
        .confirmation_subject(&session.id, DiscoveryCheckpoint::DeliveryPlanConfirmation)
        .unwrap();
    fixture
        .service
        .record_user_confirmation(
            &session.id,
            DiscoveryCheckpoint::DeliveryPlanConfirmation,
            plan_subject,
        )
        .unwrap();
    let plan = fixture
        .service
        .generate_task_contract_drafts(&session.id)
        .unwrap();
    fixture
        .service
        .record_discovery_evidence(
            &session.id,
            "final_discovery_report",
            "Validated before contract projection tampering",
            json!({"plan_id": plan.id.as_str()}),
        )
        .unwrap();
    fs::write(
        fixture
            .project
            .root_path
            .join(".ai-dev/loop-contracts")
            .join(format!("{}.md", plan.contract_ids[0].as_str())),
        "# Replaced contract\n",
    )
    .unwrap();

    let error = fixture.service.complete_discovery(&session.id).unwrap_err();

    assert!(error.is_discovery_gate_not_satisfied());
}

#[test]
fn discovery_generated_contract_cannot_be_confirmed_before_discovery_completes() {
    let fixture = Fixture::new();
    let session = fixture.frozen_session();
    fixture
        .service
        .transition(&session.id, DiscoverySessionStatus::PlanningTasks)
        .unwrap();
    fixture
        .service
        .create_delivery_plan(&session.id, Fixture::minimal_plan())
        .unwrap();
    fixture
        .service
        .transition(
            &session.id,
            DiscoverySessionStatus::AwaitingPlanConfirmation,
        )
        .unwrap();
    let subject = fixture
        .service
        .confirmation_subject(&session.id, DiscoveryCheckpoint::DeliveryPlanConfirmation)
        .unwrap();
    fixture
        .service
        .record_user_confirmation(
            &session.id,
            DiscoveryCheckpoint::DeliveryPlanConfirmation,
            subject,
        )
        .unwrap();
    let plan = fixture
        .service
        .generate_task_contract_drafts(&session.id)
        .unwrap();

    let error = fixture
        .contracts
        .confirm(&plan.contract_ids[0])
        .unwrap_err();

    assert!(error.is_discovery_gate_not_satisfied());
}

struct Fixture {
    service: DiscoveryService,
    project: workbench_api::domain::project::Project,
    demand: workbench_api::domain::demand::Demand,
    policy: workbench_api::domain::policy::SystemLoopPolicy,
    tasks: InternalTaskRepository,
    contracts: LoopContractRepository,
    _root: TempDir,
}

impl Fixture {
    fn new() -> Self {
        let db = Database::open_in_memory().unwrap();
        let projects = ProjectRepository::new(db.clone());
        let demands = DemandRepository::new(db.clone());
        let policies = SystemLoopPolicyRepository::new(db.clone());
        let acknowledgements = PolicyAcknowledgementRepository::new(db.clone());
        let presentation_acknowledgements =
            PolicyPresentationAcknowledgementRepository::new(db.clone());
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("Cargo.toml"),
            "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        let project = projects.create("Demo", root.path()).unwrap();
        let demand = demands
            .create(&project.id, "Demand", "Build a local workbench")
            .unwrap();
        let policy = bundled_policy().unwrap();
        policies.upsert(&policy).unwrap();
        acknowledgements
            .acknowledge(&project.id, &policy.reference())
            .unwrap();
        let presentation = bundled_presentation("system.demand-discovery", "1.0.0", "zh-CN")
            .unwrap()
            .unwrap();
        SystemPolicyPresentationRepository::new(db.clone())
            .upsert(&presentation)
            .unwrap();
        presentation_acknowledgements
            .acknowledge(&project.id, &presentation.reference)
            .unwrap();

        Self {
            service: DiscoveryService::new(db.clone()),
            tasks: InternalTaskRepository::new(db.clone()),
            contracts: LoopContractRepository::new(db),
            project,
            demand,
            policy,
            _root: root,
        }
    }

    fn create_session(&self) -> workbench_api::domain::discovery::DiscoverySession {
        self.service
            .create_session(&self.project.id, &self.demand.id, &self.policy.reference())
            .unwrap()
    }

    fn advance_to_drafting(&self, session_id: &workbench_api::domain::ids::DiscoverySessionId) {
        self.service
            .transition(session_id, DiscoverySessionStatus::Clarifying)
            .unwrap();
        self.service
            .transition(session_id, DiscoverySessionStatus::Drafting)
            .unwrap();
    }

    fn ready_for_review(&self) -> workbench_api::domain::discovery::DiscoverySession {
        let session = self.create_session();
        self.ready_for_review_from(session)
    }

    fn ready_for_review_from(
        &self,
        session: workbench_api::domain::discovery::DiscoverySession,
    ) -> workbench_api::domain::discovery::DiscoverySession {
        self.advance_to_drafting(&session.id);
        for domain in REQUIRED_DISCOVERY_DOMAINS {
            self.service
                .resolve_domain(&session.id, domain, DiscoveryDomainResolution::confirmed())
                .unwrap();
        }
        self.pass_all_readiness_gates(&session.id);
        self.service
            .transition(&session.id, DiscoverySessionStatus::ReviewReady)
            .unwrap();
        self.service.find_session(&session.id).unwrap()
    }

    fn awaiting_freeze_confirmation(&self) -> workbench_api::domain::discovery::DiscoverySession {
        let session = self.ready_for_review();
        self.awaiting_freeze_confirmation_from(session)
    }

    fn awaiting_freeze_confirmation_from(
        &self,
        session: workbench_api::domain::discovery::DiscoverySession,
    ) -> workbench_api::domain::discovery::DiscoverySession {
        let scope_subject = self
            .service
            .confirmation_subject(&session.id, DiscoveryCheckpoint::ScopeConfirmation)
            .unwrap();
        self.service
            .record_user_confirmation(
                &session.id,
                DiscoveryCheckpoint::ScopeConfirmation,
                scope_subject,
            )
            .unwrap();
        let design_subject = self
            .service
            .confirmation_subject(&session.id, DiscoveryCheckpoint::DesignConfirmation)
            .unwrap();
        self.service
            .record_user_confirmation(
                &session.id,
                DiscoveryCheckpoint::DesignConfirmation,
                design_subject,
            )
            .unwrap();
        self.service
            .transition(
                &session.id,
                DiscoverySessionStatus::AwaitingFreezeConfirmation,
            )
            .unwrap();
        self.service.find_session(&session.id).unwrap()
    }

    fn frozen_session(&self) -> workbench_api::domain::discovery::DiscoverySession {
        let session = self.awaiting_freeze_confirmation();
        let draft_hash = self.service.draft_content_hash(&session.id).unwrap();
        self.service
            .record_user_confirmation(
                &session.id,
                DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
                ConfirmationSubject::new(
                    "source_of_truth_draft",
                    session.demand_id.as_str(),
                    draft_hash,
                ),
            )
            .unwrap();
        self.service.freeze_source_of_truth(&session.id).unwrap();
        self.service.find_session(&session.id).unwrap()
    }

    fn minimal_plan() -> NewDeliveryPlan {
        NewDeliveryPlan::new(vec![NewDiscoveryStory::new(
            "First vertical slice",
            "Deliver one testable path",
            vec!["The task produces observable evidence"],
            vec![NewDiscoveryTask::new(
                "Implement vertical slice",
                "Implement only the confirmed slice",
                "Complete the first vertical slice",
            )],
        )])
    }

    fn demand_file(
        &self,
        session: &workbench_api::domain::discovery::DiscoverySession,
        file_name: &str,
    ) -> std::path::PathBuf {
        self.project
            .root_path
            .join(".ai-dev")
            .join("demands")
            .join(session.demand_id.as_str())
            .join(file_name)
    }

    fn pass_all_readiness_gates(
        &self,
        session_id: &workbench_api::domain::ids::DiscoverySessionId,
    ) {
        for gate in REQUIRED_READINESS_GATES {
            self.service
                .record_readiness_gate(session_id, gate, "validated by discovery")
                .unwrap();
        }
    }
}
