use rusqlite::{params, Transaction};

use crate::db::{Database, DbError};
use crate::domain::ids::{
    DemandId, LoopContractId, ProjectId, SourceOfTruthSnapshotId, StoryId, TaskId,
};
use crate::domain::task::{InternalTask, NewInternalTask, TaskStatus};

use super::text;

#[derive(Clone)]
pub struct InternalTaskRepository {
    db: Database,
}

impl InternalTaskRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn create(&self, draft: NewInternalTask) -> Result<InternalTask, DbError> {
        let task = InternalTask {
            id: TaskId::generate(),
            project_id: draft.project_id,
            demand_id: draft.demand_id,
            story_id: draft.story_id,
            source_snapshot_id: draft.source_snapshot_id,
            loop_contract_id: None,
            task_context_hash: draft.task_context_hash,
            title: draft.title,
            body: draft.body,
            status: TaskStatus::NotStarted,
        };

        self.db.with_connection(|connection| {
            connection.execute(
                "INSERT INTO internal_tasks
                 (id, project_id, demand_id, story_id, source_snapshot_id,
                  task_context_hash, title, body, status)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    task.id.as_str(),
                    task.project_id.as_str(),
                    task.demand_id.as_str(),
                    task.story_id.as_str(),
                    task.source_snapshot_id.as_str(),
                    task.task_context_hash,
                    task.title,
                    task.body,
                    "not_started"
                ],
            )?;
            Ok(())
        })?;

        Ok(task)
    }

    pub fn update_context_hash(&self, task_id: &TaskId, hash: &str) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            let changed = connection.execute(
                "UPDATE internal_tasks
                 SET task_context_hash = ?1, updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?2",
                params![hash, task_id.as_str()],
            )?;
            if changed == 0 {
                return Err(DbError::NotFound);
            }
            Ok(())
        })
    }

    pub fn assign_contract(
        &self,
        task_id: &TaskId,
        contract_id: &LoopContractId,
    ) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            connection.execute(
                "UPDATE internal_tasks SET loop_contract_id = ?1 WHERE id = ?2",
                params![contract_id.as_str(), task_id.as_str()],
            )?;
            Ok(())
        })
    }

    pub fn set_status(&self, task_id: &TaskId, status: TaskStatus) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            let changed = connection.execute(
                "UPDATE internal_tasks SET status = ?1, updated_at = CURRENT_TIMESTAMP WHERE id = ?2",
                params![status.as_str(), task_id.as_str()],
            )?;
            if changed == 0 {
                return Err(DbError::NotFound);
            }
            Ok(())
        })
    }

    pub fn transition(
        &self,
        task_id: &TaskId,
        expected: TaskStatus,
        next: TaskStatus,
    ) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            Self::transition_in_transaction(&transaction, task_id, expected, next)?;
            transaction.commit()?;
            Ok(())
        })
    }

    pub(crate) fn transition_in_transaction(
        transaction: &Transaction<'_>,
        task_id: &TaskId,
        expected: TaskStatus,
        next: TaskStatus,
    ) -> Result<(), DbError> {
        if !is_allowed_transition(&expected, &next) {
            return Err(DbError::InvalidStateTransition);
        }
        let changed = transaction.execute(
            "UPDATE internal_tasks
             SET status = ?1, updated_at = CURRENT_TIMESTAMP
             WHERE id = ?2 AND status = ?3",
            params![next.as_str(), task_id.as_str(), expected.as_str()],
        )?;
        if changed != 1 {
            return Err(DbError::InvalidStateTransition);
        }
        Ok(())
    }

    pub fn find(&self, task_id: &TaskId) -> Result<Option<InternalTask>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, project_id, demand_id, story_id, source_snapshot_id,
                        loop_contract_id, task_context_hash, title, body, status
                 FROM internal_tasks WHERE id = ?1",
            )?;
            let mut rows = statement.query(params![task_id.as_str()])?;

            rows.next()?
                .map(|row| {
                    let contract_id: Option<String> = row.get("loop_contract_id")?;
                    Ok(InternalTask {
                        id: TaskId::new(text(row, "id")?),
                        project_id: ProjectId::new(text(row, "project_id")?),
                        demand_id: DemandId::new(text(row, "demand_id")?),
                        story_id: StoryId::new(text(row, "story_id")?),
                        source_snapshot_id: SourceOfTruthSnapshotId::new(text(
                            row,
                            "source_snapshot_id",
                        )?),
                        loop_contract_id: contract_id.map(LoopContractId::new),
                        task_context_hash: text(row, "task_context_hash")?,
                        title: text(row, "title")?,
                        body: text(row, "body")?,
                        status: parse_status(&text(row, "status")?)?,
                    })
                })
                .transpose()
        })
    }
}

fn is_allowed_transition(expected: &TaskStatus, next: &TaskStatus) -> bool {
    matches!(
        (expected.as_str(), next.as_str()),
        ("ready", "running")
            | ("running", "verifying")
            | ("verifying", "passed")
            | ("running", "failed" | "blocked")
            | ("verifying", "failed" | "blocked")
            | ("passed", "change_requested")
    )
}

fn parse_status(status: &str) -> Result<TaskStatus, DbError> {
    Ok(match status {
        "not_started" => TaskStatus::NotStarted,
        "ready" => TaskStatus::Ready,
        "running" => TaskStatus::Running,
        "verifying" => TaskStatus::Verifying,
        "change_requested" => TaskStatus::ChangeRequested,
        "passed" => TaskStatus::Passed,
        "warning" => TaskStatus::Warning,
        "failed" => TaskStatus::Failed,
        "blocked" => TaskStatus::Blocked,
        _ => {
            return Err(DbError::InvalidPersistedState {
                entity: "task",
                status: status.to_string(),
            })
        }
    })
}
