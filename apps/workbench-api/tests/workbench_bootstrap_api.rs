use axum::body::Body;
use axum::http::{header, HeaderMap, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tempfile::TempDir;
use tower::ServiceExt;
use workbench_api::app::{build_router_with_state, AppState};
use workbench_api::db::Database;

const TOKEN: &str = "test-workbench-token";
const ORIGIN: &str = "http://127.0.0.1:5173";

#[tokio::test]
async fn bootstrap_api_creates_a_guarded_discovery_workbench_snapshot() {
    let fixture = ApiFixture::new();

    let policy = fixture
        .json_request(
            Method::GET,
            "/api/system-loop-policies/system.demand-discovery/versions/1.0.0",
            None,
            false,
        )
        .await;
    assert_eq!(policy.status, StatusCode::OK);
    assert_eq!(policy.body["policy_id"], "system.demand-discovery");
    assert_eq!(policy.body["version"], "1.0.0");
    assert_eq!(policy.body["allow_project_execution"], false);

    let project = fixture
        .json_request(
            Method::POST,
            "/api/projects",
            Some(json!({
                "name": "Demo",
                "root_path": fixture.project_root.to_string_lossy(),
            })),
            true,
        )
        .await;
    assert_eq!(project.status, StatusCode::CREATED, "{}", project.body);
    let project_id = project.body["id"].as_str().unwrap();
    assert_eq!(
        project.body["root_path"],
        fixture
            .project_root
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .as_ref()
    );

    let acknowledgement_status = fixture
        .json_request(
            Method::GET,
            &format!("/api/projects/{project_id}/policy-acknowledgements"),
            None,
            false,
        )
        .await;
    assert_eq!(acknowledgement_status.status, StatusCode::OK);
    assert_eq!(acknowledgement_status.body["acknowledged"], false);
    assert_eq!(
        acknowledgement_status.body["presentation_acknowledged"],
        false
    );

    let acknowledgement = fixture
        .json_request(
            Method::POST,
            &format!("/api/projects/{project_id}/policy-acknowledgements"),
            Some(json!({
                "policy_id": policy.body["policy_id"],
                "version": policy.body["version"],
                "content_hash": policy.body["content_hash"],
            })),
            true,
        )
        .await;
    assert_eq!(
        acknowledgement.status,
        StatusCode::CREATED,
        "{}",
        acknowledgement.body
    );

    let acknowledgement_status = fixture
        .json_request(
            Method::GET,
            &format!("/api/projects/{project_id}/policy-acknowledgements"),
            None,
            false,
        )
        .await;
    assert_eq!(acknowledgement_status.body["acknowledged"], true);
    assert_eq!(
        acknowledgement_status.body["presentation_acknowledged"],
        false
    );
    assert_eq!(
        acknowledgement_status.body["acknowledgement"]["id"],
        acknowledgement.body["id"]
    );

    let demand = fixture
        .json_request(
            Method::POST,
            &format!("/api/projects/{project_id}/demands"),
            Some(json!({
                "title": "Vague local workbench request",
                "raw_text": "Make the development loop more autonomous without drifting.",
            })),
            true,
        )
        .await;
    assert_eq!(demand.status, StatusCode::CREATED, "{}", demand.body);
    assert_eq!(demand.body["status"], "draft");
    let demand_id = demand.body["id"].as_str().unwrap();

    let missing_presentation_gate = fixture
        .json_request(
            Method::POST,
            &format!("/api/demands/{demand_id}/discovery-sessions"),
            Some(json!({
                "policy_id": policy.body["policy_id"],
                "version": policy.body["version"],
                "content_hash": policy.body["content_hash"],
            })),
            true,
        )
        .await;
    assert_eq!(
        missing_presentation_gate.status,
        StatusCode::CONFLICT,
        "{}",
        missing_presentation_gate.body
    );

    let presentation_acknowledgement = fixture
        .json_request(
            Method::POST,
            &format!("/api/projects/{project_id}/policy-presentation-acknowledgements"),
            Some(policy.body["presentation"]["reference"].clone()),
            true,
        )
        .await;
    assert_eq!(
        presentation_acknowledgement.status,
        StatusCode::CREATED,
        "{}",
        presentation_acknowledgement.body
    );

    let demands = fixture
        .json_request(
            Method::GET,
            &format!("/api/projects/{project_id}/demands"),
            None,
            false,
        )
        .await;
    assert_eq!(demands.status, StatusCode::OK);
    assert_eq!(demands.body.as_array().unwrap().len(), 1);
    assert_eq!(demands.body[0]["id"], demand_id);

    let session = fixture
        .json_request(
            Method::POST,
            &format!("/api/demands/{demand_id}/discovery-sessions"),
            Some(json!({
                "policy_id": policy.body["policy_id"],
                "version": policy.body["version"],
                "content_hash": policy.body["content_hash"],
            })),
            true,
        )
        .await;
    assert_eq!(session.status, StatusCode::CREATED, "{}", session.body);
    assert_eq!(session.body["status"], "created");
    assert_eq!(session.body["presentation"]["locale"], "zh-CN");
    assert_eq!(
        session.body["presentation_acknowledgement_id"],
        presentation_acknowledgement.body["id"]
    );
    let session_id = session.body["id"].as_str().unwrap();

    let latest_session = fixture
        .json_request(
            Method::GET,
            &format!("/api/demands/{demand_id}/discovery-sessions/latest"),
            None,
            false,
        )
        .await;
    assert_eq!(latest_session.status, StatusCode::OK);
    assert_eq!(latest_session.body["session"]["id"], session_id);

    let snapshot = fixture
        .json_request(
            Method::GET,
            &format!("/api/discovery-sessions/{session_id}"),
            None,
            false,
        )
        .await;
    assert_eq!(snapshot.status, StatusCode::OK, "{}", snapshot.body);
    assert_eq!(snapshot.body["session"]["id"], session_id);
    assert_eq!(snapshot.body["demand"]["id"], demand_id);
    assert_eq!(snapshot.body["execution_allowed"], false);
    assert_eq!(snapshot.body["domains"].as_array().unwrap().len(), 11);
    assert!(snapshot.body["domains"]
        .as_array()
        .unwrap()
        .iter()
        .all(|domain| domain["status"] == "unresolved"));
    assert_eq!(
        snapshot.body["readiness_gates"].as_array().unwrap().len(),
        8
    );
    assert!(snapshot.body["readiness_gates"]
        .as_array()
        .unwrap()
        .iter()
        .all(|gate| gate["passed"] == false));
    assert_eq!(snapshot.body["open_decision_count"], 0);
    assert_eq!(
        snapshot.body["confirmations"]["policy_acknowledgement"],
        true
    );
    assert_eq!(snapshot.body["confirmations"]["scope_confirmation"], false);

    let demand_dir = fixture.project_root.join(".ai-dev/demands").join(demand_id);
    assert!(demand_dir.join("demand.md").is_file());
    assert!(demand_dir.join("source-of-truth-draft/PRD.md").is_file());
}

#[tokio::test]
async fn state_changing_requests_require_the_configured_origin_and_token() {
    let fixture = ApiFixture::new();
    let body = json!({
        "name": "Rejected",
        "root_path": fixture.project_root.to_string_lossy(),
    });

    let missing_auth = fixture
        .raw_request(
            Method::POST,
            "/api/projects",
            Some(body.clone()),
            None,
            None,
        )
        .await;
    assert_eq!(missing_auth.status, StatusCode::UNAUTHORIZED);

    let wrong_origin = fixture
        .raw_request(
            Method::POST,
            "/api/projects",
            Some(body.clone()),
            Some("http://localhost:9999"),
            Some(TOKEN),
        )
        .await;
    assert_eq!(wrong_origin.status, StatusCode::FORBIDDEN);

    let wrong_token = fixture
        .raw_request(
            Method::POST,
            "/api/projects",
            Some(body),
            Some(ORIGIN),
            Some("wrong-token"),
        )
        .await;
    assert_eq!(wrong_token.status, StatusCode::UNAUTHORIZED);

    let projects = fixture
        .json_request(Method::GET, "/api/projects", None, false)
        .await;
    assert_eq!(projects.status, StatusCode::OK);
    assert_eq!(projects.body.as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn cors_preflight_authorizes_only_the_configured_workbench_origin() {
    let fixture = ApiFixture::new();

    let allowed = fixture.preflight_request("/api/projects", ORIGIN).await;
    assert_eq!(allowed.status, StatusCode::OK);
    assert_eq!(
        allowed.headers.get(header::ACCESS_CONTROL_ALLOW_ORIGIN),
        Some(&ORIGIN.parse().unwrap())
    );

    let rejected = fixture
        .preflight_request("/api/projects", "http://localhost:9999")
        .await;
    assert!(rejected
        .headers
        .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
        .is_none());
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

    async fn json_request(
        &self,
        method: Method,
        uri: &str,
        body: Option<Value>,
        authenticated: bool,
    ) -> ApiResponse {
        self.raw_request(
            method,
            uri,
            body,
            authenticated.then_some(ORIGIN),
            authenticated.then_some(TOKEN),
        )
        .await
    }

    async fn raw_request(
        &self,
        method: Method,
        uri: &str,
        body: Option<Value>,
        origin: Option<&str>,
        token: Option<&str>,
    ) -> ApiResponse {
        let mut request = Request::builder().method(method).uri(uri);
        if let Some(origin) = origin {
            request = request.header(header::ORIGIN, origin);
        }
        if let Some(token) = token {
            request = request.header("x-workbench-token", token);
        }
        let body = match body {
            Some(body) => {
                request = request.header(header::CONTENT_TYPE, "application/json");
                Body::from(serde_json::to_vec(&body).unwrap())
            }
            None => Body::empty(),
        };
        let response = self
            .router
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        ApiResponse {
            status,
            headers,
            body,
        }
    }

    async fn preflight_request(&self, uri: &str, origin: &str) -> ApiResponse {
        let response = self
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::OPTIONS)
                    .uri(uri)
                    .header(header::ORIGIN, origin)
                    .header(header::ACCESS_CONTROL_REQUEST_METHOD, Method::POST.as_str())
                    .header(
                        header::ACCESS_CONTROL_REQUEST_HEADERS,
                        "content-type,x-workbench-token",
                    )
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        ApiResponse {
            status: response.status(),
            headers: response.headers().clone(),
            body: Value::Null,
        }
    }
}

struct ApiResponse {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}
