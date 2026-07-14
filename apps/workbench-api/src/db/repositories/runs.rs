use rusqlite::{params, ErrorCode, OptionalExtension, Transaction, TransactionBehavior};
use serde_json::json;

use crate::db::{Database, DbError};
use crate::domain::demand::DemandStatus;
use crate::domain::ids::{DemandId, LoopContractId, RunId, SourceOfTruthSnapshotId, TaskId};
use crate::domain::run::{Run, RunStatus};
use crate::domain::task::TaskStatus;
use crate::verification::runner::VerificationCommand;

use super::{DemandRepository, InternalTaskRepository, RunEventRepository};

#[derive(Clone)]
pub struct RunRepository {
    db: Database,
}

impl RunRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn create(&self, task_id: &TaskId, adapter_kind: &str) -> Result<Run, DbError> {
        self.prepare_execution(task_id, adapter_kind)
    }

    pub fn start_execution(&self, task_id: &TaskId, adapter_kind: &str) -> Result<Run, DbError> {
        self.prepare_execution(task_id, adapter_kind)
    }

    pub fn prepare_execution(&self, task_id: &TaskId, adapter_kind: &str) -> Result<Run, DbError> {
        self.db.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)
                    .map_err(map_execution_slot_error)?;
            let (binding, assigned_contract_id) = execution_binding(&transaction, task_id)?;
            validate_execution_binding(&transaction, task_id, &binding)?;
            ensure_execution_slot(&transaction, &binding)?;

            let attempt = next_attempt(&transaction, task_id)?;
            let mut run = new_run(
                task_id,
                adapter_kind,
                assigned_contract_id,
                binding,
                attempt,
            );
            insert_run(&transaction, &run)?;
            transition_in_transaction(
                &transaction,
                &run.id,
                RunStatus::Queued,
                RunStatus::Preparing,
            )?;
            InternalTaskRepository::transition_in_transaction(
                &transaction,
                task_id,
                TaskStatus::Ready,
                TaskStatus::Running,
            )?;
            DemandRepository::transition_in_transaction(
                &transaction,
                &DemandId::new(run_demand_id(&transaction, &run.id)?),
                DemandStatus::Planned,
                DemandStatus::Executing,
            )?;
            RunEventRepository::new(self.db.clone()).append_in_transaction(
                &transaction,
                &run.id,
                "run_prepared",
                &json!({ "task_id": task_id.as_str(), "attempt": run.attempt }),
            )?;
            transaction.commit()?;
            run.status = RunStatus::Preparing;
            Ok(run)
        })
    }

    pub fn transition(
        &self,
        run_id: &RunId,
        expected: RunStatus,
        next: RunStatus,
    ) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            transition_in_transaction(&transaction, run_id, expected, next)?;
            transaction.commit()?;
            Ok(())
        })
    }

    pub(crate) fn transition_in_transaction(
        transaction: &Transaction<'_>,
        run_id: &RunId,
        expected: RunStatus,
        next: RunStatus,
    ) -> Result<(), DbError> {
        transition_in_transaction(transaction, run_id, expected, next)
    }

    pub(crate) fn rewind_review_for_next_iteration_in_transaction(
        transaction: &Transaction<'_>,
        iteration_id: &str,
        run_id: &RunId,
        task_id: &TaskId,
    ) -> Result<(), DbError> {
        let disposition_allows_rewind = transaction.query_row(
            "SELECT EXISTS(
               SELECT 1
               FROM coordinator_dispositions cd
               JOIN run_iterations i ON i.id = cd.iteration_id
               JOIN runs r ON r.id = i.run_id
               WHERE cd.iteration_id = ?1
                 AND i.run_id = ?2
                 AND r.task_id = ?3
                 AND cd.disposition IN ('retry', 'continue')
             )",
            params![iteration_id, run_id.as_str(), task_id.as_str()],
            |row| row.get::<_, bool>(0),
        )?;
        if !disposition_allows_rewind {
            return Err(DbError::InvalidStateTransition);
        }
        let run_changed = transaction.execute(
            "UPDATE runs
             SET status = 'running', finished_at = NULL
             WHERE id = ?1 AND task_id = ?2 AND status = 'reviewing'",
            params![run_id.as_str(), task_id.as_str()],
        )?;
        let task_changed = transaction.execute(
            "UPDATE internal_tasks
             SET status = 'running', updated_at = CURRENT_TIMESTAMP
             WHERE id = ?1 AND status = 'verifying'",
            params![task_id.as_str()],
        )?;
        if run_changed != 1 || task_changed != 1 {
            return Err(DbError::InvalidStateTransition);
        }
        Ok(())
    }

    pub(crate) fn recover_blocked_task_for_user_resolution_in_transaction(
        transaction: &Transaction<'_>,
        task_id: &TaskId,
    ) -> Result<(), DbError> {
        let (binding, _) = execution_binding(transaction, task_id)?;
        validate_execution_binding(transaction, task_id, &binding)?;
        let task_changed = transaction.execute(
            "UPDATE internal_tasks
             SET status = 'ready', updated_at = CURRENT_TIMESTAMP
             WHERE id = ?1 AND status = 'blocked'",
            params![task_id.as_str()],
        )?;
        let demand_changed = transaction.execute(
            "UPDATE demands
             SET status = 'planned', updated_at = CURRENT_TIMESTAMP
             WHERE id = ?1 AND status = 'blocked'",
            params![binding.task_demand_id],
        )?;
        if task_changed != 1 || demand_changed != 1 {
            return Err(DbError::InvalidStateTransition);
        }
        Ok(())
    }

    pub fn request_cancellation(&self, run_id: &RunId) -> Result<Run, DbError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let first_request = transaction.execute(
                "UPDATE runs
                 SET cancellation_requested_at = CURRENT_TIMESTAMP
                 WHERE id = ?1 AND cancellation_requested_at IS NULL
                   AND status IN ('queued', 'preparing', 'running', 'verifying', 'reviewing')",
                params![run_id.as_str()],
            )?;
            if first_request == 1 {
                RunEventRepository::new(self.db.clone()).append_in_transaction(
                    &transaction,
                    run_id,
                    "run_cancellation_requested",
                    &json!({}),
                )?;
            }
            let run = transaction
                .prepare(
                    "SELECT id, task_id, loop_contract_id, source_snapshot_id,
                            source_snapshot_hash, task_context_hash, adapter_kind, status, attempt
                     FROM runs WHERE id = ?1",
                )?
                .query(params![run_id.as_str()])?
                .next()?
                .map(map_run)
                .transpose()?
                .ok_or(DbError::NotFound)?;
            transaction.commit()?;
            Ok(run)
        })
    }

    pub fn find(&self, run_id: &RunId) -> Result<Option<Run>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, task_id, loop_contract_id, source_snapshot_id,
                            source_snapshot_hash, task_context_hash, adapter_kind, status, attempt
                     FROM runs WHERE id = ?1",
            )?;
            let mut rows = statement.query(params![run_id.as_str()])?;
            rows.next()?.map(map_run).transpose()
        })
    }

    pub fn active_for_task(&self, task_id: &TaskId) -> Result<Option<Run>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, task_id, loop_contract_id, source_snapshot_id,
                            source_snapshot_hash, task_context_hash, adapter_kind, status, attempt
                     FROM runs
                     WHERE task_id = ?1
                       AND status IN ('queued', 'preparing', 'running', 'verifying', 'reviewing')
                     ORDER BY attempt DESC LIMIT 1",
            )?;
            let mut rows = statement.query(params![task_id.as_str()])?;
            rows.next()?.map(map_run).transpose()
        })
    }

    pub fn list_active(&self) -> Result<Vec<Run>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, task_id, loop_contract_id, source_snapshot_id,
                        source_snapshot_hash, task_context_hash, adapter_kind, status, attempt
                 FROM runs
                 WHERE status IN ('queued', 'preparing', 'running', 'verifying', 'reviewing')
                 ORDER BY rowid",
            )?;
            let mut rows = statement.query([])?;
            let mut runs = Vec::new();
            while let Some(row) = rows.next()? {
                runs.push(map_run(row)?);
            }
            Ok(runs)
        })
    }
}

fn map_execution_slot_error(error: rusqlite::Error) -> DbError {
    match error.sqlite_error_code() {
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => DbError::ExecutionSlotBusy,
        _ => DbError::Sqlite(error),
    }
}

fn execution_binding(
    transaction: &Transaction<'_>,
    task_id: &TaskId,
) -> Result<(ExecutionBinding, String), DbError> {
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
    Ok((binding, assigned_contract_id))
}

fn validate_execution_binding(
    transaction: &Transaction<'_>,
    task_id: &TaskId,
    binding: &ExecutionBinding,
) -> Result<(), DbError> {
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
    Ok(())
}

fn ensure_execution_slot(
    transaction: &Transaction<'_>,
    binding: &ExecutionBinding,
) -> Result<(), DbError> {
    let active_change_intake = transaction.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM change_intake_sessions
           WHERE demand_id = ?1 AND status IN (
             'created', 'clarifying', 'assessing', 'awaiting_route_confirmation',
             'materializing', 'materialization_failed', 'blocked', 'paused'
           )
         )",
        params![binding.task_demand_id],
        |row| row.get::<_, bool>(0),
    )?;
    if active_change_intake {
        return Err(DbError::ActiveChangeIntakeExists);
    }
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
    Ok(())
}

fn next_attempt(transaction: &Transaction<'_>, task_id: &TaskId) -> Result<i64, DbError> {
    Ok(transaction.query_row(
        "SELECT COALESCE(MAX(attempt), 0) + 1 FROM runs WHERE task_id = ?1",
        params![task_id.as_str()],
        |row| row.get(0),
    )?)
}

fn new_run(
    task_id: &TaskId,
    adapter_kind: &str,
    assigned_contract_id: String,
    binding: ExecutionBinding,
    attempt: i64,
) -> Run {
    Run {
        id: RunId::generate(),
        task_id: task_id.clone(),
        loop_contract_id: LoopContractId::new(assigned_contract_id),
        source_snapshot_id: SourceOfTruthSnapshotId::new(binding.contract_snapshot_id),
        source_snapshot_hash: binding.contract_snapshot_hash,
        task_context_hash: binding.contract_task_context_hash,
        adapter_kind: adapter_kind.to_string(),
        status: RunStatus::Queued,
        attempt,
    }
}

fn insert_run(transaction: &Transaction<'_>, run: &Run) -> Result<(), DbError> {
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
    Ok(())
}

fn run_demand_id(transaction: &Transaction<'_>, run_id: &RunId) -> Result<String, DbError> {
    Ok(transaction.query_row(
        "SELECT t.demand_id FROM runs r JOIN internal_tasks t ON t.id = r.task_id WHERE r.id = ?1",
        params![run_id.as_str()],
        |row| row.get(0),
    )?)
}

pub(crate) fn transition_in_transaction(
    transaction: &Transaction<'_>,
    run_id: &RunId,
    expected: RunStatus,
    next: RunStatus,
) -> Result<(), DbError> {
    if !is_allowed_transition(&expected, &next) {
        return Err(DbError::InvalidStateTransition);
    }
    let terminal = is_terminal(&next);
    let changed = transaction.execute(
        "UPDATE runs
         SET status = ?1,
             started_at = CASE WHEN ?1 = 'running' AND started_at IS NULL THEN CURRENT_TIMESTAMP ELSE started_at END,
             finished_at = CASE WHEN ?4 THEN CURRENT_TIMESTAMP ELSE finished_at END
         WHERE id = ?2 AND status = ?3",
        params![next.as_str(), run_id.as_str(), expected.as_str(), terminal],
    )?;
    if changed != 1 {
        return Err(DbError::InvalidStateTransition);
    }
    Ok(())
}

fn is_allowed_transition(expected: &RunStatus, next: &RunStatus) -> bool {
    matches!(
        (expected.as_str(), next.as_str()),
        ("queued", "preparing")
            | ("preparing", "running")
            | ("running", "verifying")
            | ("verifying", "reviewing")
            | ("reviewing", "passed")
    ) || (!is_terminal(expected)
        && matches!(
            next,
            RunStatus::Cancelled
                | RunStatus::Failed
                | RunStatus::Blocked
                | RunStatus::PolicyViolation
        ))
}

fn is_terminal(status: &RunStatus) -> bool {
    matches!(
        status,
        RunStatus::Passed
            | RunStatus::Failed
            | RunStatus::Cancelled
            | RunStatus::Blocked
            | RunStatus::PolicyViolation
    )
}

fn map_run(row: &rusqlite::Row<'_>) -> Result<Run, DbError> {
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
        status: parse_status(&row.get::<_, String>("status")?)?,
        attempt: row.get("attempt")?,
    })
}

fn parse_status(status: &str) -> Result<RunStatus, DbError> {
    Ok(match status {
        "queued" => RunStatus::Queued,
        "preparing" => RunStatus::Preparing,
        "running" => RunStatus::Running,
        "verifying" => RunStatus::Verifying,
        "reviewing" => RunStatus::Reviewing,
        "passed" => RunStatus::Passed,
        "failed" => RunStatus::Failed,
        "cancelled" => RunStatus::Cancelled,
        "blocked" => RunStatus::Blocked,
        "policy_violation" => RunStatus::PolicyViolation,
        _ => {
            return Err(DbError::InvalidPersistedState {
                entity: "run",
                status: status.to_string(),
            })
        }
    })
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
