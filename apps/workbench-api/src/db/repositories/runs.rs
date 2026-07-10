use rusqlite::{params, OptionalExtension};

use crate::db::{Database, DbError};
use crate::domain::ids::{LoopContractId, RunId, SourceOfTruthSnapshotId, TaskId};
use crate::domain::run::{Run, RunStatus};

#[derive(Clone)]
pub struct RunRepository {
    db: Database,
}

impl RunRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn create(&self, task_id: &TaskId, adapter_kind: &str) -> Result<Run, DbError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let assigned_contract_id = transaction
                .query_row(
                    "SELECT loop_contract_id FROM internal_tasks WHERE id = ?1",
                    params![task_id.as_str()],
                    |row| row.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten()
                .ok_or(DbError::ContractNotConfirmed)?;

            let binding = transaction
                .query_row(
                    "SELECT t.project_id, t.demand_id, t.source_snapshot_id,
                            t.task_context_hash,
                            c.task_id, c.project_id, c.demand_id, c.source_snapshot_id,
                            c.source_snapshot_hash, c.task_context_hash, c.status
                     FROM internal_tasks t
                     JOIN loop_contracts c ON c.id = ?2
                     WHERE t.id = ?1",
                    params![task_id.as_str(), assigned_contract_id],
                    |row| {
                        Ok(ExecutionBinding {
                            task_project_id: row.get(0)?,
                            task_demand_id: row.get(1)?,
                            task_snapshot_id: row.get(2)?,
                            current_task_context_hash: row.get(3)?,
                            contract_task_id: row.get(4)?,
                            contract_project_id: row.get(5)?,
                            contract_demand_id: row.get(6)?,
                            contract_snapshot_id: row.get(7)?,
                            contract_snapshot_hash: row.get(8)?,
                            contract_task_context_hash: row.get(9)?,
                            contract_status: row.get(10)?,
                        })
                    },
                )
                .optional()?
                .ok_or(DbError::ContractNotConfirmed)?;

            if binding.contract_status != "confirmed" {
                return Err(DbError::ContractNotConfirmed);
            }
            let current_snapshot = transaction
                .query_row(
                    "SELECT id, content_hash FROM source_of_truth_snapshots
                     WHERE demand_id = ?1 AND status = 'current'",
                    params![binding.task_demand_id],
                    |row| {
                        Ok(CurrentSnapshotBinding {
                            id: row.get(0)?,
                            content_hash: row.get(1)?,
                        })
                    },
                )
                .optional()?
                .ok_or(DbError::StaleContractBinding)?;
            if binding.contract_task_id != task_id.as_str()
                || binding.task_project_id != binding.contract_project_id
                || binding.task_demand_id != binding.contract_demand_id
                || binding.task_snapshot_id != binding.contract_snapshot_id
                || binding.current_task_context_hash != binding.contract_task_context_hash
                || current_snapshot.id != binding.contract_snapshot_id
                || current_snapshot.content_hash != binding.contract_snapshot_hash
            {
                return Err(DbError::StaleContractBinding);
            }

            let run = Run {
                id: RunId::generate(),
                task_id: task_id.clone(),
                loop_contract_id: LoopContractId::new(assigned_contract_id),
                source_snapshot_id: SourceOfTruthSnapshotId::new(binding.contract_snapshot_id),
                source_snapshot_hash: binding.contract_snapshot_hash,
                task_context_hash: binding.contract_task_context_hash,
                adapter_kind: adapter_kind.to_string(),
                status: RunStatus::Queued,
                attempt: 1,
            };

            transaction.execute(
                "INSERT INTO runs
                 (id, task_id, loop_contract_id, source_snapshot_id,
                  source_snapshot_hash, task_context_hash, adapter_kind, status, attempt)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    run.id.as_str(),
                    run.task_id.as_str(),
                    run.loop_contract_id.as_str(),
                    run.source_snapshot_id.as_str(),
                    run.source_snapshot_hash,
                    run.task_context_hash,
                    run.adapter_kind,
                    "queued",
                    run.attempt
                ],
            )?;
            transaction.commit()?;
            Ok(run)
        })
    }
}

struct ExecutionBinding {
    task_project_id: String,
    task_demand_id: String,
    task_snapshot_id: String,
    current_task_context_hash: String,
    contract_task_id: String,
    contract_project_id: String,
    contract_demand_id: String,
    contract_snapshot_id: String,
    contract_snapshot_hash: String,
    contract_task_context_hash: String,
    contract_status: String,
}

struct CurrentSnapshotBinding {
    id: String,
    content_hash: String,
}
