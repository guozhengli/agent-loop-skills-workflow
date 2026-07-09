use serde::{Deserialize, Serialize};

use super::ids::{LoopContractId, RunId, TaskId};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Queued,
    Running,
    Passed,
    Failed,
    Cancelled,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub id: RunId,
    pub task_id: TaskId,
    pub loop_contract_id: LoopContractId,
    pub adapter_kind: String,
    pub status: RunStatus,
    pub attempt: i64,
}
