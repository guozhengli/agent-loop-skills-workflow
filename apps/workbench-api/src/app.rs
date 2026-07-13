use axum::extract::{Request, State};
use axum::http::{header, HeaderValue, Method};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::Router;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;
use uuid::Uuid;

use crate::db::repositories::SystemLoopPolicyRepository;
use crate::db::Database;
use crate::error::AppError;
use crate::policies::registry::{bundled_policies, PolicyRegistryError};
use crate::routes;
use crate::services::evidence_service::{EvidenceService, EvidenceServiceError};

#[derive(Clone)]
pub struct AppState {
    pub db: Database,
    write_token: String,
    web_origin: HeaderValue,
}

impl AppState {
    pub fn new(
        db: Database,
        write_token: String,
        web_origin: HeaderValue,
    ) -> Result<Self, AppStateError> {
        let policies = SystemLoopPolicyRepository::new(db.clone());
        for policy in bundled_policies()? {
            policies.upsert(&policy)?;
        }
        EvidenceService::new(db.clone()).audit_passed_runs()?;
        Ok(Self {
            db,
            write_token,
            web_origin,
        })
    }
}

pub fn build_router() -> Router {
    let state = AppState::new(
        Database::open_in_memory().expect("in-memory workbench database should initialize"),
        Uuid::new_v4().simple().to_string(),
        HeaderValue::from_static("http://127.0.0.1:5173"),
    )
    .expect("default workbench state should initialize");
    build_router_with_state(state)
}

pub fn build_router_with_state(state: AppState) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(state.web_origin.clone())
        .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
        .allow_headers([
            header::CONTENT_TYPE,
            header::HeaderName::from_static("x-workbench-token"),
        ]);

    Router::new()
        .merge(routes::router())
        .with_state(state.clone())
        .layer(cors)
        .layer(middleware::from_fn_with_state(
            state,
            enforce_request_authorization,
        ))
        .layer(TraceLayer::new_for_http())
}

async fn enforce_request_authorization(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response, AppError> {
    let origin = request.headers().get(header::ORIGIN);
    if origin.is_some_and(|origin| origin != state.web_origin) {
        return Err(AppError::Forbidden);
    }
    if matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    ) {
        return Ok(next.run(request).await);
    }

    let token = request
        .headers()
        .get("x-workbench-token")
        .and_then(|value| value.to_str().ok());
    if token != Some(state.write_token.as_str()) {
        return Err(AppError::Unauthorized);
    }
    if origin.is_none() {
        return Err(AppError::Forbidden);
    }
    Ok(next.run(request).await)
}

#[derive(Debug, thiserror::Error)]
pub enum AppStateError {
    #[error(transparent)]
    Database(#[from] crate::db::DbError),
    #[error(transparent)]
    Policy(#[from] PolicyRegistryError),
    #[error(transparent)]
    Evidence(#[from] EvidenceServiceError),
}
