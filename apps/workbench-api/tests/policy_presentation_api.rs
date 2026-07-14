use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tempfile::TempDir;
use tower::ServiceExt;
use workbench_api::app::{build_router_with_state, AppState};
use workbench_api::db::Database;

const TOKEN: &str = "test-workbench-token";
const ORIGIN: &str = "http://127.0.0.1:5173";

#[test]
fn app_state_registers_all_packaged_chinese_presentations_idempotently() {
    let temp = tempfile::tempdir().unwrap();
    let database_path = temp.path().join("workbench.sqlite3");
    let db = Database::open(&database_path).unwrap();
    let _first = AppState::new(db, TOKEN.to_string(), ORIGIN.parse().unwrap()).unwrap();
    let reopened = Database::open(&database_path).unwrap();
    let _second = AppState::new(reopened, TOKEN.to_string(), ORIGIN.parse().unwrap()).unwrap();

    let connection = rusqlite::Connection::open(database_path).unwrap();
    let registered: Vec<(String, String, String)> = connection
        .prepare(
            "SELECT policy_id, policy_version, locale
             FROM system_policy_presentations
             ORDER BY policy_id",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();

    assert_eq!(
        registered,
        [
            (
                "system.acceptance".to_string(),
                "1.0.0".to_string(),
                "zh-CN".to_string(),
            ),
            (
                "system.change-intake".to_string(),
                "1.0.0".to_string(),
                "zh-CN".to_string(),
            ),
            (
                "system.demand-discovery".to_string(),
                "1.0.0".to_string(),
                "zh-CN".to_string(),
            ),
        ]
    );
}

#[tokio::test]
async fn policy_get_and_project_status_expose_the_exact_chinese_presentation_gate() {
    let fixture = ApiFixture::new();
    let policy = fixture
        .request(
            Method::GET,
            "/api/system-loop-policies/system.demand-discovery/versions/1.0.0?locale=zh-CN",
            None,
            Auth::None,
        )
        .await;
    assert_eq!(policy.status, StatusCode::OK, "{}", policy.body);
    assert_eq!(policy.body["policy_id"], "system.demand-discovery");
    assert_eq!(policy.body["presentation"]["reference"]["locale"], "zh-CN");
    assert_eq!(
        policy.body["presentation"]["reference"]["policy_hash"],
        policy.body["content_hash"]
    );
    assert!(policy.body["presentation"]["sections"]
        .as_object()
        .is_some_and(|sections| !sections.is_empty()));

    let project = fixture.create_project().await;
    let project_id = project.body["id"].as_str().unwrap();
    let status_uri = format!(
        "/api/projects/{project_id}/policy-acknowledgements?policy_id=system.demand-discovery&version=1.0.0&locale=zh-CN"
    );
    let before = fixture
        .request(Method::GET, &status_uri, None, Auth::None)
        .await;
    assert_eq!(before.status, StatusCode::OK, "{}", before.body);
    assert_eq!(before.body["acknowledged"], false);
    assert_eq!(before.body["presentation_acknowledged"], false);
    assert_eq!(
        before.body["presentation"]["presentation_hash"],
        policy.body["presentation"]["reference"]["presentation_hash"]
    );

    let machine_reference = json!({
        "policy_id": policy.body["policy_id"],
        "version": policy.body["version"],
        "content_hash": policy.body["content_hash"],
    });
    let machine_ack = fixture
        .request(
            Method::POST,
            &format!("/api/projects/{project_id}/policy-acknowledgements"),
            Some(machine_reference),
            Auth::Valid,
        )
        .await;
    assert_eq!(
        machine_ack.status,
        StatusCode::CREATED,
        "{}",
        machine_ack.body
    );

    let presentation_reference = policy.body["presentation"]["reference"].clone();
    let presentation_ack = fixture
        .request(
            Method::POST,
            &format!("/api/projects/{project_id}/policy-presentation-acknowledgements"),
            Some(presentation_reference.clone()),
            Auth::Valid,
        )
        .await;
    assert_eq!(
        presentation_ack.status,
        StatusCode::CREATED,
        "{}",
        presentation_ack.body
    );
    let repeated = fixture
        .request(
            Method::POST,
            &format!("/api/projects/{project_id}/policy-presentation-acknowledgements"),
            Some(presentation_reference),
            Auth::Valid,
        )
        .await;
    assert_eq!(repeated.status, StatusCode::CREATED);
    assert_eq!(repeated.body["id"], presentation_ack.body["id"]);

    let after = fixture
        .request(Method::GET, &status_uri, None, Auth::None)
        .await;
    assert_eq!(after.body["acknowledged"], true);
    assert_eq!(after.body["presentation_acknowledged"], true);
    assert_eq!(
        after.body["presentation_acknowledgement"]["id"],
        presentation_ack.body["id"]
    );
}

#[tokio::test]
async fn presentation_acknowledgement_rejects_stale_identity_and_unauthorized_writes() {
    let fixture = ApiFixture::new();
    let project = fixture.create_project().await;
    let project_id = project.body["id"].as_str().unwrap();
    let policy = fixture
        .request(
            Method::GET,
            "/api/system-loop-policies/system.acceptance/versions/1.0.0?locale=zh-CN",
            None,
            Auth::None,
        )
        .await;
    let uri = format!("/api/projects/{project_id}/policy-presentation-acknowledgements");
    let mut stale = policy.body["presentation"]["reference"].clone();
    stale["presentation_hash"] = json!("stale");

    let rejected = fixture
        .request(Method::POST, &uri, Some(stale.clone()), Auth::Valid)
        .await;
    assert_eq!(rejected.status, StatusCode::CONFLICT);
    let missing_auth = fixture
        .request(Method::POST, &uri, Some(stale.clone()), Auth::None)
        .await;
    assert_eq!(missing_auth.status, StatusCode::UNAUTHORIZED);
    let wrong_origin = fixture
        .request(Method::POST, &uri, Some(stale), Auth::WrongOrigin)
        .await;
    assert_eq!(wrong_origin.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn project_dual_acknowledgement_status_survives_database_restart() {
    let temp = tempfile::tempdir().unwrap();
    let project_root = temp.path().join("target-project");
    std::fs::create_dir(&project_root).unwrap();
    let database_path = temp.path().join("workbench.sqlite3");
    let first_state = AppState::new(
        Database::open(&database_path).unwrap(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
    )
    .unwrap();
    let first_router = build_router_with_state(first_state);
    let project = request(
        &first_router,
        Method::POST,
        "/api/projects",
        Some(json!({
            "name": "Restart Demo",
            "root_path": project_root.to_string_lossy(),
        })),
        Auth::Valid,
    )
    .await;
    let project_id = project.body["id"].as_str().unwrap();
    let policy = request(
        &first_router,
        Method::GET,
        "/api/system-loop-policies/system.change-intake/versions/1.0.0?locale=zh-CN",
        None,
        Auth::None,
    )
    .await;
    request(
        &first_router,
        Method::POST,
        &format!("/api/projects/{project_id}/policy-acknowledgements"),
        Some(json!({
            "policy_id": policy.body["policy_id"],
            "version": policy.body["version"],
            "content_hash": policy.body["content_hash"],
        })),
        Auth::Valid,
    )
    .await;
    request(
        &first_router,
        Method::POST,
        &format!("/api/projects/{project_id}/policy-presentation-acknowledgements"),
        Some(policy.body["presentation"]["reference"].clone()),
        Auth::Valid,
    )
    .await;
    drop(first_router);

    let reopened_state = AppState::new(
        Database::open(&database_path).unwrap(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
    )
    .unwrap();
    let reopened_router = build_router_with_state(reopened_state);
    let status = request(
        &reopened_router,
        Method::GET,
        &format!(
            "/api/projects/{project_id}/policy-acknowledgements?policy_id=system.change-intake&version=1.0.0&locale=zh-CN"
        ),
        None,
        Auth::None,
    )
    .await;

    assert_eq!(status.status, StatusCode::OK, "{}", status.body);
    assert_eq!(status.body["acknowledged"], true);
    assert_eq!(status.body["presentation_acknowledged"], true);
}

#[tokio::test]
async fn policy_get_fails_closed_when_registered_sections_drift_from_the_bundle() {
    let temp = tempfile::tempdir().unwrap();
    let database_path = temp.path().join("workbench.sqlite3");
    let state = AppState::new(
        Database::open(&database_path).unwrap(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
    )
    .unwrap();
    let router = build_router_with_state(state);
    rusqlite::Connection::open(database_path)
        .unwrap()
        .execute(
            "UPDATE system_policy_presentations
             SET sections_json = '{\"title\":\"tampered\"}'
             WHERE policy_id = 'system.acceptance' AND locale = 'zh-CN'",
            [],
        )
        .unwrap();

    let response = request(
        &router,
        Method::GET,
        "/api/system-loop-policies/system.acceptance/versions/1.0.0?locale=zh-CN",
        None,
        Auth::None,
    )
    .await;

    assert_eq!(response.status, StatusCode::INTERNAL_SERVER_ERROR);
}

#[derive(Clone, Copy)]
enum Auth {
    None,
    Valid,
    WrongOrigin,
}

struct ApiFixture {
    router: axum::Router,
    project_root: std::path::PathBuf,
    _temp: TempDir,
}

impl ApiFixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let project_root = temp.path().join("target-project");
        std::fs::create_dir(&project_root).unwrap();
        let state = AppState::new(
            Database::open_in_memory().unwrap(),
            TOKEN.to_string(),
            ORIGIN.parse().unwrap(),
        )
        .unwrap();
        Self {
            router: build_router_with_state(state),
            project_root,
            _temp: temp,
        }
    }

    async fn create_project(&self) -> ApiResponse {
        self.request(
            Method::POST,
            "/api/projects",
            Some(json!({
                "name": "Presentation Demo",
                "root_path": self.project_root.to_string_lossy(),
            })),
            Auth::Valid,
        )
        .await
    }

    async fn request(
        &self,
        method: Method,
        uri: &str,
        body: Option<Value>,
        auth: Auth,
    ) -> ApiResponse {
        request(&self.router, method, uri, body, auth).await
    }
}

async fn request(
    router: &axum::Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
    auth: Auth,
) -> ApiResponse {
    let mut request = Request::builder().method(method).uri(uri);
    match auth {
        Auth::None => {}
        Auth::Valid => {
            request = request
                .header(header::ORIGIN, ORIGIN)
                .header("x-workbench-token", TOKEN);
        }
        Auth::WrongOrigin => {
            request = request
                .header(header::ORIGIN, "http://localhost:9999")
                .header("x-workbench-token", TOKEN);
        }
    }
    let body = match body {
        Some(body) => {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(serde_json::to_vec(&body).unwrap())
        }
        None => Body::empty(),
    };
    let response = router
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    ApiResponse { status, body }
}

struct ApiResponse {
    status: StatusCode,
    body: Value,
}
