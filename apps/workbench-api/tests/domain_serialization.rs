use serde_json::{json, Value};
use workbench_api::ai_dev_fs::acceptance::{render as render_acceptance, AcceptanceProjection};
use workbench_api::domain::acceptance::{
    AcceptanceDecision, AcceptanceRecord, AcceptanceWriteIntentStatus, ReviewerFinding,
    ReviewerFindingSeverity,
};
use workbench_api::domain::change_intake::{
    ChangeImpact, ChangeImpactAssessment, ChangeIntakeProposal, ChangeIntakeStage,
    ChangeIntakeStatus, ChangeRoute, ContractScopeBlueprint, CurrentDeliveryDisposition,
    CurrentDemandChangeRouteBlueprint, DeferredRouteBlueprint, DiscoveryDomainPlanEntry,
    DiscoveryDomainPlanMode, DiscoveryDomainPlanSet, DraftDemandBlueprint, ImpactClassification,
    ImplementationCorrectionBlueprint, ImplementationCorrectionRouteBlueprint,
    InheritedDiscoveryDomainStatus, MaterializationIntentStatus, ReplacementStoryBlueprint,
    ReplacementTaskBlueprint, RouteBlueprints,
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
use workbench_api::domain::policy::{
    PolicyPresentationAcknowledgement, PolicyPresentationReference, PolicyReference,
};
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
        presentation: None,
        presentation_acknowledgement_id: None,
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
fn acceptance_projection_includes_presentation_binding_only_when_present() {
    let presentation = PolicyPresentationReference {
        policy_id: "system.acceptance".to_string(),
        policy_version: "1.0.0".to_string(),
        policy_hash: "policy_hash".to_string(),
        locale: "zh-CN".to_string(),
        presentation_version: "1.0.0".to_string(),
        presentation_hash: "presentation_hash".to_string(),
    };
    let bytes = render_acceptance(&AcceptanceProjection {
        acceptance_id: "acceptance_1",
        project_id: "project_1",
        demand_id: "demand_1",
        task_id: "task_1",
        run_id: "run_1",
        decision: "change_requested",
        reason: Some("需要修正"),
        policy_id: "system.acceptance",
        policy_version: "1.0.0",
        policy_hash: "policy_hash",
        acknowledgement_id: "policy_ack_1",
        presentation: Some(&presentation),
        presentation_acknowledgement_id: Some("policy_presentation_ack_1"),
        source_snapshot_id: "snapshot_1",
        source_snapshot_hash: "snapshot_hash",
        task_context_hash: "task_hash",
        loop_contract_id: "contract_1",
        loop_contract_hash: "contract_hash",
        evidence_manifest_hash: "evidence_hash",
        change_summary_hash: "summary_hash",
        reviewer_result_hash: "reviewer_hash",
        knowledge_candidate_id: None,
        created_at: "2026-07-14T12:00:00Z",
    });
    let markdown = String::from_utf8(bytes).unwrap();
    assert!(markdown.contains("Presentation locale: `zh-CN`"));
    assert!(markdown.contains("Presentation version: `1.0.0`"));
    assert!(markdown.contains("Presentation hash: `presentation_hash`"));
    assert!(markdown.contains("Presentation acknowledgement id: `policy_presentation_ack_1`"));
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

#[test]
fn change_intake_proposal_round_trips_complete_route_blueprints() {
    let correction = ImplementationCorrectionBlueprint {
        replacement_story: ReplacementStoryBlueprint {
            title: "修正验收状态".to_string(),
            body: "补齐已经确认的界面行为。".to_string(),
            acceptance_criteria: vec!["空状态和错误状态均可验证。".to_string()],
        },
        replacement_task: ReplacementTaskBlueprint {
            title: "实现状态修正".to_string(),
            body: "只修正当前实现缺口。".to_string(),
            goal: "满足原验收标准。".to_string(),
            verification_commands: vec!["npm test".to_string()],
        },
        contract_scope: ContractScopeBlueprint {
            allowed_actions: vec!["修改已确认范围内的实现".to_string()],
            forbidden_actions: vec!["扩大产品范围".to_string()],
            human_decision_points: vec!["需要改变架构时暂停".to_string()],
        },
    };
    let inherited = DiscoveryDomainPlanEntry {
        mode: DiscoveryDomainPlanMode::Inherit,
        source_status: InheritedDiscoveryDomainStatus::Confirmed,
        inherit_reason: Some("该领域未变化。".to_string()),
        draft_delta: None,
    };
    let reopened = DiscoveryDomainPlanEntry {
        mode: DiscoveryDomainPlanMode::Reopen,
        source_status: InheritedDiscoveryDomainStatus::Confirmed,
        inherit_reason: None,
        draft_delta: Some("重新确认界面状态。".to_string()),
    };
    let proposal = ChangeIntakeProposal {
        id: ChangeIntakeProposalId::new("change_intake_proposal_1"),
        session_id: ChangeIntakeSessionId::new("change_intake_session_1"),
        sequence: 1,
        advisor_kind: "scripted".to_string(),
        context_hash: "context_hash".to_string(),
        recommended_route: ChangeRoute::ImplementationCorrection,
        summary: "建议修正实现。".to_string(),
        rationale: "需求本身没有变化。".to_string(),
        impact: ChangeImpact {
            requirements: ChangeImpactAssessment::preserved("需求保持不变。"),
            architecture: ChangeImpactAssessment::preserved("架构保持不变。"),
            ui: ChangeImpactAssessment::implementation_gap("界面状态未完整实现。"),
            testing: ChangeImpactAssessment::implementation_gap("需要补充浏览器验证。"),
            permissions: ChangeImpactAssessment::preserved("权限保持不变。"),
            decision_boundary: ChangeImpactAssessment::preserved("决策边界保持不变。"),
        },
        preserved_items: vec!["原需求范围".to_string()],
        changed_items: vec!["界面状态实现".to_string()],
        route_blueprints: RouteBlueprints {
            implementation_correction: ImplementationCorrectionRouteBlueprint {
                available: true,
                unavailable_reason: None,
                blueprint: Some(correction.clone()),
            },
            current_demand_change: CurrentDemandChangeRouteBlueprint {
                available: true,
                unavailable_reason: None,
                domain_plan: Some(DiscoveryDomainPlanSet {
                    product_intent: inherited.clone(),
                    scope: inherited.clone(),
                    user_flows: inherited.clone(),
                    functional_requirements: inherited.clone(),
                    architecture: inherited.clone(),
                    ui_ux: reopened.clone(),
                    testing: reopened,
                    security_permissions: inherited.clone(),
                    execution_boundary: inherited.clone(),
                    delivery_plan: inherited.clone(),
                    risks_assumptions: inherited,
                }),
            },
            backlog: DeferredRouteBlueprint {
                available: true,
                unavailable_reason: None,
                draft_demand: Some(DraftDemandBlueprint {
                    title: "后续改进".to_string(),
                    raw_text: "作为待办需求保存。".to_string(),
                }),
                requires_correction_blueprint: Some(correction.clone()),
            },
            new_demand: DeferredRouteBlueprint {
                available: true,
                unavailable_reason: None,
                draft_demand: Some(DraftDemandBlueprint {
                    title: "独立需求".to_string(),
                    raw_text: "拆分为独立需求。".to_string(),
                }),
                requires_correction_blueprint: Some(correction),
            },
        },
        missing_questions: Vec::new(),
        proposal_hash: "proposal_hash".to_string(),
        created_at: "2026-07-14T12:00:00Z".to_string(),
    };

    let value = serde_json::to_value(&proposal).unwrap();
    assert_eq!(
        value["route_blueprints"]["current_demand_change"]["domain_plan"]
            .as_object()
            .unwrap()
            .len(),
        11
    );
    assert_eq!(
        serde_json::from_value::<ChangeIntakeProposal>(value).unwrap(),
        proposal
    );
}

#[test]
fn policy_presentation_acknowledgement_round_trips_as_a_domain_value() {
    let acknowledgement = PolicyPresentationAcknowledgement {
        id: PolicyPresentationAcknowledgementId::new("policy_presentation_ack_1"),
        project_id: ProjectId::new("project_1"),
        presentation: PolicyPresentationReference {
            policy_id: "system.change-intake".to_string(),
            policy_version: "1.0.0".to_string(),
            policy_hash: "policy_hash".to_string(),
            locale: "zh-CN".to_string(),
            presentation_version: "1.0.0".to_string(),
            presentation_hash: "presentation_hash".to_string(),
        },
    };

    let value: Value = serde_json::to_value(&acknowledgement).unwrap();
    assert_eq!(value["presentation"]["locale"], "zh-CN");
    assert_eq!(
        serde_json::from_value::<PolicyPresentationAcknowledgement>(value).unwrap(),
        acknowledgement
    );
}
