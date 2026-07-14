use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::app::AppState;
use crate::db::repositories::SystemPolicyPresentationRepository;
use crate::error::AppError;
use crate::policies::presentation::bundled_presentation;
use crate::policies::registry::bundled_policy;

pub fn router() -> Router<AppState> {
    Router::new().route(
        "/api/system-loop-policies/:policy_id/versions/:version",
        get(get_policy),
    )
}

#[derive(Debug, Serialize)]
struct PolicyResponse {
    policy_id: String,
    version: String,
    content_hash: String,
    contract_path: String,
    allow_project_execution: bool,
    presentation: PolicyPresentationResponse,
}

#[derive(Debug, Serialize)]
struct PolicyPresentationResponse {
    reference: crate::domain::policy::PolicyPresentationReference,
    sections: Value,
}

#[derive(Debug, Default, Deserialize)]
struct PolicyQuery {
    locale: Option<String>,
}

async fn get_policy(
    State(state): State<AppState>,
    Path((policy_id, version)): Path<(String, String)>,
    Query(query): Query<PolicyQuery>,
) -> Result<Json<PolicyResponse>, AppError> {
    let bundled = bundled_policy(&policy_id, &version)
        .map_err(|_| AppError::Internal)?
        .ok_or(AppError::NotFound)?;
    let policy = bundled.policy;
    let locale = query.locale.unwrap_or_else(|| "zh-CN".to_string());
    let bundled_presentation = bundled_presentation(&policy.policy_id, &policy.version, &locale)
        .map_err(|_| AppError::Internal)?
        .ok_or(AppError::NotFound)?;
    let presentation = SystemPolicyPresentationRepository::new(state.db)
        .find(&bundled_presentation.reference)
        .map_err(|_| AppError::Internal)?
        .ok_or(AppError::Internal)?;
    if presentation.sections != bundled_presentation.sections
        || presentation.artifact_path != bundled_presentation.artifact_path
    {
        return Err(AppError::Internal);
    }
    Ok(Json(PolicyResponse {
        policy_id: policy.policy_id,
        version: policy.version,
        content_hash: policy.content_hash,
        contract_path: policy.contract_path,
        allow_project_execution: bundled.allow_project_execution,
        presentation: PolicyPresentationResponse {
            reference: presentation.reference,
            sections: presentation.sections,
        },
    }))
}
