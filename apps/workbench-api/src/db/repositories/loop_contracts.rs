use rusqlite::params;

use crate::db::{Database, DbError};
use crate::domain::ids::{DemandId, LoopContractId, ProjectId, TaskId};
use crate::domain::loop_contract::{LoopContract, LoopContractStatus};

use super::text;

#[derive(Clone)]
pub struct LoopContractRepository {
    db: Database,
}

impl LoopContractRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn create_draft(
        &self,
        project_id: &ProjectId,
        demand_id: &DemandId,
        task_id: &TaskId,
        goal: &str,
    ) -> Result<LoopContract, DbError> {
        let contract = LoopContract {
            id: LoopContractId::generate(),
            project_id: project_id.clone(),
            demand_id: demand_id.clone(),
            task_id: task_id.clone(),
            status: LoopContractStatus::Draft,
            goal: goal.to_string(),
        };

        self.db.with_connection(|connection| {
            connection.execute(
                "INSERT INTO loop_contracts
                 (id, project_id, demand_id, task_id, version, status, loop_type, goal)
                 VALUES (?1, ?2, ?3, ?4, 1, ?5, ?6, ?7)",
                params![
                    contract.id.as_str(),
                    contract.project_id.as_str(),
                    contract.demand_id.as_str(),
                    contract.task_id.as_str(),
                    "draft",
                    "task_development",
                    contract.goal
                ],
            )?;
            Ok(())
        })?;

        Ok(contract)
    }

    pub fn set_status(
        &self,
        contract_id: &LoopContractId,
        status: LoopContractStatus,
    ) -> Result<(), DbError> {
        let status_text = match status {
            LoopContractStatus::Draft => "draft",
            LoopContractStatus::Confirmed => "confirmed",
            LoopContractStatus::Rejected => "rejected",
            LoopContractStatus::Superseded => "superseded",
        };

        self.db.with_connection(|connection| {
            connection.execute(
                "UPDATE loop_contracts
                 SET status = ?1,
                     confirmed_at = CASE WHEN ?1 = 'confirmed' THEN CURRENT_TIMESTAMP ELSE confirmed_at END
                 WHERE id = ?2",
                params![status_text, contract_id.as_str()],
            )?;
            Ok(())
        })
    }

    pub fn find(&self, contract_id: &LoopContractId) -> Result<Option<LoopContract>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, project_id, demand_id, task_id, status, goal
                 FROM loop_contracts WHERE id = ?1",
            )?;
            let mut rows = statement.query(params![contract_id.as_str()])?;

            rows.next()?
                .map(|row| {
                    Ok(LoopContract {
                        id: LoopContractId::new(text(row, "id")?),
                        project_id: ProjectId::new(text(row, "project_id")?),
                        demand_id: DemandId::new(text(row, "demand_id")?),
                        task_id: TaskId::new(text(row, "task_id")?),
                        status: parse_status(&text(row, "status")?),
                        goal: text(row, "goal")?,
                    })
                })
                .transpose()
        })
    }
}

fn parse_status(status: &str) -> LoopContractStatus {
    match status {
        "confirmed" => LoopContractStatus::Confirmed,
        "rejected" => LoopContractStatus::Rejected,
        "superseded" => LoopContractStatus::Superseded,
        _ => LoopContractStatus::Draft,
    }
}
