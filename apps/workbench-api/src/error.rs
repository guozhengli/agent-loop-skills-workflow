use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;
use serde_json::Value;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("resource not found")]
    NotFound,
    #[error("invalid request: {0}")]
    InvalidRequest(String),
    #[error("unprocessable request: {0}")]
    Unprocessable(String),
    #[error("workbench token is missing or invalid")]
    Unauthorized,
    #[error("request origin is not authorized")]
    Forbidden,
    #[error("workflow precondition failed: {0}")]
    Conflict(String),
    #[error("workflow precondition failed: {message}")]
    ConflictWithDetails { message: String, details: Value },
    #[error("internal workbench error")]
    Internal,
    #[error("{message}")]
    Coded {
        status: StatusCode,
        code: &'static str,
        message: String,
        details: Option<Value>,
    },
}

impl AppError {
    pub fn coded(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self::Coded {
            status,
            code,
            message: message.into(),
            details: None,
        }
    }
}

#[derive(Debug, Serialize)]
struct ErrorResponse {
    code: &'static str,
    error: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    details: Option<Value>,
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = match &self {
            AppError::NotFound => StatusCode::NOT_FOUND,
            AppError::InvalidRequest(_) => StatusCode::BAD_REQUEST,
            AppError::Unprocessable(_) => StatusCode::UNPROCESSABLE_ENTITY,
            AppError::Unauthorized => StatusCode::UNAUTHORIZED,
            AppError::Forbidden => StatusCode::FORBIDDEN,
            AppError::Conflict(_) | AppError::ConflictWithDetails { .. } => StatusCode::CONFLICT,
            AppError::Internal => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::Coded { status, .. } => *status,
        };

        let details = match &self {
            AppError::ConflictWithDetails { details, .. } => Some(details.clone()),
            AppError::Coded { details, .. } => details.clone(),
            _ => None,
        };
        let code = match &self {
            AppError::NotFound => "not_found",
            AppError::InvalidRequest(_) => "invalid_request",
            AppError::Unprocessable(_) => "unprocessable_request",
            AppError::Unauthorized => "unauthorized",
            AppError::Forbidden => "forbidden",
            AppError::Conflict(_) | AppError::ConflictWithDetails { .. } => "conflict",
            AppError::Internal => "internal_error",
            AppError::Coded { code, .. } => code,
        };
        let body = Json(ErrorResponse {
            code,
            error: self.to_string(),
            details,
        });

        (status, body).into_response()
    }
}
