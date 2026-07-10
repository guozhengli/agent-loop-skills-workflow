use rusqlite::{params, OptionalExtension};

use crate::db::{Database, DbError};
use crate::domain::ids::{LoopContractId, RunId, SourceOfTruthSnapshotId, TaskId};
use crate::domain::run::{Run, RunStatus};
use crate::verification::runner::VerificationCommand;

#[derive(Clone)]
pub struct RunRepository {
    db: Database,
}

impl RunRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn create(&self, task_id: &TaskId, adapter_kind: &str) -> Result<Run, DbError> {
        self.create_internal(task_id, adapter_kind, false)
    }

    pub fn start_execution(&self, task_id: &TaskId, adapter_kind: &str) -> Result<Run, DbError> {
        self.create_internal(task_id, adapter_kind, true)
    }

    fn create_internal(
        &self,
        task_id: &TaskId,
        adapter_kind: &str,
        claim_execution: bool,
    ) -> Result<Run, DbError> {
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
                            c.source_snapshot_hash, c.task_context_hash, c.status,
                            c.verification_commands_json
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
                            verification_commands_json: row.get(11)?,
                        })
                    },
                )
                .optional()?
                .ok_or(DbError::ContractNotConfirmed)?;

            if binding.contract_status != "confirmed" {
                return Err(DbError::ContractNotConfirmed);
            }
            let verification_commands: Vec<String> =
                serde_json::from_str(&binding.verification_commands_json)?;
            if verification_commands.is_empty()
                || verification_commands
                    .iter()
                    .any(|command| !VerificationCommand::is_registered(command))
            {
                return Err(DbError::ContractNotReady);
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

            if claim_execution {
                let active_project_run = transaction
                    .query_row(
                        "SELECT r.id FROM runs r
                         JOIN internal_tasks rt ON rt.id = r.task_id
                         WHERE rt.project_id = ?1
                           AND r.status IN ('queued', 'preparing', 'running', 'verifying', 'reviewing')
                         LIMIT 1",
                        params![binding.task_project_id],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()?;
                if active_project_run.is_some() {
                    return Err(DbError::ActiveRunExists);
                }
                let executing_demand = transaction
                    .query_row(
                        "SELECT id FROM demands
                         WHERE project_id = ?1 AND status = 'executing' AND id <> ?2",
                        params![binding.task_project_id, binding.task_demand_id],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()?;
                if executing_demand.is_some() {
                    return Err(DbError::ExecutingDemandExists);
                }
            }
            let attempt = transaction.query_row(
                "SELECT COALESCE(MAX(attempt), 0) + 1 FROM runs WHERE task_id = ?1",
                params![task_id.as_str()],
                |row| row.get::<_, i64>(0),
            )?;
            let status = if claim_execution {
                RunStatus::Running
            } else {
                RunStatus::Queued
            };
            let run = Run {
                id: RunId::generate(),
                task_id: task_id.clone(),
                loop_contract_id: LoopContractId::new(assigned_contract_id),
                source_snapshot_id: SourceOfTruthSnapshotId::new(binding.contract_snapshot_id),
                source_snapshot_hash: binding.contract_snapshot_hash,
                task_context_hash: binding.contract_task_context_hash,
                adapter_kind: adapter_kind.to_string(),
                status,
                attempt,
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
                    run.status.as_str(),
                    run.attempt
                ],
            )?;
            if claim_execution {
                transaction.execute(
                    "UPDATE runs SET started_at = CURRENT_TIMESTAMP WHERE id = ?1",
                    params![run.id.as_str()],
                )?;
                transaction.execute(
                    "UPDATE demands SET status = 'executing', updated_at = CURRENT_TIMESTAMP
                     WHERE id = ?1",
                    params![binding.task_demand_id],
                )?;
                transaction.execute(
                    "UPDATE internal_tasks SET status = 'running', updated_at = CURRENT_TIMESTAMP
                     WHERE id = ?1",
                    params![task_id.as_str()],
                )?;
            }
            transaction.commit()?;
            Ok(run)
        })
    }

    pub fn find(&self, run_id: &RunId) -> Result<Option<Run>, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT id, task_id, loop_contract_id, source_snapshot_id,
                            source_snapshot_hash, task_context_hash, adapter_kind, status, attempt
                     FROM runs WHERE id = ?1",
                    params![run_id.as_str()],
                    map_run,
                )
                .optional()
                .map_err(DbError::from)
        })
    }

    pub fn active_for_task(&self, task_id: &TaskId) -> Result<Option<Run>, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT id, task_id, loop_contract_id, source_snapshot_id,
                            source_snapshot_hash, task_context_hash, adapter_kind, status, attempt
                     FROM runs
                     WHERE task_id = ?1
                       AND status IN ('queued', 'preparing', 'running', 'verifying', 'reviewing')
                     ORDER BY attempt DESC LIMIT 1",
                    params![task_id.as_str()],
                    map_run,
                )
                .optional()
                .map_err(DbError::from)
        })
    }
}

fn map_run(row: &rusqlite::Row<'_>) -> rusqlite::Result<Run> {
    Ok(Run {
        id: RunId::new(row.get::<_, String>("id")?),
        task_id: TaskId::new(row.get::<_, String>("task_id")?),
        loop_contract_id: LoopContractId::new(row.get::<_, String>("loop_contract_id")?),
        source_snapshot_id: SourceOfTruthSnapshotId::new(
            row.get::<_, String>("source_snapshot_id")?,
        ),
        source_snapshot_hash: row.get("source_snapshot_hash")?,
        task_context_hash: row.get("task_context_hash")?,
        adapter_kind: row.get("adapter_kind")?,
        status: parse_status(&row.get::<_, String>("status")?),
        attempt: row.get("attempt")?,
    })
}

fn parse_status(status: &str) -> RunStatus {
    match status {
        "preparing" => RunStatus::Preparing,
        "running" => RunStatus::Running,
        "verifying" => RunStatus::Verifying,
        "reviewing" => RunStatus::Reviewing,
        "passed" => RunStatus::Passed,
        "failed" => RunStatus::Failed,
        "cancelled" => RunStatus::Cancelled,
        "blocked" => RunStatus::Blocked,
        "policy_violation" => RunStatus::PolicyViolation,
        _ => RunStatus::Queued,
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
    verification_commands_json: String,
}

struct CurrentSnapshotBinding {
    id: String,
    content_hash: String,
}
