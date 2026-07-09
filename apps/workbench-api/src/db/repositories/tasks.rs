use rusqlite::params;

use crate::db::{Database, DbError};
use crate::domain::ids::{DemandId, LoopContractId, ProjectId, StoryId, TaskId};
use crate::domain::task::{InternalTask, TaskStatus};

use super::text;

#[derive(Clone)]
pub struct InternalTaskRepository {
    db: Database,
}

impl InternalTaskRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn create(
        &self,
        project_id: &ProjectId,
        demand_id: &DemandId,
        story_id: &StoryId,
        title: &str,
        body: &str,
    ) -> Result<InternalTask, DbError> {
        let task = InternalTask {
            id: TaskId::generate(),
            project_id: project_id.clone(),
            demand_id: demand_id.clone(),
            story_id: story_id.clone(),
            loop_contract_id: None,
            title: title.to_string(),
            body: body.to_string(),
            status: TaskStatus::NotStarted,
        };

        self.db.with_connection(|connection| {
            connection.execute(
                "INSERT INTO internal_tasks
                 (id, project_id, demand_id, story_id, title, body, status)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    task.id.as_str(),
                    task.project_id.as_str(),
                    task.demand_id.as_str(),
                    task.story_id.as_str(),
                    task.title,
                    task.body,
                    "not_started"
                ],
            )?;
            Ok(())
        })?;

        Ok(task)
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

    pub fn find(&self, task_id: &TaskId) -> Result<Option<InternalTask>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, project_id, demand_id, story_id, loop_contract_id, title, body, status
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
                        loop_contract_id: contract_id.map(LoopContractId::new),
                        title: text(row, "title")?,
                        body: text(row, "body")?,
                        status: TaskStatus::NotStarted,
                    })
                })
                .transpose()
        })
    }
}
