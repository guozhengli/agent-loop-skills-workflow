use serde::{Deserialize, Serialize};

use super::ids::{DemandId, LoopContractId, ProjectId, SourceOfTruthSnapshotId, StoryId, TaskId};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    NotStarted,
    Ready,
    Running,
    Verifying,
    ChangeRequested,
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
    pub source_snapshot_id: SourceOfTruthSnapshotId,
    pub loop_contract_id: Option<LoopContractId>,
    pub task_context_hash: String,
    pub title: String,
    pub body: String,
    pub status: TaskStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewInternalTask {
    pub project_id: ProjectId,
    pub demand_id: DemandId,
    pub story_id: StoryId,
    pub source_snapshot_id: SourceOfTruthSnapshotId,
    pub task_context_hash: String,
    pub title: String,
    pub body: String,
}

impl NewInternalTask {
    pub fn new(
        project_id: &ProjectId,
        demand_id: &DemandId,
        story_id: &StoryId,
        source_snapshot_id: &SourceOfTruthSnapshotId,
        task_context_hash: impl Into<String>,
        title: impl Into<String>,
        body: impl Into<String>,
    ) -> Self {
        Self {
            project_id: project_id.clone(),
            demand_id: demand_id.clone(),
            story_id: story_id.clone(),
            source_snapshot_id: source_snapshot_id.clone(),
            task_context_hash: task_context_hash.into(),
            title: title.into(),
            body: body.into(),
        }
    }
}

impl TaskStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::NotStarted => "not_started",
            Self::Ready => "ready",
            Self::Running => "running",
            Self::Verifying => "verifying",
            Self::ChangeRequested => "change_requested",
            Self::Passed => "passed",
            Self::Warning => "warning",
            Self::Failed => "failed",
            Self::Blocked => "blocked",
        }
    }
}
