use serde::{Deserialize, Serialize};

use super::ids::{DemandId, LoopContractId, ProjectId, StoryId, TaskId};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    NotStarted,
    Ready,
    Running,
    Passed,
    Warning,
    Failed,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InternalTask {
    pub id: TaskId,
    pub project_id: ProjectId,
    pub demand_id: DemandId,
    pub story_id: StoryId,
    pub loop_contract_id: Option<LoopContractId>,
    pub title: String,
    pub body: String,
    pub status: TaskStatus,
}
