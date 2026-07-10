use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;

use crate::app::AppState;
use crate::db::repositories::{DemandRepository, ProjectRepository};
use crate::domain::demand::Demand;
use crate::domain::ids::ProjectId;
use crate::error::AppError;

pub fn router() -> Router<AppState> {
    Router::new().route(
        "/api/projects/:project_id/demands",
        get(list_demands).post(create_demand),
    )
}

#[derive(Debug, Deserialize)]
struct CreateDemandRequest {
    title: String,
    raw_text: String,
}

async fn create_demand(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Json(request): Json<CreateDemandRequest>,
) -> Result<(StatusCode, Json<Demand>), AppError> {
    if request.title.trim().is_empty() || request.raw_text.trim().is_empty() {
        return Err(AppError::InvalidRequest(
            "demand title and raw text are required".to_string(),
        ));
    }
    let project_id = ProjectId::new(project_id);
    if ProjectRepository::new(state.db.clone())
        .find(&project_id)
        .map_err(|_| AppError::Internal)?
        .is_none()
    {
        return Err(AppError::NotFound);
    }
    let demand = DemandRepository::new(state.db)
        .create(&project_id, request.title.trim(), request.raw_text.trim())
        .map_err(|_| AppError::Internal)?;
    Ok((StatusCode::CREATED, Json(demand)))
}

async fn list_demands(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> Result<Json<Vec<Demand>>, AppError> {
    let project_id = ProjectId::new(project_id);
    if ProjectRepository::new(state.db.clone())
        .find(&project_id)
        .map_err(|_| AppError::Internal)?
        .is_none()
    {
        return Err(AppError::NotFound);
    }
    DemandRepository::new(state.db)
        .list_for_project(&project_id)
        .map(Json)
        .map_err(|_| AppError::Internal)
}
