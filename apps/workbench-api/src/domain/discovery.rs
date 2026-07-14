use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::ids::{
    ConfirmationRecordId, DeliveryPlanId, DemandId, DiscoveryInteractionId, DiscoverySessionId,
    LoopContractId, PolicyAcknowledgementId, PolicyPresentationAcknowledgementId, ProjectId,
    SourceOfTruthSnapshotId, TaskId,
};
use super::loop_contract::TaskLoopContractTerms;
use super::policy::PolicyPresentationReference;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscoverySessionStatus {
    Created,
    Clarifying,
    Drafting,
    ReviewReady,
    AwaitingFreezeConfirmation,
    Frozen,
    PlanningTasks,
    AwaitingPlanConfirmation,
    Completed,
    Blocked,
    Paused,
    Cancelled,
    PolicyViolation,
}

impl DiscoverySessionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Clarifying => "clarifying",
            Self::Drafting => "drafting",
            Self::ReviewReady => "review_ready",
            Self::AwaitingFreezeConfirmation => "awaiting_freeze_confirmation",
            Self::Frozen => "frozen",
            Self::PlanningTasks => "planning_tasks",
            Self::AwaitingPlanConfirmation => "awaiting_plan_confirmation",
            Self::Completed => "completed",
            Self::Blocked => "blocked",
            Self::Paused => "paused",
            Self::Cancelled => "cancelled",
            Self::PolicyViolation => "policy_violation",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "clarifying" => Self::Clarifying,
            "drafting" => Self::Drafting,
            "review_ready" => Self::ReviewReady,
            "awaiting_freeze_confirmation" => Self::AwaitingFreezeConfirmation,
            "frozen" => Self::Frozen,
            "planning_tasks" => Self::PlanningTasks,
            "awaiting_plan_confirmation" => Self::AwaitingPlanConfirmation,
            "completed" => Self::Completed,
            "blocked" => Self::Blocked,
            "paused" => Self::Paused,
            "cancelled" => Self::Cancelled,
            "policy_violation" => Self::PolicyViolation,
            _ => Self::Created,
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Cancelled | Self::PolicyViolation
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscoveryDomain {
    ProductIntent,
    Scope,
    UserFlows,
    FunctionalRequirements,
    Architecture,
    UiUx,
    Testing,
    SecurityPermissions,
    ExecutionBoundary,
    DeliveryPlan,
    RisksAssumptions,
}

impl DiscoveryDomain {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ProductIntent => "product_intent",
            Self::Scope => "scope",
            Self::UserFlows => "user_flows",
            Self::FunctionalRequirements => "functional_requirements",
            Self::Architecture => "architecture",
            Self::UiUx => "ui_ux",
            Self::Testing => "testing",
            Self::SecurityPermissions => "security_permissions",
            Self::ExecutionBoundary => "execution_boundary",
            Self::DeliveryPlan => "delivery_plan",
            Self::RisksAssumptions => "risks_assumptions",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "product_intent" => Some(Self::ProductIntent),
            "scope" => Some(Self::Scope),
            "user_flows" => Some(Self::UserFlows),
            "functional_requirements" => Some(Self::FunctionalRequirements),
            "architecture" => Some(Self::Architecture),
            "ui_ux" => Some(Self::UiUx),
            "testing" => Some(Self::Testing),
            "security_permissions" => Some(Self::SecurityPermissions),
            "execution_boundary" => Some(Self::ExecutionBoundary),
            "delivery_plan" => Some(Self::DeliveryPlan),
            "risks_assumptions" => Some(Self::RisksAssumptions),
            _ => None,
        }
    }
}

pub const REQUIRED_DISCOVERY_DOMAINS: [DiscoveryDomain; 11] = [
    DiscoveryDomain::ProductIntent,
    DiscoveryDomain::Scope,
    DiscoveryDomain::UserFlows,
    DiscoveryDomain::FunctionalRequirements,
    DiscoveryDomain::Architecture,
    DiscoveryDomain::UiUx,
    DiscoveryDomain::Testing,
    DiscoveryDomain::SecurityPermissions,
    DiscoveryDomain::ExecutionBoundary,
    DiscoveryDomain::DeliveryPlan,
    DiscoveryDomain::RisksAssumptions,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscoveryReadinessGate {
    NoCriticalAssumptions,
    StructuralValidation,
    RequirementAcceptanceMapping,
    UiStateCoverage,
    ArchitectureConsistency,
    TestEvidenceMapping,
    DecisionBoundaryCoverage,
    CrossFileConsistency,
}

impl DiscoveryReadinessGate {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoCriticalAssumptions => "no_critical_assumptions",
            Self::StructuralValidation => "structural_validation",
            Self::RequirementAcceptanceMapping => "requirement_acceptance_mapping",
            Self::UiStateCoverage => "ui_state_coverage",
            Self::ArchitectureConsistency => "architecture_consistency",
            Self::TestEvidenceMapping => "test_evidence_mapping",
            Self::DecisionBoundaryCoverage => "decision_boundary_coverage",
            Self::CrossFileConsistency => "cross_file_consistency",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "no_critical_assumptions" => Some(Self::NoCriticalAssumptions),
            "structural_validation" => Some(Self::StructuralValidation),
            "requirement_acceptance_mapping" => Some(Self::RequirementAcceptanceMapping),
            "ui_state_coverage" => Some(Self::UiStateCoverage),
            "architecture_consistency" => Some(Self::ArchitectureConsistency),
            "test_evidence_mapping" => Some(Self::TestEvidenceMapping),
            "decision_boundary_coverage" => Some(Self::DecisionBoundaryCoverage),
            "cross_file_consistency" => Some(Self::CrossFileConsistency),
            _ => None,
        }
    }
}

pub const REQUIRED_READINESS_GATES: [DiscoveryReadinessGate; 8] = [
    DiscoveryReadinessGate::NoCriticalAssumptions,
    DiscoveryReadinessGate::StructuralValidation,
    DiscoveryReadinessGate::RequirementAcceptanceMapping,
    DiscoveryReadinessGate::UiStateCoverage,
    DiscoveryReadinessGate::ArchitectureConsistency,
    DiscoveryReadinessGate::TestEvidenceMapping,
    DiscoveryReadinessGate::DecisionBoundaryCoverage,
    DiscoveryReadinessGate::CrossFileConsistency,
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveryReadinessGateState {
    pub session_id: DiscoverySessionId,
    pub gate: DiscoveryReadinessGate,
    pub passed: bool,
    pub evidence_summary: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscoveryDomainStatus {
    Unresolved,
    Confirmed,
    NotApplicableWithReason,
    BlockedForUserDecision,
}

impl DiscoveryDomainStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unresolved => "unresolved",
            Self::Confirmed => "confirmed",
            Self::NotApplicableWithReason => "not_applicable_with_reason",
            Self::BlockedForUserDecision => "blocked_for_user_decision",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "confirmed" => Self::Confirmed,
            "not_applicable_with_reason" => Self::NotApplicableWithReason,
            "blocked_for_user_decision" => Self::BlockedForUserDecision,
            _ => Self::Unresolved,
        }
    }

    pub fn satisfies_readiness(self) -> bool {
        matches!(self, Self::Confirmed | Self::NotApplicableWithReason)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveryDomainState {
    pub session_id: DiscoverySessionId,
    pub domain: DiscoveryDomain,
    pub status: DiscoveryDomainStatus,
    pub reason: Option<String>,
    pub focused_attempts: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryDomainResolution {
    pub status: DiscoveryDomainStatus,
    pub reason: Option<String>,
}

impl DiscoveryDomainResolution {
    pub fn confirmed() -> Self {
        Self {
            status: DiscoveryDomainStatus::Confirmed,
            reason: None,
        }
    }

    pub fn not_applicable(reason: impl Into<String>) -> Self {
        Self {
            status: DiscoveryDomainStatus::NotApplicableWithReason,
            reason: Some(reason.into()),
        }
    }

    pub fn blocked(reason: impl Into<String>) -> Self {
        Self {
            status: DiscoveryDomainStatus::BlockedForUserDecision,
            reason: Some(reason.into()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscoveryCheckpoint {
    PolicyAcknowledgement,
    ScopeConfirmation,
    DesignConfirmation,
    SourceOfTruthFreezeConfirmation,
    DeliveryPlanConfirmation,
}

impl DiscoveryCheckpoint {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PolicyAcknowledgement => "policy_acknowledgement",
            Self::ScopeConfirmation => "scope_confirmation",
            Self::DesignConfirmation => "design_confirmation",
            Self::SourceOfTruthFreezeConfirmation => "source_of_truth_freeze_confirmation",
            Self::DeliveryPlanConfirmation => "delivery_plan_confirmation",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfirmationSubject {
    pub subject_type: String,
    pub subject_id: String,
    pub subject_hash: String,
}

impl ConfirmationSubject {
    pub fn new(
        subject_type: impl Into<String>,
        subject_id: impl Into<String>,
        subject_hash: impl Into<String>,
    ) -> Self {
        Self {
            subject_type: subject_type.into(),
            subject_id: subject_id.into(),
            subject_hash: subject_hash.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfirmationRecord {
    pub id: ConfirmationRecordId,
    pub session_id: DiscoverySessionId,
    pub checkpoint: DiscoveryCheckpoint,
    pub subject_type: String,
    pub subject_id: String,
    pub subject_hash: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiscoveryInteractionInput {
    pub interaction_type: String,
    pub body: Value,
    pub domain: Option<DiscoveryDomain>,
    pub made_progress: bool,
}

impl DiscoveryInteractionInput {
    pub fn new(
        interaction_type: impl Into<String>,
        body: Value,
        domain: Option<DiscoveryDomain>,
        made_progress: bool,
    ) -> Self {
        Self {
            interaction_type: interaction_type.into(),
            body,
            domain,
            made_progress,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiscoveryInteraction {
    pub id: DiscoveryInteractionId,
    pub session_id: DiscoverySessionId,
    pub sequence: i64,
    pub interaction_type: String,
    pub body: Value,
    pub domain: Option<DiscoveryDomain>,
    pub made_progress: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveryDecisionRecord {
    pub status: String,
    pub reason: String,
    pub question: String,
    pub resolution: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoverySession {
    pub id: DiscoverySessionId,
    pub project_id: ProjectId,
    pub demand_id: DemandId,
    pub policy_id: String,
    pub policy_version: String,
    pub policy_hash: String,
    pub acknowledgement_id: PolicyAcknowledgementId,
    #[serde(default)]
    pub presentation: Option<PolicyPresentationReference>,
    #[serde(default)]
    pub presentation_acknowledgement_id: Option<PolicyPresentationAcknowledgementId>,
    pub status: DiscoverySessionStatus,
    pub resume_status: Option<DiscoverySessionStatus>,
    pub no_progress_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDiscoveryTask {
    pub title: String,
    pub body: String,
    pub contract_goal: String,
}

impl NewDiscoveryTask {
    pub fn new(
        title: impl Into<String>,
        body: impl Into<String>,
        contract_goal: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            contract_goal: contract_goal.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDiscoveryStory {
    pub title: String,
    pub body: String,
    pub acceptance_criteria: Vec<String>,
    pub tasks: Vec<NewDiscoveryTask>,
}

impl NewDiscoveryStory {
    pub fn new(
        title: impl Into<String>,
        body: impl Into<String>,
        acceptance_criteria: Vec<impl Into<String>>,
        tasks: Vec<NewDiscoveryTask>,
    ) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            acceptance_criteria: acceptance_criteria.into_iter().map(Into::into).collect(),
            tasks,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDeliveryPlan {
    pub stories: Vec<NewDiscoveryStory>,
}

impl NewDeliveryPlan {
    pub fn new(stories: Vec<NewDiscoveryStory>) -> Self {
        Self { stories }
    }

    pub fn is_testable(&self) -> bool {
        !self.stories.is_empty()
            && self.stories.iter().all(|story| {
                !story.title.trim().is_empty()
                    && !story.body.trim().is_empty()
                    && !story.acceptance_criteria.is_empty()
                    && story
                        .acceptance_criteria
                        .iter()
                        .all(|criterion| !criterion.trim().is_empty())
                    && !story.tasks.is_empty()
                    && story.tasks.iter().all(|task| {
                        !task.title.trim().is_empty()
                            && !task.body.trim().is_empty()
                            && !task.contract_goal.trim().is_empty()
                    })
            })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryPlan {
    pub id: DeliveryPlanId,
    pub session_id: DiscoverySessionId,
    pub source_snapshot_id: SourceOfTruthSnapshotId,
    pub content_hash: String,
    pub task_ids: Vec<TaskId>,
    pub contract_ids: Vec<LoopContractId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecutionArtifactBundle {
    pub task_id: TaskId,
    pub task_title: String,
    pub task_body: String,
    pub task_context_hash: String,
    pub acceptance_criteria: Vec<String>,
    pub contract_id: LoopContractId,
    pub source_snapshot_id: SourceOfTruthSnapshotId,
    pub source_snapshot_hash: String,
    pub contract: TaskLoopContractTerms,
}
