use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;

use crate::agent::change_intake_advisor::ChangeIntakeAdvisorError;
use crate::app::AppState;
use crate::domain::ids::{AcceptanceId, ChangeIntakeSessionId};
use crate::error::AppError;
use crate::services::change_intake_service::{
    ChangeIntakeService, ChangeIntakeServiceError, ChangeIntakeWorkbenchView, ClarificationField,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/acceptance-records/:acceptance_id/change-intakes",
            post(start),
        )
        .route("/api/change-intakes/:intake_id", get(get_intake))
        .route(
            "/api/change-intakes/:intake_id/interactions",
            post(record_interaction),
        )
        .route("/api/change-intakes/:intake_id/analyze", post(analyze))
        .route(
            "/api/change-intakes/:intake_id/manual-proposals",
            post(submit_manual_proposal),
        )
}

async fn analyze(
    State(state): State<AppState>,
    Path(intake_id): Path<String>,
) -> Result<Json<ChangeIntakeWorkbenchView>, AppError> {
    let service = ChangeIntakeService::new(state.db.clone());
    let intake_id = ChangeIntakeSessionId::new(intake_id);
    service
        .analyze(&intake_id, state.change_intake_advisor.as_ref())
        .map_err(map_change_intake_error)?;
    service
        .workbench(&intake_id)
        .map(Json)
        .map_err(map_change_intake_error)
}

async fn submit_manual_proposal(
    State(state): State<AppState>,
    Path(intake_id): Path<String>,
    Json(output): Json<crate::agent::change_intake_advisor::ChangeIntakeAdvisorOutput>,
) -> Result<Json<ChangeIntakeWorkbenchView>, AppError> {
    let service = ChangeIntakeService::new(state.db);
    let intake_id = ChangeIntakeSessionId::new(intake_id);
    service
        .submit_manual_proposal(&intake_id, output)
        .map_err(map_change_intake_error)?;
    service
        .workbench(&intake_id)
        .map(Json)
        .map_err(map_change_intake_error)
}

async fn start(
    State(state): State<AppState>,
    Path(acceptance_id): Path<String>,
) -> Result<(StatusCode, Json<ChangeIntakeWorkbenchView>), AppError> {
    let service = ChangeIntakeService::new(state.db);
    let session = service
        .start(&AcceptanceId::new(acceptance_id))
        .map_err(map_change_intake_error)?;
    let view = service
        .workbench(&session.id)
        .map_err(map_change_intake_error)?;
    Ok((StatusCode::CREATED, Json(view)))
}

async fn get_intake(
    State(state): State<AppState>,
    Path(intake_id): Path<String>,
) -> Result<Json<ChangeIntakeWorkbenchView>, AppError> {
    ChangeIntakeService::new(state.db)
        .workbench(&ChangeIntakeSessionId::new(intake_id))
        .map(Json)
        .map_err(map_change_intake_error)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct InteractionRequest {
    field: String,
    answer: String,
}

async fn record_interaction(
    State(state): State<AppState>,
    Path(intake_id): Path<String>,
    Json(request): Json<InteractionRequest>,
) -> Result<Json<ChangeIntakeWorkbenchView>, AppError> {
    let field = parse_clarification_field(&request.field)?;
    let service = ChangeIntakeService::new(state.db);
    let intake_id = ChangeIntakeSessionId::new(intake_id);
    service
        .record_clarification(&intake_id, field, &request.answer)
        .map_err(map_change_intake_error)?;
    service
        .workbench(&intake_id)
        .map(Json)
        .map_err(map_change_intake_error)
}

fn parse_clarification_field(value: &str) -> Result<ClarificationField, AppError> {
    match value {
        "change_reason" => Ok(ClarificationField::ChangeReason),
        "needed_timing" => Ok(ClarificationField::NeededTiming),
        "expected_scope" => Ok(ClarificationField::ExpectedScope),
        "expected_outcome" => Ok(ClarificationField::ExpectedOutcome),
        "success_criteria" => Ok(ClarificationField::SuccessCriteria),
        "preserved_items" => Ok(ClarificationField::PreservedItems),
        _ => Err(AppError::coded(
            StatusCode::BAD_REQUEST,
            "change_intake_invalid_clarification_field",
            "unsupported Change Intake clarification field",
        )),
    }
}

pub(crate) fn map_change_intake_error(error: ChangeIntakeServiceError) -> AppError {
    let (status, code) = match error {
        ChangeIntakeServiceError::NotFound => (StatusCode::NOT_FOUND, "change_intake_not_found"),
        ChangeIntakeServiceError::NotChangeRequested => (
            StatusCode::CONFLICT,
            "change_intake_acceptance_not_change_requested",
        ),
        ChangeIntakeServiceError::AcceptanceIntegrity => (
            StatusCode::CONFLICT,
            "change_intake_acceptance_integrity_invalid",
        ),
        ChangeIntakeServiceError::StaleBinding => {
            (StatusCode::CONFLICT, "change_intake_context_stale")
        }
        ChangeIntakeServiceError::MachinePolicyNotAcknowledged => (
            StatusCode::CONFLICT,
            "change_intake_machine_policy_not_acknowledged",
        ),
        ChangeIntakeServiceError::PresentationNotAcknowledged => (
            StatusCode::CONFLICT,
            "change_intake_presentation_not_acknowledged",
        ),
        ChangeIntakeServiceError::ActiveIntake => {
            (StatusCode::CONFLICT, "change_intake_already_active")
        }
        ChangeIntakeServiceError::ActiveRun => (StatusCode::CONFLICT, "change_intake_active_run"),
        ChangeIntakeServiceError::Completed => {
            (StatusCode::CONFLICT, "change_intake_already_completed")
        }
        ChangeIntakeServiceError::InvalidClarification => (
            StatusCode::BAD_REQUEST,
            "change_intake_invalid_clarification",
        ),
        ChangeIntakeServiceError::ClarificationNotAllowed => (
            StatusCode::CONFLICT,
            "change_intake_clarification_not_allowed",
        ),
        ChangeIntakeServiceError::ClarificationIncomplete => (
            StatusCode::CONFLICT,
            "change_intake_clarification_incomplete",
        ),
        ChangeIntakeServiceError::AnalysisNotAllowed => {
            (StatusCode::CONFLICT, "change_intake_analysis_not_allowed")
        }
        ChangeIntakeServiceError::ProposalNotAllowed => (
            StatusCode::CONFLICT,
            "change_intake_manual_proposal_not_allowed",
        ),
        ChangeIntakeServiceError::InvalidProposal => (
            StatusCode::UNPROCESSABLE_ENTITY,
            "change_intake_proposal_invalid",
        ),
        ChangeIntakeServiceError::Advisor(ChangeIntakeAdvisorError::PolicyViolation(_)) => {
            (StatusCode::FORBIDDEN, "change_intake_policy_violation")
        }
        ChangeIntakeServiceError::Advisor(ChangeIntakeAdvisorError::InvalidOutput(_)) => {
            (StatusCode::CONFLICT, "change_intake_advisor_invalid_output")
        }
        ChangeIntakeServiceError::Advisor(_) => {
            (StatusCode::CONFLICT, "change_intake_advisor_failed")
        }
        ChangeIntakeServiceError::MissingPresentation
        | ChangeIntakeServiceError::Evidence(_)
        | ChangeIntakeServiceError::SourceOfTruth(_)
        | ChangeIntakeServiceError::Serialization(_)
        | ChangeIntakeServiceError::Database(_)
        | ChangeIntakeServiceError::Policy(_)
        | ChangeIntakeServiceError::Presentation(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "change_intake_internal_error",
        ),
    };
    AppError::coded(status, code, error.to_string())
}
