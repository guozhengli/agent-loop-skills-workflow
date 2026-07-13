use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::domain::acceptance::ReviewerFinding;
use crate::domain::ids::{RunId, SourceOfTruthSnapshotId, TaskId};
use crate::domain::loop_contract::TaskLoopContractTerms;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IterationContext {
    pub run_id: RunId,
    pub task_id: TaskId,
    pub sequence: i64,
    pub project_root: PathBuf,
    pub source_snapshot_id: SourceOfTruthSnapshotId,
    pub source_snapshot_hash: String,
    pub task_context_hash: String,
    pub task_title: String,
    pub task_body: String,
    pub contract: TaskLoopContractTerms,
    pub previous_state_hash: Option<String>,
    pub previous_failure_class: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VerificationContext {
    pub iteration: IterationContext,
    pub authorized_commands: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceOfTruthDocument {
    pub name: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewContext {
    pub iteration: IterationContext,
    pub source_of_truth: Vec<SourceOfTruthDocument>,
    pub prior_unresolved_findings: Vec<ReviewerFinding>,
    pub workspace_state_hash: String,
}
