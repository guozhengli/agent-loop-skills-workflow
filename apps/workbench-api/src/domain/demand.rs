use serde::{Deserialize, Serialize};

use super::ids::{DemandId, ProjectId};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DemandStatus {
    Draft,
    Discovering,
    ReviewReady,
    Frozen,
    Planned,
    Executing,
    AwaitingAcceptance,
    Accepted,
    Rejected,
    Backlog,
    ChangeRequested,
    Blocked,
    Paused,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Demand {
    pub id: DemandId,
    pub project_id: ProjectId,
    pub title: String,
    pub raw_text: String,
    pub status: DemandStatus,
    pub is_current: bool,
}
