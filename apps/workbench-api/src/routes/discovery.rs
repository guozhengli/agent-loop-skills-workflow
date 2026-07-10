use std::collections::BTreeMap;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Serialize;

use crate::app::AppState;
use crate::db::DbError;
use crate::domain::demand::Demand;
use crate::domain::discovery::{
    DiscoveryCheckpoint, DiscoveryDomainState, DiscoveryReadinessGateState, DiscoverySession,
};
use crate::domain::ids::{DemandId, DiscoverySessionId};
use crate::domain::policy::PolicyReference;
use crate::error::AppError;
use crate::services::discovery_service::{DiscoveryService, DiscoveryServiceError};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/demands/:demand_id/discovery-sessions",
            post(create_session),
        )
        .route("/api/discovery-sessions/:session_id", get(get_session))
        .route(
            "/api/demands/:demand_id/discovery-sessions/latest",
            get(get_latest_session),
        )
}

async fn create_session(
    State(state): State<AppState>,
    Path(demand_id): Path<String>,
    Json(policy): Json<PolicyReference>,
) -> Result<(StatusCode, Json<DiscoverySession>), AppError> {
    let service = DiscoveryService::new(state.db);
    let demand_id = DemandId::new(demand_id);
    let demand = service
        .find_demand(&demand_id)
        .map_err(map_discovery_error)?;
    let session = service
        .create_session(&demand.project_id, &demand_id, &policy)
        .map_err(map_discovery_error)?;
    Ok((StatusCode::CREATED, Json(session)))
}

#[derive(Debug, Serialize)]
struct DiscoveryWorkbenchSnapshot {
    session: DiscoverySession,
    demand: Demand,
    domains: Vec<DiscoveryDomainState>,
    readiness_gates: Vec<DiscoveryReadinessGateState>,
    confirmations: BTreeMap<&'static str, bool>,
    open_decision_count: i64,
    execution_allowed: bool,
}

async fn get_session(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
) -> Result<Json<DiscoveryWorkbenchSnapshot>, AppError> {
    let service = DiscoveryService::new(state.db);
    let session_id = DiscoverySessionId::new(session_id);
    let session = service
        .find_session(&session_id)
        .map_err(map_discovery_error)?;
    build_snapshot(&service, session).map(Json)
}

async fn get_latest_session(
    State(state): State<AppState>,
    Path(demand_id): Path<String>,
) -> Result<Json<DiscoveryWorkbenchSnapshot>, AppError> {
    let service = DiscoveryService::new(state.db);
    let session = service
        .find_latest_session_for_demand(&DemandId::new(demand_id))
        .map_err(map_discovery_error)?;
    build_snapshot(&service, session).map(Json)
}

fn build_snapshot(
    service: &DiscoveryService,
    session: DiscoverySession,
) -> Result<DiscoveryWorkbenchSnapshot, AppError> {
    let session_id = session.id.clone();
    let demand = service
        .find_demand(&session.demand_id)
        .map_err(map_discovery_error)?;
    let mut confirmations = BTreeMap::new();
    for checkpoint in [
        DiscoveryCheckpoint::PolicyAcknowledgement,
        DiscoveryCheckpoint::ScopeConfirmation,
        DiscoveryCheckpoint::DesignConfirmation,
        DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
        DiscoveryCheckpoint::DeliveryPlanConfirmation,
    ] {
        confirmations.insert(
            checkpoint.as_str(),
            service
                .has_confirmation(&session_id, checkpoint)
                .map_err(map_discovery_error)?,
        );
    }
    Ok(DiscoveryWorkbenchSnapshot {
        domains: service
            .domain_states(&session_id)
            .map_err(map_discovery_error)?,
        readiness_gates: service
            .readiness_gates(&session_id)
            .map_err(map_discovery_error)?,
        open_decision_count: service
            .open_decision_count(&session_id)
            .map_err(map_discovery_error)?,
        session,
        demand,
        confirmations,
        execution_allowed: false,
    })
}

fn map_discovery_error(error: DiscoveryServiceError) -> AppError {
    match error {
        DiscoveryServiceError::Database(DbError::NotFound) => AppError::NotFound,
        DiscoveryServiceError::Database(
            DbError::PolicyNotAcknowledged
            | DbError::StaleDiscoveryPolicy
            | DbError::ActiveDiscoveryExists
            | DbError::DiscoveryGateNotSatisfied,
        ) => AppError::Conflict(error.to_string()),
        DiscoveryServiceError::Database(
            DbError::ContextMismatch
            | DbError::InvalidDiscoveryTransition
            | DbError::InvalidDomainResolution,
        ) => AppError::InvalidRequest(error.to_string()),
        DiscoveryServiceError::Database(DbError::DiscoveryPolicyViolation) => AppError::Forbidden,
        DiscoveryServiceError::FileSystem(_) | DiscoveryServiceError::Snapshot(_) => {
            AppError::InvalidRequest(error.to_string())
        }
        DiscoveryServiceError::Policy(_) | DiscoveryServiceError::Database(_) => AppError::Internal,
    }
}
