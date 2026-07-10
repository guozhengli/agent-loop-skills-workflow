use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;

use crate::app::AppState;
use crate::db::DbError;
use crate::domain::ids::{DemandId, LoopContractId};
use crate::domain::loop_contract::LoopContractReview;
use crate::error::AppError;
use crate::services::contract_service::ContractService;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/demands/:demand_id/loop-contracts",
            get(list_contracts),
        )
        .route(
            "/api/loop-contracts/:contract_id/confirm",
            post(confirm_contract),
        )
        .route(
            "/api/loop-contracts/:contract_id/verification-commands",
            post(update_verification_commands),
        )
}

#[derive(Deserialize)]
struct UpdateVerificationCommandsRequest {
    commands: Vec<String>,
}

async fn list_contracts(
    State(state): State<AppState>,
    Path(demand_id): Path<String>,
) -> Result<Json<Vec<LoopContractReview>>, AppError> {
    ContractService::new(state.db)
        .list_for_demand(&DemandId::new(demand_id))
        .map(Json)
        .map_err(map_contract_error)
}

async fn confirm_contract(
    State(state): State<AppState>,
    Path(contract_id): Path<String>,
) -> Result<Json<LoopContractReview>, AppError> {
    ContractService::new(state.db)
        .confirm(&LoopContractId::new(contract_id))
        .map(Json)
        .map_err(map_contract_error)
}

async fn update_verification_commands(
    State(state): State<AppState>,
    Path(contract_id): Path<String>,
    Json(request): Json<UpdateVerificationCommandsRequest>,
) -> Result<Json<LoopContractReview>, AppError> {
    ContractService::new(state.db)
        .set_verification_commands(&LoopContractId::new(contract_id), request.commands)
        .map(Json)
        .map_err(map_contract_error)
}

fn map_contract_error(error: DbError) -> AppError {
    match error {
        DbError::NotFound => AppError::NotFound,
        DbError::ContractNotReady
        | DbError::StaleContractBinding
        | DbError::DiscoveryGateNotSatisfied => AppError::Conflict(error.to_string()),
        DbError::ContextMismatch => AppError::InvalidRequest(error.to_string()),
        _ => AppError::Internal,
    }
}
