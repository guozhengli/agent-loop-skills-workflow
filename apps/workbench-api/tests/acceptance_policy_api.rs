use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tempfile::TempDir;
use tower::ServiceExt;
use workbench_api::app::{build_router_with_state, AppState};
use workbench_api::db::Database;
use workbench_api::policies::acceptance::{bundled_rules, parse_and_validate_rules};
use workbench_api::policies::registry::{bundled_policies, bundled_policy};

const TOKEN: &str = "test-workbench-token";
const ORIGIN: &str = "http://127.0.0.1:5173";

#[test]
fn bundled_acceptance_policy_matches_the_fixed_security_contract() {
    let rules = bundled_rules().unwrap();

    assert_eq!(rules.authority, ["planning_read", "planning_write"]);
    assert!(!rules.allow_project_execution);
    assert_eq!(rules.allowed_decisions, ["accepted", "change_requested"]);
    assert_eq!(
        rules.required_inputs,
        [
            "passed_run",
            "current_immutable_bindings",
            "change_summary",
            "reviewer_result",
            "required_evidence",
        ]
    );
    assert_eq!(
        rules.required_presentation,
        [
            "criterion_status",
            "verification_evidence",
            "changed_files",
            "reviewer_findings",
            "unresolved_limitations",
        ]
    );
    assert_eq!(
        rules.allowed_operations,
        [
            "read_acceptance_evidence",
            "record_policy_acknowledgement",
            "record_acceptance_decision",
            "write_acceptance_audit",
            "create_knowledge_candidate",
            "record_knowledge_feedback",
        ]
    );
    assert_eq!(
        rules.forbidden_operations,
        [
            "write_product_file",
            "execute_project_command",
            "start_task_run",
            "change_source_of_truth",
            "change_loop_contract",
            "read_secret",
            "confirm_on_behalf_of_user",
            "hide_required_evidence",
        ]
    );
    assert_eq!(rules.required_outputs, ["acceptance_record"]);
    assert_eq!(
        rules.success_requires,
        [
            "explicit_user_decision",
            "current_binding_integrity",
            "complete_evidence_manifest",
            "independent_checker_approval",
        ]
    );
    assert_eq!(
        rules.stop_conditions,
        [
            "decision_recorded",
            "stale_binding_detected",
            "evidence_incomplete",
            "conflicting_prior_decision",
        ]
    );
    assert_eq!(
        rules.violation_conditions,
        [
            "product_file_mutation_attempted",
            "task_execution_attempted",
            "project_command_execution_attempted",
            "contract_weakening_attempted",
            "inferred_user_approval_attempted",
            "required_evidence_omission_attempted",
        ]
    );
    assert_eq!(
        rules.violation_response,
        ["block_action", "preserve_passed_run"]
    );
}

#[test]
fn acceptance_policy_hash_is_stable_and_registry_contains_all_policies() {
    let acceptance = bundled_policy("system.acceptance", "1.0.0")
        .unwrap()
        .unwrap();
    let repeated = bundled_policy("system.acceptance", "1.0.0")
        .unwrap()
        .unwrap();
    assert_eq!(acceptance.policy.content_hash, repeated.policy.content_hash);
    assert_eq!(acceptance.policy.policy_id, "system.acceptance");
    assert_eq!(acceptance.policy.version, "1.0.0");
    assert!(!acceptance.allow_project_execution);

    let policies = bundled_policies().unwrap();
    assert_eq!(policies.len(), 3);
    assert!(policies.iter().any(|policy| {
        policy.policy_id == "system.demand-discovery" && policy.version == "1.0.0"
    }));
    assert!(policies.iter().any(|policy| policy == &acceptance.policy));
    assert!(policies
        .iter()
        .any(|policy| { policy.policy_id == "system.change-intake" && policy.version == "1.0.0" }));
}

#[test]
fn app_state_registers_all_packaged_policies() {
    let temp = tempfile::tempdir().unwrap();
    let database_path = temp.path().join("workbench.sqlite3");
    let db = Database::open(&database_path).unwrap();
    let _state = AppState::new(db, TOKEN.to_string(), ORIGIN.parse().unwrap()).unwrap();
    let connection = rusqlite::Connection::open(database_path).unwrap();
    let registered: Vec<(String, String)> = connection
        .prepare("SELECT policy_id, version FROM system_loop_policies ORDER BY policy_id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();

    assert_eq!(
        registered,
        [
            ("system.acceptance".to_string(), "1.0.0".to_string()),
            ("system.change-intake".to_string(), "1.0.0".to_string()),
            ("system.demand-discovery".to_string(), "1.0.0".to_string()),
        ]
    );
}

#[test]
fn acceptance_runtime_validation_rejects_security_relevant_list_changes() {
    let packaged: Value = serde_json::from_str(include_str!(
        "../../../docs/contracts/ACCEPTANCE_LOOP_CONTRACT_V1.json"
    ))
    .unwrap();

    for field in [
        "authority",
        "allowed_decisions",
        "required_inputs",
        "required_presentation",
        "allowed_operations",
        "forbidden_operations",
        "required_outputs",
        "success_requires",
        "stop_conditions",
        "violation_conditions",
        "violation_response",
    ] {
        let mut changed = packaged.clone();
        changed[field]
            .as_array_mut()
            .unwrap()
            .push(json!("tampered"));
        assert!(
            parse_and_validate_rules(&serde_json::to_string(&changed).unwrap()).is_err(),
            "changed {field} must be rejected"
        );
    }
}

#[tokio::test]
async fn acceptance_policy_get_and_acknowledgement_are_registry_backed() {
    let fixture = ApiFixture::new();
    let policy = fixture
        .request(
            Method::GET,
            "/api/system-loop-policies/system.acceptance/versions/1.0.0",
            None,
            false,
        )
        .await;
    assert_eq!(policy.status, StatusCode::OK, "{}", policy.body);
    assert_eq!(policy.body["policy_id"], "system.acceptance");
    assert_eq!(policy.body["version"], "1.0.0");
    assert_eq!(policy.body["allow_project_execution"], false);

    let unknown = fixture
        .request(
            Method::GET,
            "/api/system-loop-policies/system.unknown/versions/1.0.0",
            None,
            false,
        )
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);

    let project = fixture.create_project().await;
    let project_id = project.body["id"].as_str().unwrap();
    let status_uri = format!(
        "/api/projects/{project_id}/policy-acknowledgements?policy_id=system.acceptance&version=1.0.0"
    );
    let before = fixture.request(Method::GET, &status_uri, None, false).await;
    assert_eq!(before.status, StatusCode::OK);
    assert_eq!(before.body["acknowledged"], false);
    assert_eq!(before.body["policy"]["policy_id"], "system.acceptance");

    let reference = json!({
        "policy_id": policy.body["policy_id"],
        "version": policy.body["version"],
        "content_hash": policy.body["content_hash"],
    });
    let first = fixture
        .request(
            Method::POST,
            &format!("/api/projects/{project_id}/policy-acknowledgements"),
            Some(reference.clone()),
            true,
        )
        .await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.body);
    let repeated = fixture
        .request(
            Method::POST,
            &format!("/api/projects/{project_id}/policy-acknowledgements"),
            Some(reference),
            true,
        )
        .await;
    assert_eq!(repeated.status, StatusCode::CREATED);
    assert_eq!(repeated.body["id"], first.body["id"]);

    let after = fixture.request(Method::GET, &status_uri, None, false).await;
    assert_eq!(after.body["acknowledged"], true);
    assert_eq!(after.body["acknowledgement"]["id"], first.body["id"]);

    let stale = fixture
        .request(
            Method::POST,
            &format!("/api/projects/{project_id}/policy-acknowledgements"),
            Some(json!({
                "policy_id": "system.acceptance",
                "version": "1.0.0",
                "content_hash": "stale",
            })),
            true,
        )
        .await;
    assert_eq!(stale.status, StatusCode::CONFLICT);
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
                "name": "Acceptance Demo",
                "root_path": self.project_root.to_string_lossy(),
            })),
            true,
        )
        .await
    }

    async fn request(
        &self,
        method: Method,
        uri: &str,
        body: Option<Value>,
        authenticated: bool,
    ) -> ApiResponse {
        let mut request = Request::builder().method(method).uri(uri);
        if authenticated {
            request = request
                .header(header::ORIGIN, ORIGIN)
                .header("x-workbench-token", TOKEN);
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
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        ApiResponse { status, body }
    }
}

struct ApiResponse {
    status: StatusCode,
    body: Value,
}
