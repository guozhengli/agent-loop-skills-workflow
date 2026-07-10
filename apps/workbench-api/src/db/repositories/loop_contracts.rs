use rusqlite::params;

use crate::db::{Database, DbError};
use crate::domain::ids::{DemandId, LoopContractId, ProjectId, SourceOfTruthSnapshotId, TaskId};
use crate::domain::loop_contract::{LoopContract, LoopContractStatus, NewLoopContract};

use super::text;

#[derive(Clone)]
pub struct LoopContractRepository {
    db: Database,
}

impl LoopContractRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn create_draft(&self, draft: NewLoopContract) -> Result<LoopContract, DbError> {
        let contract = LoopContract {
            id: LoopContractId::generate(),
            project_id: draft.project_id,
            demand_id: draft.demand_id,
            task_id: draft.task_id,
            source_snapshot_id: draft.source_snapshot_id,
            source_snapshot_hash: draft.source_snapshot_hash,
            task_context_hash: draft.task_context_hash,
            status: LoopContractStatus::Draft,
            goal: draft.goal,
        };

        self.db.with_connection(|connection| {
            connection.execute(
                "INSERT INTO loop_contracts
                 (id, project_id, demand_id, task_id, source_snapshot_id,
                  source_snapshot_hash, task_context_hash, version, status, loop_type, goal)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, 'draft', 'task_development', ?8)",
                params![
                    contract.id.as_str(),
                    contract.project_id.as_str(),
                    contract.demand_id.as_str(),
                    contract.task_id.as_str(),
                    contract.source_snapshot_id.as_str(),
                    contract.source_snapshot_hash,
                    contract.task_context_hash,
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
        if status == LoopContractStatus::Confirmed {
            return self.confirm(contract_id);
        }

        let status_text = match status {
            LoopContractStatus::Draft => "draft",
            LoopContractStatus::Confirmed => unreachable!(),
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

    pub fn confirm(&self, contract_id: &LoopContractId) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let exists = transaction.query_row(
                "SELECT EXISTS(SELECT 1 FROM loop_contracts WHERE id = ?1)",
                params![contract_id.as_str()],
                |row| row.get::<_, bool>(0),
            )?;
            if !exists {
                return Err(DbError::NotFound);
            }

            let binding_is_current = transaction.query_row(
                "SELECT EXISTS(
                   SELECT 1
                   FROM loop_contracts c
                   JOIN internal_tasks t ON t.id = c.task_id
                   JOIN source_of_truth_snapshots s ON s.id = c.source_snapshot_id
                   WHERE c.id = ?1
                     AND t.project_id = c.project_id
                     AND t.demand_id = c.demand_id
                     AND t.source_snapshot_id = c.source_snapshot_id
                     AND t.task_context_hash = c.task_context_hash
                     AND s.demand_id = c.demand_id
                     AND s.status = 'current'
                     AND s.content_hash = c.source_snapshot_hash
                 )",
                params![contract_id.as_str()],
                |row| row.get::<_, bool>(0),
            )?;
            if !binding_is_current {
                return Err(DbError::StaleContractBinding);
            }

            transaction.execute(
                "UPDATE loop_contracts
                 SET status = 'confirmed', confirmed_at = CURRENT_TIMESTAMP
                 WHERE id = ?1",
                params![contract_id.as_str()],
            )?;
            transaction.commit()?;
            Ok(())
        })
    }

    pub fn find(&self, contract_id: &LoopContractId) -> Result<Option<LoopContract>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, project_id, demand_id, task_id, source_snapshot_id,
                        source_snapshot_hash, task_context_hash, status, goal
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
                        source_snapshot_id: SourceOfTruthSnapshotId::new(text(
                            row,
                            "source_snapshot_id",
                        )?),
                        source_snapshot_hash: text(row, "source_snapshot_hash")?,
                        task_context_hash: text(row, "task_context_hash")?,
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
