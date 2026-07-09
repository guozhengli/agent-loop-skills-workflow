use rusqlite::params;

use crate::db::{Database, DbError};
use crate::domain::demand::{Demand, DemandStatus};
use crate::domain::ids::{DemandId, ProjectId};

use super::text;

#[derive(Clone)]
pub struct DemandRepository {
    db: Database,
}

impl DemandRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn create_active(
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
            status: DemandStatus::Discovery,
            active: true,
        };

        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            transaction.execute(
                "UPDATE demands SET active = 0, updated_at = CURRENT_TIMESTAMP WHERE project_id = ?1",
                params![project_id.as_str()],
            )?;
            transaction.execute(
                "INSERT INTO demands (id, project_id, title, raw_text, status, active)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1)",
                params![
                    demand.id.as_str(),
                    demand.project_id.as_str(),
                    demand.title,
                    demand.raw_text,
                    "discovery"
                ],
            )?;
            transaction.commit()?;
            Ok(())
        })?;

        Ok(demand)
    }

    pub fn active_for_project(&self, project_id: &ProjectId) -> Result<Option<Demand>, DbError> {
        self.find_by_query(
            "SELECT id, project_id, title, raw_text, status, active
             FROM demands WHERE project_id = ?1 AND active = 1",
            project_id.as_str(),
        )
    }

    pub fn find(&self, demand_id: &DemandId) -> Result<Option<Demand>, DbError> {
        self.find_by_query(
            "SELECT id, project_id, title, raw_text, status, active
             FROM demands WHERE id = ?1",
            demand_id.as_str(),
        )
    }

    fn find_by_query(&self, query: &str, value: &str) -> Result<Option<Demand>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(query)?;
            let mut rows = statement.query(params![value])?;

            rows.next()?
                .map(|row| {
                    Ok(Demand {
                        id: DemandId::new(text(row, "id")?),
                        project_id: ProjectId::new(text(row, "project_id")?),
                        title: text(row, "title")?,
                        raw_text: text(row, "raw_text")?,
                        status: DemandStatus::Discovery,
                        active: row.get::<_, i64>("active")? == 1,
                    })
                })
                .transpose()
        })
    }
}
