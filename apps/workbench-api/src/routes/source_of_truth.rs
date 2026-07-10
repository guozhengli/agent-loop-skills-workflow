use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};

use crate::app::AppState;
use crate::db::DbError;
use crate::domain::ids::DemandId;
use crate::error::AppError;
use crate::services::discovery_service::DiscoveryService;
use crate::services::source_of_truth_service::{
    snapshot_view, SourceOfTruthError, SourceOfTruthService, SourceOfTruthSnapshotView,
    SourceOfTruthView,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/demands/:demand_id/source-of-truth",
            get(get_source_of_truth),
        )
        .route(
            "/api/demands/:demand_id/source-of-truth/freeze",
            post(freeze_source_of_truth),
        )
}

async fn get_source_of_truth(
    State(state): State<AppState>,
    Path(demand_id): Path<String>,
) -> Result<Json<SourceOfTruthView>, AppError> {
    SourceOfTruthService::new(state.db)
        .view(&DemandId::new(demand_id))
        .map(Json)
        .map_err(map_source_error)
}

async fn freeze_source_of_truth(
    State(state): State<AppState>,
    Path(demand_id): Path<String>,
) -> Result<Json<SourceOfTruthSnapshotView>, AppError> {
    let service = DiscoveryService::new(state.db);
    let session = service
        .find_latest_session_for_demand(&DemandId::new(demand_id))
        .map_err(super::discovery::map_discovery_error)?;
    service
        .freeze_source_of_truth(&session.id)
        .map(|snapshot| Json(snapshot_view(&snapshot)))
        .map_err(super::discovery::map_discovery_error)
}

fn map_source_error(error: SourceOfTruthError) -> AppError {
    match error {
        SourceOfTruthError::Database(DbError::NotFound) => AppError::NotFound,
        SourceOfTruthError::FileSystem(_)
        | SourceOfTruthError::PathOutsideProject
        | SourceOfTruthError::InvalidSnapshot(_)
        | SourceOfTruthError::InvalidUtf8(_)
        | SourceOfTruthError::PathAccess(_) => AppError::InvalidRequest(error.to_string()),
        SourceOfTruthError::StaleSnapshotBinding => AppError::Conflict(error.to_string()),
        SourceOfTruthError::Snapshot(_) => AppError::Conflict(error.to_string()),
        SourceOfTruthError::Database(_) => AppError::Internal,
    }
}
