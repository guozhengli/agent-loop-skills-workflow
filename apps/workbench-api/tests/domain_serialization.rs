use serde_json::json;
use workbench_api::domain::acceptance::{
    AcceptanceDecision, AcceptanceRecord, AcceptanceWriteIntentStatus, ReviewerFinding,
    ReviewerFindingSeverity,
};
use workbench_api::domain::change_intake::{
    ChangeIntakeStage, ChangeIntakeStatus, ChangeRoute, CurrentDeliveryDisposition,
    ImpactClassification, MaterializationIntentStatus,
};
use workbench_api::domain::decision::DecisionStatus;
use workbench_api::domain::demand::DemandStatus;
use workbench_api::domain::evidence::EvidenceStatus;
use workbench_api::domain::ids::{
    AcceptanceId, AcceptanceWriteIntentId, ChangeIntakeConfirmationId, ChangeIntakeInteractionId,
    ChangeIntakeMaterializationIntentId, ChangeIntakeProposalId, ChangeIntakeRecordId,
    ChangeIntakeSessionId, DemandId, FeedbackId, KnowledgeCandidateId, LoopContractId,
    PolicyAcknowledgementId, PolicyPresentationAcknowledgementId, ProjectId, RunId,
    SourceOfTruthSnapshotId, TaskId,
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

macro_rules! assert_strict_enum_contract {
    ($type:ty, [$(($variant:path, $value:literal)),+ $(,)?]) => {{
        $(
            assert_eq!($variant.as_str(), $value);
            assert_eq!(<$type>::parse($value).unwrap(), $variant);
            assert_eq!(serde_json::to_value($variant).unwrap(), json!($value));
            assert_eq!(serde_json::from_value::<$type>(json!($value)).unwrap(), $variant);
        )+
        assert!(<$type>::parse("unknown").is_err());
        assert!(serde_json::from_value::<$type>(json!("unknown")).is_err());
    }};
}

#[test]
fn change_intake_ids_round_trip_as_stable_strings_and_generate_nonempty_values() {
    macro_rules! assert_id_contract {
        ($type:ty, $value:literal) => {{
            let id = <$type>::new($value);
            assert_eq!(id.as_str(), $value);
            let json = serde_json::to_value(&id).unwrap();
            assert_eq!(json, json!($value));
            assert_eq!(serde_json::from_value::<$type>(json).unwrap(), id);
            assert!(!<$type>::generate().as_str().is_empty());
        }};
    }

    assert_id_contract!(ChangeIntakeSessionId, "change_intake_session_123");
    assert_id_contract!(ChangeIntakeInteractionId, "change_intake_interaction_123");
    assert_id_contract!(ChangeIntakeProposalId, "change_intake_proposal_123");
    assert_id_contract!(ChangeIntakeConfirmationId, "change_intake_confirmation_123");
    assert_id_contract!(
        ChangeIntakeMaterializationIntentId,
        "change_intake_materialization_intent_123"
    );
    assert_id_contract!(ChangeIntakeRecordId, "change_intake_record_123");
    assert_id_contract!(
        PolicyPresentationAcknowledgementId,
        "policy_presentation_ack_123"
    );
}

#[test]
fn change_intake_status_has_strict_string_and_serde_contract() {
    assert_strict_enum_contract!(
        ChangeIntakeStatus,
        [
            (ChangeIntakeStatus::Created, "created"),
            (ChangeIntakeStatus::Clarifying, "clarifying"),
            (ChangeIntakeStatus::Assessing, "assessing"),
            (
                ChangeIntakeStatus::AwaitingRouteConfirmation,
                "awaiting_route_confirmation"
            ),
            (ChangeIntakeStatus::Materializing, "materializing"),
            (
                ChangeIntakeStatus::MaterializationFailed,
                "materialization_failed"
            ),
            (ChangeIntakeStatus::Completed, "completed"),
            (ChangeIntakeStatus::Blocked, "blocked"),
            (ChangeIntakeStatus::Paused, "paused"),
            (ChangeIntakeStatus::Cancelled, "cancelled"),
            (ChangeIntakeStatus::PolicyViolation, "policy_violation"),
        ]
    );
}

#[test]
fn change_intake_status_active_and_terminal_classification_is_exact() {
    let cases = [
        (ChangeIntakeStatus::Created, true, false),
        (ChangeIntakeStatus::Clarifying, true, false),
        (ChangeIntakeStatus::Assessing, true, false),
        (ChangeIntakeStatus::AwaitingRouteConfirmation, true, false),
        (ChangeIntakeStatus::Materializing, true, false),
        (ChangeIntakeStatus::MaterializationFailed, true, false),
        (ChangeIntakeStatus::Completed, false, true),
        (ChangeIntakeStatus::Blocked, true, false),
        (ChangeIntakeStatus::Paused, true, false),
        (ChangeIntakeStatus::Cancelled, false, true),
        (ChangeIntakeStatus::PolicyViolation, false, true),
    ];

    for (status, active, terminal) in cases {
        assert_eq!(status.is_active(), active, "{} active", status.as_str());
        assert_eq!(
            status.is_terminal(),
            terminal,
            "{} terminal",
            status.as_str()
        );
    }
}

#[test]
fn change_intake_stage_has_strict_string_and_serde_contract() {
    assert_strict_enum_contract!(
        ChangeIntakeStage,
        [
            (ChangeIntakeStage::LoadContext, "load_context"),
            (ChangeIntakeStage::ClarifyIntent, "clarify_intent"),
            (ChangeIntakeStage::AssessImpact, "assess_impact"),
            (ChangeIntakeStage::RecommendRoute, "recommend_route"),
            (ChangeIntakeStage::UserConfirmation, "user_confirmation"),
            (ChangeIntakeStage::Materialize, "materialize"),
            (ChangeIntakeStage::FinalizeRecord, "finalize_record"),
        ]
    );
}

#[test]
fn change_route_has_strict_string_and_serde_contract() {
    assert_strict_enum_contract!(
        ChangeRoute,
        [
            (
                ChangeRoute::ImplementationCorrection,
                "implementation_correction"
            ),
            (ChangeRoute::CurrentDemandChange, "current_demand_change"),
            (ChangeRoute::Backlog, "backlog"),
            (ChangeRoute::NewDemand, "new_demand"),
        ]
    );
}

#[test]
fn current_delivery_disposition_has_strict_string_and_serde_contract() {
    assert_strict_enum_contract!(
        CurrentDeliveryDisposition,
        [
            (
                CurrentDeliveryDisposition::RequiresCorrection,
                "requires_correction"
            ),
            (
                CurrentDeliveryDisposition::CloseUnaccepted,
                "close_unaccepted"
            ),
        ]
    );
}

#[test]
fn impact_classification_has_strict_string_and_serde_contract() {
    assert_strict_enum_contract!(
        ImpactClassification,
        [
            (ImpactClassification::Preserved, "preserved"),
            (
                ImpactClassification::ImplementationGap,
                "implementation_gap"
            ),
            (ImpactClassification::MaterialChange, "material_change"),
            (
                ImpactClassification::NotApplicableWithReason,
                "not_applicable_with_reason"
            ),
        ]
    );
}

#[test]
fn materialization_intent_status_has_strict_string_and_serde_contract() {
    assert_strict_enum_contract!(
        MaterializationIntentStatus,
        [
            (MaterializationIntentStatus::Prepared, "prepared"),
            (
                MaterializationIntentStatus::FilesInstalled,
                "files_installed"
            ),
            (MaterializationIntentStatus::Committed, "committed"),
            (MaterializationIntentStatus::Failed, "failed"),
        ]
    );
}
