use axum::body::Body;
use axum::extract::{Extension, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::Router;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;
use uuid::Uuid;

use crate::agent::change_intake_advisor::ChangeIntakeAdvisor;
use crate::agent::codex_change_intake::{
    CodexCliChangeIntakeAdvisor, CodexCliChangeIntakeAdvisorConfig,
};
use crate::db::repositories::{SystemLoopPolicyRepository, SystemPolicyPresentationRepository};
use crate::db::Database;
use crate::error::AppError;
use crate::orchestration::runtime::{
    ProductionTaskRuntimeFactory, RuntimeError, TaskExecutionRuntime, TaskRuntimeFactory,
};
use crate::orchestration::runtime_recovery::{reconcile_startup, RuntimeRecoveryReport};
use crate::policies::presentation::{bundled_presentations, PresentationLoadError};
use crate::policies::registry::{bundled_policies, PolicyRegistryError};
use crate::routes;

#[derive(Clone)]
pub struct AppState {
    pub db: Database,
    pub runtime: TaskExecutionRuntime,
    pub recovery_report: RuntimeRecoveryReport,
    pub change_intake_advisor: Arc<dyn ChangeIntakeAdvisor>,
    write_token: String,
    web_origin: HeaderValue,
}

impl AppState {
    pub fn new(
        db: Database,
        write_token: String,
        web_origin: HeaderValue,
    ) -> Result<Self, AppStateError> {
        let factory = Arc::new(ProductionTaskRuntimeFactory::new(db.clone()));
        Self::with_runtime_factory(db, write_token, web_origin, factory)
    }

    pub fn new_reconciled(
        db: Database,
        write_token: String,
        web_origin: HeaderValue,
    ) -> Result<Self, AppStateError> {
        let factory = Arc::new(ProductionTaskRuntimeFactory::new(db.clone()));
        Self::with_runtime_factory_reconciled(db, write_token, web_origin, factory)
    }

    pub fn with_runtime_factory(
        db: Database,
        write_token: String,
        web_origin: HeaderValue,
        factory: Arc<dyn TaskRuntimeFactory>,
    ) -> Result<Self, AppStateError> {
        let advisor = Arc::new(CodexCliChangeIntakeAdvisor::new(
            CodexCliChangeIntakeAdvisorConfig::default(),
        ));
        Self::with_runtime_factory_and_change_intake_advisor(
            db,
            write_token,
            web_origin,
            factory,
            advisor,
        )
    }

    pub fn with_change_intake_advisor(
        db: Database,
        write_token: String,
        web_origin: HeaderValue,
        advisor: Arc<dyn ChangeIntakeAdvisor>,
    ) -> Result<Self, AppStateError> {
        let factory = Arc::new(ProductionTaskRuntimeFactory::new(db.clone()));
        Self::with_runtime_factory_and_change_intake_advisor(
            db,
            write_token,
            web_origin,
            factory,
            advisor,
        )
    }

    pub fn with_runtime_factory_and_change_intake_advisor(
        db: Database,
        write_token: String,
        web_origin: HeaderValue,
        factory: Arc<dyn TaskRuntimeFactory>,
        change_intake_advisor: Arc<dyn ChangeIntakeAdvisor>,
    ) -> Result<Self, AppStateError> {
        let policies = SystemLoopPolicyRepository::new(db.clone());
        for policy in bundled_policies()? {
            policies.upsert(&policy)?;
        }
        let presentations = SystemPolicyPresentationRepository::new(db.clone());
        for presentation in bundled_presentations()? {
            presentations.upsert(&presentation)?;
        }
        let runtime = TaskExecutionRuntime::new(db.clone(), factory);
        Ok(Self {
            runtime,
            change_intake_advisor,
            recovery_report: RuntimeRecoveryReport::default(),
            db,
            write_token,
            web_origin,
        })
    }

    pub fn with_runtime_factory_reconciled(
        db: Database,
        write_token: String,
        web_origin: HeaderValue,
        factory: Arc<dyn TaskRuntimeFactory>,
    ) -> Result<Self, AppStateError> {
        let mut state = Self::with_runtime_factory(db, write_token, web_origin, factory)?;
        state.recovery_report = reconcile_startup(&state.runtime)?;
        Ok(state)
    }

    pub fn authorize_browser_command(&self, headers: &HeaderMap) -> Result<(), AppError> {
        self.authorize_browser_session(headers)?;
        if headers.get(header::ORIGIN) != Some(&self.web_origin) {
            return Err(AppError::Forbidden);
        }
        Ok(())
    }

    pub fn authorize_browser_session(&self, headers: &HeaderMap) -> Result<(), AppError> {
        let token = headers
            .get("x-workbench-token")
            .and_then(|value| value.to_str().ok());
        if token != Some(self.write_token.as_str()) {
            return Err(AppError::Unauthorized);
        }
        let origin = headers.get(header::ORIGIN);
        if origin.is_some_and(|origin| origin != self.web_origin) {
            return Err(AppError::Forbidden);
        }
        Ok(())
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
    build_router_with_state_and_static_web(state, None)
}

pub fn build_router_with_state_and_static_web(
    state: AppState,
    static_web_dir: Option<PathBuf>,
) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(state.web_origin.clone())
        .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
        .allow_headers([
            header::CONTENT_TYPE,
            header::HeaderName::from_static("x-workbench-token"),
        ]);

    let router = Router::new()
        .merge(routes::router())
        .with_state(state.clone())
        .layer(cors)
        .layer(middleware::from_fn_with_state(
            state,
            enforce_request_authorization,
        ))
        .layer(TraceLayer::new_for_http());

    match static_web_dir {
        Some(root) => router
            .fallback(static_web_fallback)
            .layer(Extension(StaticWebRoot(Arc::new(root)))),
        None => router,
    }
}

#[derive(Clone)]
struct StaticWebRoot(Arc<PathBuf>);

async fn static_web_fallback(
    method: Method,
    uri: Uri,
    Extension(root): Extension<StaticWebRoot>,
) -> Response {
    if !matches!(method, Method::GET | Method::HEAD)
        || uri.path() == "/api"
        || uri.path().starts_with("/api/")
    {
        return StatusCode::NOT_FOUND.into_response();
    }

    let relative_path = match safe_relative_path(uri.path()) {
        Some(path) => path,
        None => return StatusCode::NOT_FOUND.into_response(),
    };
    let response = match read_static_file(&root.0, &relative_path).await {
        Some((path, contents)) => static_file_response(&path, contents),
        None if !relative_path.starts_with("assets") => {
            match read_static_file(&root.0, Path::new("index.html")).await {
                Some((path, contents)) => static_file_response(&path, contents),
                None => StatusCode::NOT_FOUND.into_response(),
            }
        }
        None => StatusCode::NOT_FOUND.into_response(),
    };

    if method == Method::HEAD {
        let (parts, _) = response.into_parts();
        Response::from_parts(parts, Body::empty())
    } else {
        response
    }
}

async fn read_static_file(root: &Path, relative_path: &Path) -> Option<(PathBuf, Vec<u8>)> {
    let canonical_root = tokio::fs::canonicalize(root).await.ok()?;
    let canonical_path = tokio::fs::canonicalize(root.join(relative_path))
        .await
        .ok()?;
    if !canonical_path.starts_with(&canonical_root) {
        return None;
    }
    let contents = tokio::fs::read(&canonical_path).await.ok()?;
    Some((canonical_path, contents))
}

fn safe_relative_path(uri_path: &str) -> Option<PathBuf> {
    let path = uri_path.trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    let relative = Path::new(path);
    if relative
        .components()
        .all(|component| matches!(component, Component::Normal(_)))
    {
        Some(relative.to_path_buf())
    } else {
        None
    }
}

fn static_file_response(path: &Path, contents: Vec<u8>) -> Response {
    let content_type = match path.extension().and_then(|extension| extension.to_str()) {
        Some("css") => "text/css; charset=utf-8",
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("woff") => "font/woff",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    };
    (
        [(header::CONTENT_TYPE, HeaderValue::from_static(content_type))],
        contents,
    )
        .into_response()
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

    state.authorize_browser_command(request.headers())?;
    Ok(next.run(request).await)
}

#[derive(Debug, thiserror::Error)]
pub enum AppStateError {
    #[error(transparent)]
    Database(#[from] crate::db::DbError),
    #[error(transparent)]
    Policy(#[from] PolicyRegistryError),
    #[error(transparent)]
    Presentation(#[from] PresentationLoadError),
    #[error(transparent)]
    Runtime(#[from] RuntimeError),
}
