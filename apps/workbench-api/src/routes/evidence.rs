use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};

use crate::app::AppState;
use crate::domain::ids::TaskId;
use crate::error::AppError;
use crate::services::evidence_service::{EvidenceService, EvidenceServiceError, TaskEvidence};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/tasks/:task_id/evidence", get(task_evidence))
}

async fn task_evidence(
    State(state): State<AppState>,
    Path(task_id): Path<String>,
) -> Result<Json<TaskEvidence>, AppError> {
    tokio::task::spawn_blocking(move || {
        EvidenceService::new(state.db).task_evidence(&TaskId::new(task_id))
    })
    .await
    .map_err(|_| AppError::Internal)?
    .map(Json)
    .map_err(map_evidence_error)
}

fn map_evidence_error(error: EvidenceServiceError) -> AppError {
    match error {
        EvidenceServiceError::TaskNotFound => AppError::NotFound,
        EvidenceServiceError::Integrity(message) => AppError::Conflict(message),
        EvidenceServiceError::Database(_)
        | EvidenceServiceError::FileSystem(_)
        | EvidenceServiceError::Json(_)
        | EvidenceServiceError::CandidateNotFinalizable => AppError::Internal,
    }
}
