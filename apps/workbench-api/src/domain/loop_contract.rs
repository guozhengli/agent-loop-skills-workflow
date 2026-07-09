use serde::{Deserialize, Serialize};

use super::ids::{DemandId, LoopContractId, ProjectId, TaskId};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoopContractStatus {
    Draft,
    Confirmed,
    Rejected,
    Superseded,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContractReadiness {
    pub has_goal: bool,
    pub has_inputs: bool,
    pub has_allowed_actions: bool,
    pub has_forbidden_actions: bool,
    pub has_success_criteria: bool,
    pub has_stop_conditions: bool,
    pub has_evidence_required: bool,
}

impl ContractReadiness {
    pub fn ready_for_confirmation(&self) -> bool {
        self.has_goal
            && self.has_inputs
            && self.has_allowed_actions
            && self.has_forbidden_actions
            && self.has_success_criteria
            && self.has_stop_conditions
            && self.has_evidence_required
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionBoundary {
    pub allows_execution: bool,
    pub autonomous_decisions: Vec<String>,
    pub requires_human: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoopContract {
    pub id: LoopContractId,
    pub project_id: ProjectId,
    pub demand_id: DemandId,
    pub task_id: TaskId,
    pub status: LoopContractStatus,
    pub goal: String,
}
