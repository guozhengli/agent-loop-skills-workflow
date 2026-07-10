use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::ids::{DemandId, LoopContractId, ProjectId, SourceOfTruthSnapshotId, TaskId};
use super::source_of_truth::SourceOfTruthSnapshot;
use super::task::InternalTask;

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
    pub has_violation_conditions: bool,
    pub has_retry_policy: bool,
    pub has_human_decision_points: bool,
    pub has_verification_commands: bool,
    pub has_evidence_required: bool,
    pub has_downstream_effects: bool,
    pub has_decision_boundary: bool,
    pub has_execution_budgets: bool,
}

impl ContractReadiness {
    pub fn ready_for_confirmation(&self) -> bool {
        self.has_goal
            && self.has_inputs
            && self.has_allowed_actions
            && self.has_forbidden_actions
            && self.has_success_criteria
            && self.has_stop_conditions
            && self.has_violation_conditions
            && self.has_retry_policy
            && self.has_human_decision_points
            && self.has_verification_commands
            && self.has_evidence_required
            && self.has_downstream_effects
            && self.has_decision_boundary
            && self.has_execution_budgets
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionBoundary {
    pub allows_execution: bool,
    pub autonomous_decisions: Vec<String>,
    pub requires_human: Vec<String>,
    pub forbidden_actions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionBudgets {
    pub max_attempts: i64,
    pub max_wall_clock_seconds: i64,
    pub no_progress_attempts: i64,
    pub command_timeout_seconds: i64,
    pub max_output_bytes: i64,
    pub max_agent_turns: i64,
}

impl Default for ExecutionBudgets {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            max_wall_clock_seconds: 3600,
            no_progress_attempts: 3,
            command_timeout_seconds: 300,
            max_output_bytes: 1_048_576,
            max_agent_turns: 20,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskLoopContractTerms {
    pub loop_type: String,
    pub goal: String,
    pub inputs: Vec<String>,
    pub allowed_actions: Vec<String>,
    pub forbidden_actions: Vec<String>,
    pub success_criteria: Vec<String>,
    pub stop_conditions: Vec<String>,
    pub violation_conditions: Vec<String>,
    pub retry_policy: Value,
    pub human_decision_points: Vec<String>,
    pub verification_commands: Vec<String>,
    pub evidence_required: Vec<String>,
    pub downstream_effects: Vec<String>,
    pub decision_boundary: DecisionBoundary,
    pub budgets: ExecutionBudgets,
}

impl TaskLoopContractTerms {
    pub fn for_task(goal: impl Into<String>, acceptance_criteria: &[String]) -> Self {
        let goal = goal.into();
        let mut success_criteria = acceptance_criteria.to_vec();
        if success_criteria.is_empty() {
            success_criteria.push("The task goal is satisfied and observable".to_string());
        }
        success_criteria.push("Required deterministic verification passes".to_string());
        success_criteria.push("Required evidence and change summary are recorded".to_string());

        Self {
            loop_type: "task_development".to_string(),
            goal,
            inputs: vec![
                "Frozen Source of Truth snapshot and content hash".to_string(),
                "Task context and acceptance criteria".to_string(),
                "Authorized project files inside the task boundary".to_string(),
            ],
            allowed_actions: vec![
                "Read non-sensitive files inside the authorized project root".to_string(),
                "Modify product and test files required by this task".to_string(),
                "Run contract-defined verification commands".to_string(),
                "Repair verification failures inside the confirmed boundary".to_string(),
            ],
            forbidden_actions: vec![
                "Change the frozen Source of Truth or this contract".to_string(),
                "Expand product scope or acceptance criteria".to_string(),
                "Read secrets or expand filesystem/network authority".to_string(),
                "Deploy, publish, or create paid resources".to_string(),
                "Discard unrelated user changes".to_string(),
            ],
            success_criteria,
            stop_conditions: vec![
                "All success criteria and required evidence pass".to_string(),
                "A budget or no-progress threshold is reached".to_string(),
                "The user cancels or pauses the task".to_string(),
            ],
            violation_conditions: vec![
                "An action exceeds the confirmed task or permission boundary".to_string(),
                "Snapshot or task-context bindings become stale".to_string(),
                "A forbidden action is proposed or attempted".to_string(),
            ],
            retry_policy: json!({
                "mode": "bounded_automatic_repair",
                "same_class_failure_limit": 3,
                "require_observable_progress": true
            }),
            human_decision_points: vec![
                "Product behavior or acceptance criteria must change".to_string(),
                "Architecture, persistence, dependency class, or permission must expand"
                    .to_string(),
                "Security, destructive recovery, publication, or deployment is required"
                    .to_string(),
            ],
            verification_commands: vec!["cargo test".to_string()],
            evidence_required: vec![
                "Verification command results".to_string(),
                "Changed-file summary".to_string(),
                "Browser and console evidence when UI is in scope".to_string(),
                "Independent review result".to_string(),
            ],
            downstream_effects: vec![
                "The task may become ready for evidence-backed human acceptance".to_string(),
                "Stable accepted facts may later be proposed for project Source of Truth"
                    .to_string(),
            ],
            decision_boundary: DecisionBoundary {
                allows_execution: true,
                autonomous_decisions: vec![
                    "Routine implementation details within the confirmed architecture".to_string(),
                    "Test organization and bounded bug repair".to_string(),
                    "Implementation order inside this task".to_string(),
                ],
                requires_human: vec![
                    "Scope, product, architecture, permission, or acceptance changes".to_string(),
                    "Repeated failure or uncertainty beyond the configured threshold".to_string(),
                ],
                forbidden_actions: vec![
                    "Self-confirm this contract or declare completion without evidence".to_string(),
                    "Bypass verification, review, or user acceptance gates".to_string(),
                ],
            },
            budgets: ExecutionBudgets::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoopContract {
    pub id: LoopContractId,
    pub project_id: ProjectId,
    pub demand_id: DemandId,
    pub task_id: TaskId,
    pub source_snapshot_id: SourceOfTruthSnapshotId,
    pub source_snapshot_hash: String,
    pub task_context_hash: String,
    pub status: LoopContractStatus,
    pub goal: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoopContractReview {
    pub id: LoopContractId,
    pub task_id: TaskId,
    pub task_title: String,
    pub task_body: String,
    pub status: LoopContractStatus,
    pub source_snapshot_id: SourceOfTruthSnapshotId,
    pub source_snapshot_hash: String,
    pub task_context_hash: String,
    pub terms: TaskLoopContractTerms,
    pub execution_authorized: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewLoopContract {
    pub project_id: ProjectId,
    pub demand_id: DemandId,
    pub task_id: TaskId,
    pub source_snapshot_id: SourceOfTruthSnapshotId,
    pub source_snapshot_hash: String,
    pub task_context_hash: String,
    pub loop_type: String,
    pub goal: String,
    pub inputs: Vec<String>,
    pub allowed_actions: Vec<String>,
    pub forbidden_actions: Vec<String>,
    pub success_criteria: Vec<String>,
    pub stop_conditions: Vec<String>,
    pub violation_conditions: Vec<String>,
    pub retry_policy: Value,
    pub human_decision_points: Vec<String>,
    pub verification_commands: Vec<String>,
    pub evidence_required: Vec<String>,
    pub downstream_effects: Vec<String>,
    pub decision_boundary: DecisionBoundary,
    pub budgets: ExecutionBudgets,
}

impl NewLoopContract {
    pub fn for_task(
        task: &InternalTask,
        snapshot: &SourceOfTruthSnapshot,
        goal: impl Into<String>,
    ) -> Self {
        Self::for_task_with_acceptance(task, snapshot, goal, &[])
    }

    pub fn for_task_with_acceptance(
        task: &InternalTask,
        snapshot: &SourceOfTruthSnapshot,
        goal: impl Into<String>,
        acceptance_criteria: &[String],
    ) -> Self {
        let terms = TaskLoopContractTerms::for_task(goal, acceptance_criteria);
        Self {
            project_id: task.project_id.clone(),
            demand_id: task.demand_id.clone(),
            task_id: task.id.clone(),
            source_snapshot_id: snapshot.id.clone(),
            source_snapshot_hash: snapshot.content_hash.clone(),
            task_context_hash: task.task_context_hash.clone(),
            loop_type: terms.loop_type,
            goal: terms.goal,
            inputs: terms.inputs,
            allowed_actions: terms.allowed_actions,
            forbidden_actions: terms.forbidden_actions,
            success_criteria: terms.success_criteria,
            stop_conditions: terms.stop_conditions,
            violation_conditions: terms.violation_conditions,
            retry_policy: terms.retry_policy,
            human_decision_points: terms.human_decision_points,
            verification_commands: terms.verification_commands,
            evidence_required: terms.evidence_required,
            downstream_effects: terms.downstream_effects,
            decision_boundary: terms.decision_boundary,
            budgets: terms.budgets,
        }
    }
}
