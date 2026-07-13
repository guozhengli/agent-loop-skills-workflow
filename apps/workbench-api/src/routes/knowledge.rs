use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};

use crate::app::AppState;
use crate::domain::ids::KnowledgeCandidateId;
use crate::error::AppError;
use crate::services::knowledge_service::{
    KnowledgeFeedbackRequest, KnowledgeFeedbackResult, KnowledgeService, KnowledgeServiceError,
};

pub fn router() -> Router<AppState> {
    Router::new().route(
        "/api/knowledge-candidates/:candidate_id/feedback",
        post(record_feedback),
    )
}

async fn record_feedback(
    State(state): State<AppState>,
    Path(candidate_id): Path<String>,
    Json(request): Json<KnowledgeFeedbackRequest>,
) -> Result<Json<KnowledgeFeedbackResult>, AppError> {
    tokio::task::spawn_blocking(move || {
        KnowledgeService::new(state.db)
            .record_feedback(&KnowledgeCandidateId::new(candidate_id), request)
    })
    .await
    .map_err(|_| AppError::Internal)?
    .map(Json)
    .map_err(map_knowledge_error)
}

fn map_knowledge_error(error: KnowledgeServiceError) -> AppError {
    match error {
        KnowledgeServiceError::NotFound => AppError::NotFound,
        KnowledgeServiceError::Unprocessable(message) => AppError::Unprocessable(message),
        KnowledgeServiceError::Conflict(message) => AppError::Conflict(message),
        KnowledgeServiceError::Database(_) => AppError::Internal,
    }
}
