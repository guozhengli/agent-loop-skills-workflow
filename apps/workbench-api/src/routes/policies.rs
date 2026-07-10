use axum::extract::Path;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;

use crate::app::AppState;
use crate::error::AppError;
use crate::policies::demand_discovery::{bundled_policy, bundled_rules};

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
}

async fn get_policy(
    Path((policy_id, version)): Path<(String, String)>,
) -> Result<Json<PolicyResponse>, AppError> {
    let policy = bundled_policy().map_err(|_| AppError::Internal)?;
    if policy.policy_id != policy_id || policy.version != version {
        return Err(AppError::NotFound);
    }
    let rules = bundled_rules().map_err(|_| AppError::Internal)?;
    Ok(Json(PolicyResponse {
        policy_id: policy.policy_id,
        version: policy.version,
        content_hash: policy.content_hash,
        contract_path: policy.contract_path,
        allow_project_execution: rules.allow_project_execution,
    }))
}
