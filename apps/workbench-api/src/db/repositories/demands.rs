use rusqlite::{params, OptionalExtension, Transaction};

use crate::db::{Database, DbError};
use crate::domain::demand::{Demand, DemandStatus};
use crate::domain::ids::{DemandId, ProjectId};
use crate::domain::project::{Project, ProjectStatus};

use std::path::PathBuf;

use super::text;

#[derive(Clone)]
pub struct DemandRepository {
    db: Database,
}

impl DemandRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn create(
        &self,
        project_id: &ProjectId,
        title: &str,
        raw_text: &str,
    ) -> Result<Demand, DbError> {
        let demand = Demand {
            id: DemandId::generate(),
            project_id: project_id.clone(),
            title: title.to_string(),
            raw_text: raw_text.to_string(),
            status: DemandStatus::Draft,
            is_current: false,
        };

        self.db.with_connection(|connection| {
            connection.execute(
                "INSERT INTO demands (id, project_id, title, raw_text, status, is_current)
                 VALUES (?1, ?2, ?3, ?4, 'draft', 0)",
                params![
                    demand.id.as_str(),
                    demand.project_id.as_str(),
                    demand.title,
                    demand.raw_text
                ],
            )?;
            Ok(())
        })?;

        Ok(demand)
    }

    pub fn list_for_project(&self, project_id: &ProjectId) -> Result<Vec<Demand>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, project_id, title, raw_text, status, is_current
                 FROM demands WHERE project_id = ?1 ORDER BY created_at, rowid",
            )?;
            let mut rows = statement.query(params![project_id.as_str()])?;
            let mut demands = Vec::new();
            while let Some(row) = rows.next()? {
                demands.push(map_demand(row)?);
            }
            Ok(demands)
        })
    }

    pub fn start_execution(&self, demand_id: &DemandId) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            let project_id: String = connection
                .query_row(
                    "SELECT project_id FROM demands WHERE id = ?1",
                    params![demand_id.as_str()],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or(DbError::NotFound)?;

            let existing: Option<String> = connection
                .query_row(
                    "SELECT id FROM demands WHERE project_id = ?1 AND status = 'executing' AND id <> ?2",
                    params![project_id, demand_id.as_str()],
                    |row| row.get(0),
                )
                .optional()?;

            if existing.is_some() {
                return Err(DbError::ExecutingDemandExists);
            }

            connection.execute(
                "UPDATE demands SET status = 'executing', updated_at = CURRENT_TIMESTAMP WHERE id = ?1",
                params![demand_id.as_str()],
            )?;
            Ok(())
        })
    }

    pub fn set_status(&self, demand_id: &DemandId, status: DemandStatus) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            let changed = connection.execute(
                "UPDATE demands
                 SET status = ?1, updated_at = CURRENT_TIMESTAMP WHERE id = ?2",
                params![status.as_str(), demand_id.as_str()],
            )?;
            if changed == 0 {
                return Err(DbError::NotFound);
            }
            Ok(())
        })
    }

    pub fn transition(
        &self,
        demand_id: &DemandId,
        expected: DemandStatus,
        next: DemandStatus,
    ) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            Self::transition_in_transaction(&transaction, demand_id, expected, next)?;
            transaction.commit()?;
            Ok(())
        })
    }

    pub(crate) fn transition_in_transaction(
        transaction: &Transaction<'_>,
        demand_id: &DemandId,
        expected: DemandStatus,
        next: DemandStatus,
    ) -> Result<(), DbError> {
        if !is_allowed_transition(&expected, &next) {
            return Err(DbError::InvalidStateTransition);
        }
        let changed = transaction.execute(
            "UPDATE demands
             SET status = ?1, updated_at = CURRENT_TIMESTAMP
             WHERE id = ?2 AND status = ?3",
            params![next.as_str(), demand_id.as_str(), expected.as_str()],
        )?;
        if changed != 1 {
            return Err(DbError::InvalidStateTransition);
        }
        Ok(())
    }

    pub fn set_current(&self, project_id: &ProjectId, demand_id: &DemandId) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            transaction.execute(
                "UPDATE demands SET is_current = 0 WHERE project_id = ?1",
                params![project_id.as_str()],
            )?;
            let updated = transaction.execute(
                "UPDATE demands SET is_current = 1, updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?1 AND project_id = ?2",
                params![demand_id.as_str(), project_id.as_str()],
            )?;
            if updated != 1 {
                return Err(DbError::NotFound);
            }
            transaction.commit()?;
            Ok(())
        })
    }

    pub fn current_for_project(&self, project_id: &ProjectId) -> Result<Option<Demand>, DbError> {
        self.find_for_project_state(project_id, "is_current = 1")
    }

    pub fn executing_for_project(&self, project_id: &ProjectId) -> Result<Option<Demand>, DbError> {
        self.find_for_project_state(project_id, "status = 'executing'")
    }

    pub fn find(&self, demand_id: &DemandId) -> Result<Option<Demand>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, project_id, title, raw_text, status, is_current
                     FROM demands WHERE id = ?1",
            )?;
            let mut rows = statement.query(params![demand_id.as_str()])?;
            rows.next()?.map(map_demand).transpose()
        })
    }

    pub fn project_for_demand(&self, demand_id: &DemandId) -> Result<Option<Project>, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT p.id, p.name, p.root_path, p.ai_dev_path
                     FROM projects p JOIN demands d ON d.project_id = p.id
                     WHERE d.id = ?1",
                    params![demand_id.as_str()],
                    |row| {
                        Ok(Project {
                            id: ProjectId::new(row.get::<_, String>("id")?),
                            name: row.get("name")?,
                            root_path: PathBuf::from(row.get::<_, String>("root_path")?),
                            ai_dev_path: PathBuf::from(row.get::<_, String>("ai_dev_path")?),
                            status: ProjectStatus::Active,
                        })
                    },
                )
                .optional()
                .map_err(DbError::from)
        })
    }

    fn find_for_project_state(
        &self,
        project_id: &ProjectId,
        predicate: &str,
    ) -> Result<Option<Demand>, DbError> {
        self.db.with_connection(|connection| {
            let query = format!(
                "SELECT id, project_id, title, raw_text, status, is_current
                 FROM demands WHERE project_id = ?1 AND {predicate}"
            );
            let mut statement = connection.prepare(&query)?;
            let mut rows = statement.query(params![project_id.as_str()])?;
            rows.next()?.map(map_demand).transpose()
        })
    }
}

fn is_allowed_transition(expected: &DemandStatus, next: &DemandStatus) -> bool {
    matches!(
        (expected.as_str(), next.as_str()),
        ("planned", "executing")
            | ("executing", "awaiting_acceptance")
            | ("awaiting_acceptance", "accepted" | "change_requested")
            | ("executing", "blocked")
    )
}

fn map_demand(row: &rusqlite::Row<'_>) -> Result<Demand, DbError> {
    Ok(Demand {
        id: DemandId::new(text(row, "id")?),
        project_id: ProjectId::new(text(row, "project_id")?),
        title: text(row, "title")?,
        raw_text: text(row, "raw_text")?,
        status: parse_status(&text(row, "status")?)?,
        is_current: row.get::<_, i64>("is_current")? == 1,
    })
}

fn parse_status(status: &str) -> Result<DemandStatus, DbError> {
    Ok(match status {
        "draft" => DemandStatus::Draft,
        "discovering" => DemandStatus::Discovering,
        "review_ready" => DemandStatus::ReviewReady,
        "frozen" => DemandStatus::Frozen,
        "planned" => DemandStatus::Planned,
        "executing" => DemandStatus::Executing,
        "awaiting_acceptance" => DemandStatus::AwaitingAcceptance,
        "accepted" => DemandStatus::Accepted,
        "rejected" => DemandStatus::Rejected,
        "backlog" => DemandStatus::Backlog,
        "change_requested" => DemandStatus::ChangeRequested,
        "blocked" => DemandStatus::Blocked,
        "paused" => DemandStatus::Paused,
        "cancelled" => DemandStatus::Cancelled,
        _ => {
            return Err(DbError::InvalidPersistedState {
                entity: "demand",
                status: status.to_string(),
            })
        }
    })
}
