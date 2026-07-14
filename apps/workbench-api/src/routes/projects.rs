use std::path::PathBuf;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::app::AppState;
use crate::db::repositories::{
    PolicyAcknowledgementRepository, PolicyPresentationAcknowledgementRepository,
    ProjectRepository, SystemLoopPolicyRepository,
};
use crate::domain::ids::ProjectId;
use crate::domain::policy::{
    PolicyAcknowledgement, PolicyPresentationAcknowledgement, PolicyPresentationReference,
    PolicyReference,
};
use crate::domain::project::Project;
use crate::error::AppError;
use crate::policies::presentation::bundled_presentation;
use crate::policies::registry::bundled_policy;
use crate::services::project_service::{ProjectService, ServiceError};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects", get(list_projects).post(create_project))
        .route(
            "/api/projects/:project_id/policy-acknowledgements",
            get(policy_acknowledgement_status).post(acknowledge_policy),
        )
        .route(
            "/api/projects/:project_id/policy-presentation-acknowledgements",
            axum::routing::post(acknowledge_policy_presentation),
        )
}

async fn acknowledge_policy_presentation(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Json(reference): Json<PolicyPresentationReference>,
) -> Result<(StatusCode, Json<PolicyPresentationAcknowledgement>), AppError> {
    let presentation = bundled_presentation(
        &reference.policy_id,
        &reference.policy_version,
        &reference.locale,
    )
    .map_err(|_| AppError::Internal)?
    .ok_or_else(|| {
        AppError::Conflict(
            "policy presentation reference does not match a packaged contract".to_string(),
        )
    })?;
    if reference != presentation.reference {
        return Err(AppError::Conflict(
            "policy presentation reference does not match the packaged contract".to_string(),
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
    let acknowledgement = PolicyPresentationAcknowledgementRepository::new(state.db)
        .acknowledge(&project_id, &reference)
        .map_err(|_| AppError::Internal)?;
    Ok((StatusCode::CREATED, Json(acknowledgement)))
}

#[derive(Debug, Deserialize)]
struct CreateProjectRequest {
    name: String,
    root_path: PathBuf,
}

async fn create_project(
    State(state): State<AppState>,
    Json(request): Json<CreateProjectRequest>,
) -> Result<(StatusCode, Json<Project>), AppError> {
    let service = ProjectService::new(ProjectRepository::new(state.db));
    let project = service
        .register_project(&request.name, &request.root_path)
        .map_err(map_project_error)?;
    Ok((StatusCode::CREATED, Json(project)))
}

async fn list_projects(State(state): State<AppState>) -> Result<Json<Vec<Project>>, AppError> {
    ProjectRepository::new(state.db)
        .list()
        .map(Json)
        .map_err(|_| AppError::Internal)
}

async fn acknowledge_policy(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Json(reference): Json<PolicyReference>,
) -> Result<(StatusCode, Json<PolicyAcknowledgement>), AppError> {
    let policy = bundled_policy(&reference.policy_id, &reference.version)
        .map_err(|_| AppError::Internal)?
        .ok_or_else(|| {
            AppError::Conflict("policy reference does not match a packaged contract".to_string())
        })?
        .policy;
    if reference != policy.reference() {
        return Err(AppError::Conflict(
            "policy reference does not match the packaged contract".to_string(),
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
    SystemLoopPolicyRepository::new(state.db.clone())
        .upsert(&policy)
        .map_err(|_| AppError::Internal)?;
    let acknowledgement = PolicyAcknowledgementRepository::new(state.db.clone())
        .acknowledge(&project_id, &reference)
        .map_err(|_| AppError::Internal)?;
    Ok((StatusCode::CREATED, Json(acknowledgement)))
}

#[derive(Debug, Serialize)]
struct PolicyAcknowledgementStatus {
    acknowledged: bool,
    policy: PolicyReference,
    acknowledgement: Option<PolicyAcknowledgement>,
    presentation: PolicyPresentationReference,
    presentation_acknowledged: bool,
    presentation_acknowledgement: Option<PolicyPresentationAcknowledgement>,
}

#[derive(Debug, Default, Deserialize)]
struct PolicyAcknowledgementQuery {
    policy_id: Option<String>,
    version: Option<String>,
    locale: Option<String>,
}

async fn policy_acknowledgement_status(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Query(query): Query<PolicyAcknowledgementQuery>,
) -> Result<Json<PolicyAcknowledgementStatus>, AppError> {
    let project_id = ProjectId::new(project_id);
    if ProjectRepository::new(state.db.clone())
        .find(&project_id)
        .map_err(|_| AppError::Internal)?
        .is_none()
    {
        return Err(AppError::NotFound);
    }
    let (policy_id, version) = match (query.policy_id, query.version) {
        (None, None) => ("system.demand-discovery".to_string(), "1.0.0".to_string()),
        (Some(policy_id), Some(version)) => (policy_id, version),
        _ => {
            return Err(AppError::InvalidRequest(
                "policy_id and version must be provided together".to_string(),
            ))
        }
    };
    let policy = bundled_policy(&policy_id, &version)
        .map_err(|_| AppError::Internal)?
        .ok_or(AppError::NotFound)?
        .policy
        .reference();
    let locale = query.locale.unwrap_or_else(|| "zh-CN".to_string());
    let presentation = bundled_presentation(&policy_id, &version, &locale)
        .map_err(|_| AppError::Internal)?
        .ok_or(AppError::NotFound)?
        .reference;
    let acknowledgement = PolicyAcknowledgementRepository::new(state.db.clone())
        .find(&project_id, &policy)
        .map_err(|_| AppError::Internal)?;
    let presentation_acknowledgement = PolicyPresentationAcknowledgementRepository::new(state.db)
        .find(&project_id, &presentation)
        .map_err(|_| AppError::Internal)?;
    Ok(Json(PolicyAcknowledgementStatus {
        acknowledged: acknowledgement.is_some(),
        policy,
        acknowledgement,
        presentation,
        presentation_acknowledged: presentation_acknowledgement.is_some(),
        presentation_acknowledgement,
    }))
}

fn map_project_error(error: ServiceError) -> AppError {
    match error {
        ServiceError::InvalidProject(message) => AppError::InvalidRequest(message),
        ServiceError::FileSystem(error) if error.kind() == std::io::ErrorKind::NotFound => {
            AppError::InvalidRequest("project root does not exist".to_string())
        }
        ServiceError::FileSystem(_) | ServiceError::Database(_) => AppError::Internal,
    }
}
