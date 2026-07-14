use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use serde_json::json;

use crate::app::AppState;
use crate::db::DbError;
use crate::domain::ids::{RunId, TaskId};
use crate::domain::run::Run;
use crate::error::AppError;
use crate::orchestration::coordinator::CoordinatorError;
use crate::orchestration::runtime::RuntimeError;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/tasks/:task_id/runs", post(start_run))
        .route("/api/runs/:run_id", get(get_run))
        .route("/api/runs/:run_id/cancel", post(cancel_run))
}

#[derive(Debug, Clone, Serialize)]
pub struct RunSummary {
    pub id: String,
    pub task_id: String,
    pub demand_id: String,
    pub project_id: String,
    pub loop_contract_id: String,
    pub source_snapshot_id: String,
    pub source_snapshot_hash: String,
    pub task_context_hash: String,
    pub adapter_kind: String,
    pub status: String,
    pub stage: String,
    pub attempt: i64,
    pub cancellation_requested_at: Option<String>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub stop_reason: Option<String>,
}

async fn start_run(
    State(state): State<AppState>,
    Path(task_id): Path<String>,
) -> Result<(StatusCode, Json<RunSummary>), AppError> {
    let task_id = TaskId::new(task_id);
    let runtime = state.runtime.clone();
    let task_for_runtime = task_id.clone();
    let run = tokio::task::spawn_blocking(move || runtime.prepare(&task_for_runtime))
        .await
        .map_err(|_| AppError::Internal)?
        .map_err(|error| map_runtime_error(&state, &task_id, error))?;
    let summary = prepared_summary(&state, &run)?;
    Ok((StatusCode::ACCEPTED, Json(summary)))
}

async fn get_run(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
) -> Result<Json<RunSummary>, AppError> {
    load_summary(&state, &RunId::new(run_id)).map(Json)
}

async fn cancel_run(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
) -> Result<Json<RunSummary>, AppError> {
    let run_id = RunId::new(run_id);
    let runtime = state.runtime.clone();
    let id = run_id.clone();
    tokio::task::spawn_blocking(move || runtime.cancel(&id))
        .await
        .map_err(|_| AppError::Internal)?
        .map_err(|error| map_runtime_error(&state, &TaskId::new(""), error))?;
    load_summary(&state, &run_id).map(Json)
}

pub(crate) fn load_summary(state: &AppState, run_id: &RunId) -> Result<RunSummary, AppError> {
    state
        .db
        .with_connection(|connection| {
            connection
                .query_row(
                    "SELECT r.id, r.task_id, t.demand_id, t.project_id, r.loop_contract_id,
                            r.source_snapshot_id, r.source_snapshot_hash, r.task_context_hash,
                            r.adapter_kind, r.status,
                            COALESCE((
                              SELECT e.event_type FROM run_events e
                              WHERE e.run_id = r.id AND e.event_type IN (
                                'run_prepared', 'planning_started', 'planning_completed',
                                'guard_authorized', 'guard_blocked', 'execution_started',
                                'execution_completed', 'verification_started',
                                'verification_completed', 'review_started', 'review_completed',
                                'run_passed', 'run_failed', 'run_blocked', 'run_cancelled'
                              )
                              ORDER BY e.seq DESC LIMIT 1
                            ), r.status),
                            r.attempt, r.cancellation_requested_at,
                            r.started_at, r.finished_at, r.stop_reason
                     FROM runs r JOIN internal_tasks t ON t.id = r.task_id
                     WHERE r.id = ?1",
                    params![run_id.as_str()],
                    |row| {
                        let status = row.get::<_, String>(9)?;
                        Ok(RunSummary {
                            id: row.get(0)?,
                            task_id: row.get(1)?,
                            demand_id: row.get(2)?,
                            project_id: row.get(3)?,
                            loop_contract_id: row.get(4)?,
                            source_snapshot_id: row.get(5)?,
                            source_snapshot_hash: row.get(6)?,
                            task_context_hash: row.get(7)?,
                            adapter_kind: row.get(8)?,
                            stage: row.get(10)?,
                            status,
                            attempt: row.get(11)?,
                            cancellation_requested_at: row.get(12)?,
                            started_at: row.get(13)?,
                            finished_at: row.get(14)?,
                            stop_reason: row.get(15)?,
                        })
                    },
                )
                .optional()?
                .ok_or(DbError::NotFound)
        })
        .map_err(map_db_error)
}

fn prepared_summary(state: &AppState, run: &Run) -> Result<RunSummary, AppError> {
    let mut summary = load_summary(state, &run.id)?;
    summary.status = run.status.as_str().to_string();
    summary.stage = run.status.as_str().to_string();
    Ok(summary)
}

fn map_runtime_error(state: &AppState, task_id: &TaskId, error: RuntimeError) -> AppError {
    match error {
        RuntimeError::Unavailable(capabilities) => AppError::ConflictWithDetails {
            message: "required Maker, verification, or Checker capability is unavailable"
                .to_string(),
            details: serde_json::to_value(capabilities).unwrap_or_else(|_| json!({})),
        },
        RuntimeError::Database(error) => map_db_error_with_active(state, task_id, error),
        RuntimeError::Coordinator(CoordinatorError::Database(error)) => {
            map_db_error_with_active(state, task_id, error)
        }
        RuntimeError::Coordinator(
            error @ (CoordinatorError::Guard(
                crate::orchestration::task_guard::TaskGuardError::ActiveRunExists,
            )
            | CoordinatorError::Guard(
                crate::orchestration::task_guard::TaskGuardError::ExecutionSlotUnavailable,
            )),
        ) => active_project_run(state, task_id)
            .ok()
            .flatten()
            .map(|details| AppError::ConflictWithDetails {
                message: error.to_string(),
                details,
            })
            .unwrap_or_else(|| AppError::Conflict(error.to_string())),
        RuntimeError::Coordinator(error) => AppError::Conflict(error.to_string()),
        RuntimeError::Adapter(_)
        | RuntimeError::Review(_)
        | RuntimeError::Evidence(_)
        | RuntimeError::Process(_)
        | RuntimeError::Cancellation(_)
        | RuntimeError::RegistryPoisoned
        | RuntimeError::Spawn(_)
        | RuntimeError::OrphanReconciliationSkipped(_)
        | RuntimeError::Acceptance(_) => AppError::Internal,
    }
}

fn map_db_error_with_active(state: &AppState, task_id: &TaskId, error: DbError) -> AppError {
    if matches!(
        error,
        DbError::ActiveRunExists | DbError::ExecutingDemandExists
    ) {
        if let Ok(Some(details)) = active_project_run(state, task_id) {
            return AppError::ConflictWithDetails {
                message: error.to_string(),
                details,
            };
        }
    }
    map_db_error(error)
}

fn active_project_run(
    state: &AppState,
    task_id: &TaskId,
) -> Result<Option<serde_json::Value>, DbError> {
    state.db.with_connection(|connection| {
        connection
            .query_row(
                "SELECT r.id, r.task_id, rt.demand_id
                 FROM internal_tasks requested
                 JOIN internal_tasks rt ON rt.project_id = requested.project_id
                 JOIN runs r ON r.task_id = rt.id
                 WHERE requested.id = ?1
                   AND r.status IN ('queued','preparing','running','verifying','reviewing')
                 ORDER BY r.attempt DESC, r.rowid DESC LIMIT 1",
                params![task_id.as_str()],
                |row| {
                    Ok(json!({
                        "active_run_id": row.get::<_, String>(0)?,
                        "active_task_id": row.get::<_, String>(1)?,
                        "active_demand_id": row.get::<_, String>(2)?,
                    }))
                },
            )
            .optional()
            .map_err(DbError::from)
    })
}

fn map_db_error(error: DbError) -> AppError {
    match error {
        DbError::NotFound => AppError::NotFound,
        DbError::ActiveRunExists
        | DbError::ActiveChangeIntakeExists
        | DbError::ExecutingDemandExists
        | DbError::ExecutionSlotBusy
        | DbError::ContractNotConfirmed
        | DbError::ContractNotReady
        | DbError::StaleContractBinding
        | DbError::InvalidStateTransition
        | DbError::InvalidTaskStatus => AppError::Conflict(error.to_string()),
        DbError::ContextMismatch => AppError::InvalidRequest(error.to_string()),
        _ => AppError::Internal,
    }
}
