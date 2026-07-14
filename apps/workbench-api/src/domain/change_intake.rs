use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt::{Display, Formatter};

use super::ids::{
    AcceptanceId, ChangeIntakeConfirmationId, ChangeIntakeInteractionId,
    ChangeIntakeMaterializationIntentId, ChangeIntakeProposalId, ChangeIntakeRecordId,
    ChangeIntakeSessionId, DemandId, LoopContractId, PolicyAcknowledgementId,
    PolicyPresentationAcknowledgementId, ProjectId, RunId, SourceOfTruthSnapshotId, TaskId,
};
use super::loop_contract::TaskLoopContractTerms;
use super::policy::{PolicyPresentationReference, PolicyReference};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeIntakeParseError {
    enum_name: &'static str,
    value: String,
}

impl ChangeIntakeParseError {
    fn new(enum_name: &'static str, value: &str) -> Self {
        Self {
            enum_name,
            value: value.to_owned(),
        }
    }
}

impl Display for ChangeIntakeParseError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "unknown {} value: {}",
            self.enum_name, self.value
        )
    }
}

impl std::error::Error for ChangeIntakeParseError {}

macro_rules! strict_enum {
    ($name:ident { $($variant:ident => $value:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $value),+
                }
            }

            pub fn parse(value: &str) -> Result<Self, ChangeIntakeParseError> {
                match value {
                    $($value => Ok(Self::$variant)),+,
                    _ => Err(ChangeIntakeParseError::new(stringify!($name), value)),
                }
            }
        }
    };
}

strict_enum!(ChangeIntakeStatus {
    Created => "created",
    Clarifying => "clarifying",
    Assessing => "assessing",
    AwaitingRouteConfirmation => "awaiting_route_confirmation",
    Materializing => "materializing",
    MaterializationFailed => "materialization_failed",
    Completed => "completed",
    Blocked => "blocked",
    Paused => "paused",
    Cancelled => "cancelled",
    PolicyViolation => "policy_violation",
});

impl ChangeIntakeStatus {
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Created
                | Self::Clarifying
                | Self::Assessing
                | Self::AwaitingRouteConfirmation
                | Self::Materializing
                | Self::MaterializationFailed
                | Self::Blocked
                | Self::Paused
        )
    }

    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Cancelled | Self::PolicyViolation
        )
    }
}

strict_enum!(ChangeIntakeStage {
    LoadContext => "load_context",
    ClarifyIntent => "clarify_intent",
    AssessImpact => "assess_impact",
    RecommendRoute => "recommend_route",
    UserConfirmation => "user_confirmation",
    Materialize => "materialize",
    FinalizeRecord => "finalize_record",
});

strict_enum!(ChangeRoute {
    ImplementationCorrection => "implementation_correction",
    CurrentDemandChange => "current_demand_change",
    Backlog => "backlog",
    NewDemand => "new_demand",
});

strict_enum!(CurrentDeliveryDisposition {
    RequiresCorrection => "requires_correction",
    CloseUnaccepted => "close_unaccepted",
});

strict_enum!(ImpactClassification {
    Preserved => "preserved",
    ImplementationGap => "implementation_gap",
    MaterialChange => "material_change",
    NotApplicableWithReason => "not_applicable_with_reason",
});

strict_enum!(MaterializationIntentStatus {
    Prepared => "prepared",
    FilesInstalled => "files_installed",
    Committed => "committed",
    Failed => "failed",
});

strict_enum!(DiscoveryDomainPlanMode {
    Inherit => "inherit",
    Reopen => "reopen",
});

strict_enum!(InheritedDiscoveryDomainStatus {
    Confirmed => "confirmed",
    NotApplicableWithReason => "not_applicable_with_reason",
});

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeImpactAssessment {
    pub classification: ImpactClassification,
    pub reason: String,
}

impl ChangeImpactAssessment {
    pub fn preserved(reason: impl Into<String>) -> Self {
        Self {
            classification: ImpactClassification::Preserved,
            reason: reason.into(),
        }
    }

    pub fn implementation_gap(reason: impl Into<String>) -> Self {
        Self {
            classification: ImpactClassification::ImplementationGap,
            reason: reason.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeImpact {
    pub requirements: ChangeImpactAssessment,
    pub architecture: ChangeImpactAssessment,
    pub ui: ChangeImpactAssessment,
    pub testing: ChangeImpactAssessment,
    pub permissions: ChangeImpactAssessment,
    pub decision_boundary: ChangeImpactAssessment,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplacementStoryBlueprint {
    pub title: String,
    pub body: String,
    pub acceptance_criteria: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplacementTaskBlueprint {
    pub title: String,
    pub body: String,
    pub goal: String,
    pub verification_commands: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractScopeBlueprint {
    pub allowed_actions: Vec<String>,
    pub forbidden_actions: Vec<String>,
    pub human_decision_points: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImplementationCorrectionBlueprint {
    pub replacement_story: ReplacementStoryBlueprint,
    pub replacement_task: ReplacementTaskBlueprint,
    pub contract_scope: ContractScopeBlueprint,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImplementationCorrectionRouteBlueprint {
    pub available: bool,
    pub unavailable_reason: Option<String>,
    pub blueprint: Option<ImplementationCorrectionBlueprint>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplacementAuthority {
    pub plan: ReplacementPlanAuthority,
    pub story: ReplacementStoryAuthority,
    pub task: ReplacementTaskAuthority,
    pub contract: ReplacementContractAuthority,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplacementPlanAuthority {
    pub id: String,
    pub demand_id: String,
    pub source_snapshot_id: String,
    pub content_hash: String,
    pub origin_change_intake_id: String,
    pub replaces_delivery_plan_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplacementStoryAuthority {
    pub id: String,
    pub demand_id: String,
    pub delivery_plan_id: String,
    pub source_snapshot_id: String,
    pub title: String,
    pub body: String,
    pub acceptance_criteria: Vec<String>,
    pub origin_change_intake_id: String,
    pub replaces_story_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplacementTaskAuthority {
    pub id: String,
    pub story_id: String,
    pub demand_id: String,
    pub project_id: String,
    pub delivery_plan_id: String,
    pub source_snapshot_id: String,
    pub loop_contract_id: String,
    pub title: String,
    pub body: String,
    pub task_context_hash: String,
    pub planned_contract_goal: String,
    pub origin_change_intake_id: String,
    pub replaces_task_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplacementContractAuthority {
    pub id: String,
    pub project_id: String,
    pub demand_id: String,
    pub task_id: String,
    pub source_snapshot_id: String,
    pub source_snapshot_hash: String,
    pub task_context_hash: String,
    pub terms: TaskLoopContractTerms,
    pub origin_change_intake_id: String,
    pub replaces_contract_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeDiscoveryAuthority {
    pub id: String,
    pub project_id: String,
    pub demand_id: String,
    pub origin_change_intake_id: String,
    pub parent_snapshot_id: String,
    pub policy: PolicyReference,
    pub acknowledgement_id: String,
    pub presentation: PolicyPresentationReference,
    pub presentation_acknowledgement_id: String,
    pub domains: Vec<ChangeDiscoveryDomainAuthority>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeDiscoveryDomainAuthority {
    pub domain: String,
    pub status: String,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DraftDemandAuthority {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub raw_text: String,
    pub status: String,
    pub origin_change_intake_id: String,
    pub parent_demand_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscoveryDomainPlanEntry {
    pub mode: DiscoveryDomainPlanMode,
    pub source_status: InheritedDiscoveryDomainStatus,
    pub inherit_reason: Option<String>,
    pub draft_delta: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscoveryDomainPlanSet {
    pub product_intent: DiscoveryDomainPlanEntry,
    pub scope: DiscoveryDomainPlanEntry,
    pub user_flows: DiscoveryDomainPlanEntry,
    pub functional_requirements: DiscoveryDomainPlanEntry,
    pub architecture: DiscoveryDomainPlanEntry,
    pub ui_ux: DiscoveryDomainPlanEntry,
    pub testing: DiscoveryDomainPlanEntry,
    pub security_permissions: DiscoveryDomainPlanEntry,
    pub execution_boundary: DiscoveryDomainPlanEntry,
    pub delivery_plan: DiscoveryDomainPlanEntry,
    pub risks_assumptions: DiscoveryDomainPlanEntry,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurrentDemandChangeRouteBlueprint {
    pub available: bool,
    pub unavailable_reason: Option<String>,
    pub domain_plan: Option<DiscoveryDomainPlanSet>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DraftDemandBlueprint {
    pub title: String,
    pub raw_text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeferredRouteBlueprint {
    pub available: bool,
    pub unavailable_reason: Option<String>,
    pub draft_demand: Option<DraftDemandBlueprint>,
    pub requires_correction_blueprint: Option<ImplementationCorrectionBlueprint>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteBlueprints {
    pub implementation_correction: ImplementationCorrectionRouteBlueprint,
    pub current_demand_change: CurrentDemandChangeRouteBlueprint,
    pub backlog: DeferredRouteBlueprint,
    pub new_demand: DeferredRouteBlueprint,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeIntakeProposal {
    pub id: ChangeIntakeProposalId,
    pub session_id: ChangeIntakeSessionId,
    pub sequence: i64,
    pub advisor_kind: String,
    pub context_hash: String,
    pub recommended_route: ChangeRoute,
    pub summary: String,
    pub rationale: String,
    pub impact: ChangeImpact,
    pub preserved_items: Vec<String>,
    pub changed_items: Vec<String>,
    pub route_blueprints: RouteBlueprints,
    pub missing_questions: Vec<String>,
    pub proposal_hash: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewChangeIntakeSession {
    pub id: ChangeIntakeSessionId,
    pub project_id: ProjectId,
    pub demand_id: DemandId,
    pub acceptance_id: AcceptanceId,
    pub run_id: RunId,
    pub task_id: TaskId,
    pub loop_contract_id: LoopContractId,
    pub source_snapshot_id: SourceOfTruthSnapshotId,
    pub restarts_session_id: Option<ChangeIntakeSessionId>,
    pub policy: PolicyReference,
    pub policy_acknowledgement_id: PolicyAcknowledgementId,
    pub presentation: PolicyPresentationReference,
    pub presentation_acknowledgement_id: PolicyPresentationAcknowledgementId,
    pub context_hash: String,
    pub draft_path: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeIntakeSession {
    pub id: ChangeIntakeSessionId,
    pub project_id: ProjectId,
    pub demand_id: DemandId,
    pub acceptance_id: AcceptanceId,
    pub run_id: RunId,
    pub task_id: TaskId,
    pub loop_contract_id: LoopContractId,
    pub source_snapshot_id: SourceOfTruthSnapshotId,
    pub restarts_session_id: Option<ChangeIntakeSessionId>,
    pub policy: PolicyReference,
    pub policy_acknowledgement_id: PolicyAcknowledgementId,
    pub presentation: PolicyPresentationReference,
    pub presentation_acknowledgement_id: PolicyPresentationAcknowledgementId,
    pub status: ChangeIntakeStatus,
    pub resume_status: Option<ChangeIntakeStatus>,
    pub stage: ChangeIntakeStage,
    pub context_hash: String,
    pub clarification: Value,
    pub current_proposal_id: Option<ChangeIntakeProposalId>,
    pub selected_route: Option<ChangeRoute>,
    pub current_delivery_disposition: Option<CurrentDeliveryDisposition>,
    pub blocked_reason: Option<String>,
    pub state_revision: i64,
    pub draft_path: String,
    pub created_at: String,
    pub updated_at: String,
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeIntakeInteraction {
    pub id: ChangeIntakeInteractionId,
    pub session_id: ChangeIntakeSessionId,
    pub sequence: i64,
    pub interaction_type: String,
    pub body: Value,
    pub made_progress: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewChangeIntakeConfirmation {
    pub id: ChangeIntakeConfirmationId,
    pub session_id: ChangeIntakeSessionId,
    pub proposal_id: ChangeIntakeProposalId,
    pub proposal_hash: String,
    pub recommended_route: ChangeRoute,
    pub selected_route: ChangeRoute,
    pub override_reason: Option<String>,
    pub current_delivery_disposition: Option<CurrentDeliveryDisposition>,
    pub selected_blueprint: Value,
    pub subject_hash: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeIntakeConfirmation {
    pub id: ChangeIntakeConfirmationId,
    pub session_id: ChangeIntakeSessionId,
    pub proposal_id: ChangeIntakeProposalId,
    pub proposal_hash: String,
    pub recommended_route: ChangeRoute,
    pub selected_route: ChangeRoute,
    pub override_reason: Option<String>,
    pub current_delivery_disposition: Option<CurrentDeliveryDisposition>,
    pub selected_blueprint: Value,
    pub subject_hash: String,
    pub confirmed_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewMaterializationIntent {
    pub id: ChangeIntakeMaterializationIntentId,
    pub session_id: ChangeIntakeSessionId,
    pub confirmation_id: ChangeIntakeConfirmationId,
    pub subject_hash: String,
    pub route: ChangeRoute,
    pub expected_state: Value,
    pub output_ids: Value,
    pub projection: Value,
    pub owned_paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterializationIntent {
    pub id: ChangeIntakeMaterializationIntentId,
    pub session_id: ChangeIntakeSessionId,
    pub confirmation_id: ChangeIntakeConfirmationId,
    pub subject_hash: String,
    pub route: ChangeRoute,
    pub expected_state: Value,
    pub output_ids: Value,
    pub projection: Value,
    pub owned_paths: Vec<String>,
    pub installed_hashes: Option<Value>,
    pub status: MaterializationIntentStatus,
    pub owner_token: Option<String>,
    pub lease_expires_at: Option<String>,
    pub state_revision: i64,
    pub failure_reason: Option<String>,
    pub attempt_count: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewChangeIntakeRecord {
    pub id: ChangeIntakeRecordId,
    pub session_id: ChangeIntakeSessionId,
    pub project_id: ProjectId,
    pub demand_id: DemandId,
    pub acceptance_id: AcceptanceId,
    pub confirmation_id: ChangeIntakeConfirmationId,
    pub selected_route: ChangeRoute,
    pub current_delivery_disposition: Option<CurrentDeliveryDisposition>,
    pub proposal_hash: String,
    pub context_hash: String,
    pub output_refs: Value,
    pub presentation: PolicyPresentationReference,
    pub presentation_acknowledgement_id: PolicyPresentationAcknowledgementId,
    pub record_path: String,
    pub record_hash: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeIntakeRecord {
    pub id: ChangeIntakeRecordId,
    pub session_id: ChangeIntakeSessionId,
    pub project_id: ProjectId,
    pub demand_id: DemandId,
    pub acceptance_id: AcceptanceId,
    pub confirmation_id: ChangeIntakeConfirmationId,
    pub selected_route: ChangeRoute,
    pub current_delivery_disposition: Option<CurrentDeliveryDisposition>,
    pub proposal_hash: String,
    pub context_hash: String,
    pub output_refs: Value,
    pub presentation: PolicyPresentationReference,
    pub presentation_acknowledgement_id: PolicyPresentationAcknowledgementId,
    pub record_path: String,
    pub record_hash: String,
    pub created_at: String,
}
