use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};

use crate::app::AppState;
use crate::domain::acceptance::AcceptanceRecord;
use crate::domain::ids::RunId;
use crate::error::AppError;
use crate::services::acceptance_service::{
    AcceptanceRequest, AcceptanceService, AcceptanceServiceError,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/runs/:run_id/acceptance", post(decide))
}

async fn decide(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
    Json(request): Json<AcceptanceRequest>,
) -> Result<Json<AcceptanceRecord>, AppError> {
    tokio::task::spawn_blocking(move || {
        AcceptanceService::new(state.db).decide(&RunId::new(run_id), request)
    })
    .await
    .map_err(|_| AppError::Internal)?
    .map(Json)
    .map_err(map_acceptance_error)
}

fn map_acceptance_error(error: AcceptanceServiceError) -> AppError {
    match error {
        AcceptanceServiceError::NotFound => AppError::NotFound,
        AcceptanceServiceError::Unprocessable(message) => AppError::Unprocessable(message),
        AcceptanceServiceError::Conflict(message) => AppError::Conflict(message),
        AcceptanceServiceError::Database(crate::db::DbError::ContextMismatch)
        | AcceptanceServiceError::Database(crate::db::DbError::InvalidStateTransition) => {
            AppError::Conflict(
                "Acceptance state changed while the decision was recorded".to_string(),
            )
        }
        AcceptanceServiceError::Database(_)
        | AcceptanceServiceError::Evidence(_)
        | AcceptanceServiceError::FileSystem(_) => AppError::Internal,
    }
}
