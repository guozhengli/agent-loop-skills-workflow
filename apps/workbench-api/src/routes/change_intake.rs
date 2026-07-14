use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;

use crate::agent::change_intake_advisor::ChangeIntakeAdvisorError;
use crate::app::AppState;
use crate::domain::ids::{AcceptanceId, ChangeIntakeSessionId};
use crate::error::AppError;
use crate::services::change_intake_materializer::{
    ChangeIntakeMaterializer, ChangeIntakeMaterializerError, MaterializationOutcome,
};
use crate::services::change_intake_service::{
    ChangeIntakeService, ChangeIntakeServiceError, ChangeIntakeWorkbenchView, ClarificationField,
    ConfirmRouteCommand,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/acceptance-records/:acceptance_id/change-intakes",
            get(get_for_acceptance).post(start),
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
        .route(
            "/api/change-intakes/:intake_id/confirm-route",
            post(confirm_route),
        )
        .route(
            "/api/change-intakes/:intake_id/materialize",
            post(materialize),
        )
        .route(
            "/api/change-intakes/:intake_id/retry-materialization",
            post(retry_materialization),
        )
        .route("/api/change-intakes/:intake_id/pause", post(pause))
        .route("/api/change-intakes/:intake_id/resume", post(resume))
        .route("/api/change-intakes/:intake_id/cancel", post(cancel))
}

async fn materialize(
    State(state): State<AppState>,
    Path(intake_id): Path<String>,
) -> Result<(StatusCode, Json<ChangeIntakeWorkbenchView>), AppError> {
    run_materialization(state, intake_id, false).await
}

async fn retry_materialization(
    State(state): State<AppState>,
    Path(intake_id): Path<String>,
) -> Result<(StatusCode, Json<ChangeIntakeWorkbenchView>), AppError> {
    run_materialization(state, intake_id, true).await
}

async fn run_materialization(
    state: AppState,
    intake_id: String,
    retry: bool,
) -> Result<(StatusCode, Json<ChangeIntakeWorkbenchView>), AppError> {
    let intake_id = ChangeIntakeSessionId::new(intake_id);
    let worker_id = intake_id.clone();
    let db = state.db.clone();
    let outcome = tokio::task::spawn_blocking(move || {
        let materializer = ChangeIntakeMaterializer::new(db);
        if retry {
            materializer.retry(&worker_id)
        } else {
            materializer.materialize(&worker_id)
        }
    })
    .await
    .map_err(|_| AppError::Internal)?
    .map_err(map_materializer_error)?;
    let status = match outcome {
        MaterializationOutcome::Completed => StatusCode::OK,
        MaterializationOutcome::InProgress => StatusCode::ACCEPTED,
    };
    let view = ChangeIntakeService::new(state.db)
        .workbench(&intake_id)
        .map_err(map_change_intake_error)?;
    Ok((status, Json(view)))
}

async fn analyze(
    State(state): State<AppState>,
    Path(intake_id): Path<String>,
) -> Result<Json<ChangeIntakeWorkbenchView>, AppError> {
    let db = state.db.clone();
    let intake_id = ChangeIntakeSessionId::new(intake_id);
    let analyze_id = intake_id.clone();
    let advisor = state.change_intake_advisor.clone();
    tokio::task::spawn_blocking(move || {
        ChangeIntakeService::new(db).analyze(&analyze_id, advisor.as_ref())
    })
    .await
    .map_err(|_| AppError::Internal)?
    .map_err(map_change_intake_error)?;
    let service = ChangeIntakeService::new(state.db);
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

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfirmRouteRequest {
    proposal_id: String,
    proposal_hash: String,
    selected_route: String,
    override_reason: Option<String>,
    current_delivery_disposition: Option<String>,
    expected_revision: i64,
}

async fn confirm_route(
    State(state): State<AppState>,
    Path(intake_id): Path<String>,
    Json(request): Json<ConfirmRouteRequest>,
) -> Result<Json<ChangeIntakeWorkbenchView>, AppError> {
    let selected_route = crate::domain::change_intake::ChangeRoute::parse(&request.selected_route)
        .map_err(|_| {
            AppError::coded(
                StatusCode::BAD_REQUEST,
                "change_intake_invalid_route",
                "unsupported Change Intake route",
            )
        })?;
    let disposition = request
        .current_delivery_disposition
        .as_deref()
        .map(crate::domain::change_intake::CurrentDeliveryDisposition::parse)
        .transpose()
        .map_err(|_| {
            AppError::coded(
                StatusCode::BAD_REQUEST,
                "change_intake_invalid_delivery_disposition",
                "unsupported current delivery disposition",
            )
        })?;
    let service = ChangeIntakeService::new(state.db);
    let intake_id = ChangeIntakeSessionId::new(intake_id);
    service
        .confirm_route(
            &intake_id,
            ConfirmRouteCommand {
                proposal_id: crate::domain::ids::ChangeIntakeProposalId::new(request.proposal_id),
                proposal_hash: request.proposal_hash,
                selected_route,
                override_reason: request.override_reason,
                disposition,
                expected_revision: request.expected_revision,
            },
        )
        .map_err(map_change_intake_error)?;
    service
        .workbench(&intake_id)
        .map(Json)
        .map_err(map_change_intake_error)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RevisionRequest {
    expected_revision: i64,
}

async fn pause(
    State(state): State<AppState>,
    Path(intake_id): Path<String>,
    Json(request): Json<RevisionRequest>,
) -> Result<Json<ChangeIntakeWorkbenchView>, AppError> {
    control_session(
        state,
        intake_id,
        request.expected_revision,
        ControlAction::Pause,
    )
    .await
}

async fn resume(
    State(state): State<AppState>,
    Path(intake_id): Path<String>,
    Json(request): Json<RevisionRequest>,
) -> Result<Json<ChangeIntakeWorkbenchView>, AppError> {
    control_session(
        state,
        intake_id,
        request.expected_revision,
        ControlAction::Resume,
    )
    .await
}

async fn cancel(
    State(state): State<AppState>,
    Path(intake_id): Path<String>,
    Json(request): Json<RevisionRequest>,
) -> Result<Json<ChangeIntakeWorkbenchView>, AppError> {
    control_session(
        state,
        intake_id,
        request.expected_revision,
        ControlAction::Cancel,
    )
    .await
}

#[derive(Debug, Clone, Copy)]
enum ControlAction {
    Pause,
    Resume,
    Cancel,
}

async fn control_session(
    state: AppState,
    intake_id: String,
    expected_revision: i64,
    action: ControlAction,
) -> Result<Json<ChangeIntakeWorkbenchView>, AppError> {
    let service = ChangeIntakeService::new(state.db);
    let intake_id = ChangeIntakeSessionId::new(intake_id);
    match action {
        ControlAction::Pause => service.pause(&intake_id, expected_revision),
        ControlAction::Resume => service.resume(&intake_id, expected_revision),
        ControlAction::Cancel => service.cancel(&intake_id, expected_revision),
    }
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

async fn get_for_acceptance(
    State(state): State<AppState>,
    Path(acceptance_id): Path<String>,
) -> Result<Json<ChangeIntakeWorkbenchView>, AppError> {
    ChangeIntakeService::new(state.db)
        .workbench_for_acceptance(&AcceptanceId::new(acceptance_id))
        .map(Json)
        .map_err(map_change_intake_error)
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
    let technical_error = matches!(
        &error,
        ChangeIntakeServiceError::Serialization(_) | ChangeIntakeServiceError::Database(_)
    );
    let (status, code) = match &error {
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
        ChangeIntakeServiceError::RouteUnavailable => (
            StatusCode::UNPROCESSABLE_ENTITY,
            "change_intake_route_unavailable",
        ),
        ChangeIntakeServiceError::OverrideReasonRequired => (
            StatusCode::UNPROCESSABLE_ENTITY,
            "change_intake_override_reason_required",
        ),
        ChangeIntakeServiceError::DeliveryDispositionRequired => (
            StatusCode::UNPROCESSABLE_ENTITY,
            "change_intake_delivery_disposition_required",
        ),
        ChangeIntakeServiceError::ProposalStale => {
            (StatusCode::CONFLICT, "change_intake_proposal_stale")
        }
        ChangeIntakeServiceError::ConfirmationConflict => {
            (StatusCode::CONFLICT, "change_intake_confirmation_conflict")
        }
        ChangeIntakeServiceError::StateConflict => {
            (StatusCode::CONFLICT, "change_intake_state_conflict")
        }
        ChangeIntakeServiceError::MaterializingLocked => {
            (StatusCode::CONFLICT, "change_intake_materializing_locked")
        }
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
    let message = if technical_error {
        "变更受理服务暂时不可用，请稍后重试".to_string()
    } else {
        error.to_string()
    };
    AppError::coded(status, code, message)
}

fn map_materializer_error(error: ChangeIntakeMaterializerError) -> AppError {
    match error {
        ChangeIntakeMaterializerError::NotFound => AppError::coded(
            StatusCode::NOT_FOUND,
            "change_intake_not_found",
            error.to_string(),
        ),
        ChangeIntakeMaterializerError::Conflict
        | ChangeIntakeMaterializerError::RetryNotAllowed => AppError::coded(
            StatusCode::CONFLICT,
            "change_intake_materialization_conflict",
            error.to_string(),
        ),
        ChangeIntakeMaterializerError::Integrity(_) => AppError::coded(
            StatusCode::CONFLICT,
            "change_intake_materialization_failed",
            "变更受理物化完整性校验失败，请检查当前上下文后重试",
        ),
        ChangeIntakeMaterializerError::Database(_)
        | ChangeIntakeMaterializerError::Serialization(_) => AppError::coded(
            StatusCode::INTERNAL_SERVER_ERROR,
            "change_intake_internal_error",
            "变更受理服务暂时不可用，请稍后重试",
        ),
    }
}
