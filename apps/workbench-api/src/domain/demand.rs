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

impl DemandStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Discovering => "discovering",
            Self::ReviewReady => "review_ready",
            Self::Frozen => "frozen",
            Self::Planned => "planned",
            Self::Executing => "executing",
            Self::AwaitingAcceptance => "awaiting_acceptance",
            Self::Accepted => "accepted",
            Self::Rejected => "rejected",
            Self::Backlog => "backlog",
            Self::ChangeRequested => "change_requested",
            Self::Blocked => "blocked",
            Self::Paused => "paused",
            Self::Cancelled => "cancelled",
        }
    }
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
