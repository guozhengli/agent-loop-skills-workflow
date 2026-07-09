use serde::{Deserialize, Serialize};

use super::ids::{DemandId, ProjectId};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DemandStatus {
    Draft,
    Discovery,
    Frozen,
    Executing,
    Accepted,
    Rejected,
    Backlog,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Demand {
    pub id: DemandId,
    pub project_id: ProjectId,
    pub title: String,
    pub raw_text: String,
    pub status: DemandStatus,
    pub active: bool,
}
