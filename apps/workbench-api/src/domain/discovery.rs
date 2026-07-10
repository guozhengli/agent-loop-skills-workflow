use serde::{Deserialize, Serialize};

use super::ids::{DemandId, DiscoverySessionId, PolicyAcknowledgementId, ProjectId};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoverySession {
    pub id: DiscoverySessionId,
    pub project_id: ProjectId,
    pub demand_id: DemandId,
    pub policy_id: String,
    pub policy_version: String,
    pub policy_hash: String,
    pub acknowledgement_id: PolicyAcknowledgementId,
    pub status: DiscoverySessionStatus,
    pub no_progress_count: i64,
}
