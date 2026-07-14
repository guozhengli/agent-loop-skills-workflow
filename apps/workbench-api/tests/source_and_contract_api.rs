use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use tempfile::TempDir;
use tower::ServiceExt;
use workbench_api::app::{build_router_with_state, AppState};
use workbench_api::db::repositories::{
    DemandRepository, LoopContractRepository, PolicyAcknowledgementRepository,
    PolicyPresentationAcknowledgementRepository, ProjectRepository,
    SystemPolicyPresentationRepository,
};
use workbench_api::db::Database;
use workbench_api::domain::discovery::{
    DiscoveryCheckpoint, DiscoveryDomainResolution, DiscoverySessionStatus, NewDeliveryPlan,
    NewDiscoveryStory, NewDiscoveryTask, REQUIRED_DISCOVERY_DOMAINS, REQUIRED_READINESS_GATES,
};
use workbench_api::policies::demand_discovery::bundled_policy;
use workbench_api::policies::presentation::bundled_presentation;
use workbench_api::services::discovery_service::DiscoveryService;

const TOKEN: &str = "test-workbench-token";
const ORIGIN: &str = "http://127.0.0.1:5173";

#[tokio::test]
async fn source_of_truth_api_exposes_only_the_fixed_draft_file_set() {
    let fixture = ApiFixture::new();

    let response = fixture
        .request(
            Method::GET,
            &format!("/api/demands/{}/source-of-truth", fixture.demand_id),
            None,
            false,
        )
        .await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    assert_eq!(response.body["mode"], "draft");
    assert_eq!(response.body["snapshot"], Value::Null);
    assert_eq!(response.body["files"].as_array().unwrap().len(), 7);
    assert_eq!(
        response.body["files"][0]["name"],
        "PROJECT_SOURCE_OF_TRUTH.md"
    );
    assert!(response.body["files"]
        .as_array()
        .unwrap()
        .iter()
        .all(|file| file["path"]
            .as_str()
            .unwrap()
            .starts_with(".ai-dev/demands/")));
    assert!(response.body["files"]
        .as_array()
        .unwrap()
        .iter()
        .all(|file| file["content"]
            .as_str()
            .unwrap()
            .contains("No confirmed Loop Contract")));
    assert_eq!(
        response.body["content_hash"],
        content_hash_for_response_files(&response.body["files"])
    );
}

#[cfg(unix)]
#[tokio::test]
async fn source_of_truth_api_rejects_a_fixed_file_symlinked_outside_the_project() {
    use std::os::unix::fs::symlink;

    let fixture = ApiFixture::new();
    let external = fixture._temp.path().join("outside.md");
    std::fs::write(&external, "outside project content").unwrap();
    let prd = fixture
        .project_root
        .join(".ai-dev/demands")
        .join(&fixture.demand_id)
        .join("source-of-truth-draft/PRD.md");
    std::fs::remove_file(&prd).unwrap();
    symlink(&external, &prd).unwrap();

    let response = fixture
        .request(
            Method::GET,
            &format!("/api/demands/{}/source-of-truth", fixture.demand_id),
            None,
            false,
        )
        .await;

    assert_eq!(response.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn premature_freeze_confirmation_and_freeze_are_rejected_without_side_effects() {
    let fixture = ApiFixture::new();

    let confirmation = fixture
        .request(
            Method::POST,
            &format!(
                "/api/discovery-sessions/{}/checkpoints/source_of_truth_freeze_confirmation/confirm",
                fixture.session_id
            ),
            Some(json!({})),
            true,
        )
        .await;
    assert_eq!(confirmation.status, StatusCode::UNPROCESSABLE_ENTITY);

    let freeze = fixture
        .request(
            Method::POST,
            &format!("/api/demands/{}/source-of-truth/freeze", fixture.demand_id),
            Some(json!({})),
            true,
        )
        .await;
    assert_eq!(freeze.status, StatusCode::BAD_REQUEST);

    let source = fixture
        .request(
            Method::GET,
            &format!("/api/demands/{}/source-of-truth", fixture.demand_id),
            None,
            false,
        )
        .await;
    assert_eq!(source.body["mode"], "draft");
    assert_eq!(source.body["snapshot"], Value::Null);
}

#[tokio::test]
async fn freeze_confirmation_rejects_a_subject_hash_that_was_not_displayed() {
    let fixture = ApiFixture::awaiting_freeze_unconfirmed();

    let response = fixture
        .request(
            Method::POST,
            &format!(
                "/api/discovery-sessions/{}/checkpoints/source_of_truth_freeze_confirmation/confirm",
                fixture.session_id
            ),
            Some(json!({
                "subject_type": "source_of_truth_draft",
                "subject_id": fixture.demand_id,
                "subject_hash": "stale-displayed-hash"
            })),
            true,
        )
        .await;

    assert_eq!(response.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn freeze_response_exposes_snapshot_identity_without_absolute_paths() {
    let fixture = ApiFixture::awaiting_freeze();

    let response = fixture
        .request(
            Method::POST,
            &format!("/api/demands/{}/source-of-truth/freeze", fixture.demand_id),
            Some(json!({})),
            true,
        )
        .await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    assert_eq!(response.body["status"], "current");
    assert!(response.body["id"].is_string());
    assert!(response.body["content_hash"].is_string());
    assert!(response.body.get("manifest_path").is_none());
    assert!(response.body.get("prd_path").is_none());
}

#[tokio::test]
async fn contract_list_is_empty_before_delivery_plan_generation() {
    let fixture = ApiFixture::new();

    let response = fixture
        .request(
            Method::GET,
            &format!("/api/demands/{}/loop-contracts", fixture.demand_id),
            None,
            false,
        )
        .await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    assert_eq!(response.body, json!([]));
}

#[tokio::test]
async fn contract_review_preserves_full_boundary_and_confirmation_gate() {
    let fixture = ApiFixture::completed_discovery();

    let response = fixture
        .request(
            Method::GET,
            &format!("/api/demands/{}/loop-contracts", fixture.demand_id),
            None,
            false,
        )
        .await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    let contracts = response.body.as_array().unwrap();
    assert_eq!(contracts.len(), 1);
    let contract = &contracts[0];
    assert_eq!(contract["status"], "draft");
    assert_eq!(contract["execution_authorized"], false);
    assert_eq!(
        contract["terms"]["decision_boundary"]["allows_execution"],
        true
    );
    assert!(!contract["terms"]["allowed_actions"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(!contract["terms"]["forbidden_actions"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(!contract["terms"]["success_criteria"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(!contract["terms"]["evidence_required"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(
        contract["terms"]["budgets"]["max_attempts"]
            .as_i64()
            .unwrap()
            > 0
    );

    let contract_id = contract["id"].as_str().unwrap();
    let confirmed = fixture
        .request(
            Method::POST,
            &format!("/api/loop-contracts/{contract_id}/confirm"),
            Some(json!({})),
            true,
        )
        .await;

    assert_eq!(confirmed.status, StatusCode::OK, "{}", confirmed.body);
    assert_eq!(confirmed.body["status"], "confirmed");
    assert_eq!(confirmed.body["execution_authorized"], true);
    let contract_projection = std::fs::read_to_string(
        fixture
            .project_root
            .join(".ai-dev/loop-contracts")
            .join(format!("{contract_id}.md")),
    )
    .unwrap();
    assert!(contract_projection.contains("- Status: `confirmed`"));
    assert!(contract_projection.contains("User confirmation recorded"));
}

#[tokio::test]
async fn draft_contract_verification_commands_can_be_updated_before_confirmation() {
    let fixture = ApiFixture::completed_discovery();
    let contracts = fixture
        .request(
            Method::GET,
            &format!("/api/demands/{}/loop-contracts", fixture.demand_id),
            None,
            false,
        )
        .await;
    let contract_id = contracts.body[0]["id"].as_str().unwrap();

    let updated = fixture
        .request(
            Method::POST,
            &format!("/api/loop-contracts/{contract_id}/verification-commands"),
            Some(json!({"commands": ["make test"]})),
            true,
        )
        .await;

    assert_eq!(updated.status, StatusCode::OK, "{}", updated.body);
    assert_eq!(
        updated.body["terms"]["verification_commands"],
        json!(["make test"])
    );
    let projection = std::fs::read_to_string(
        fixture
            .project_root
            .join(".ai-dev/loop-contracts")
            .join(format!("{contract_id}.md")),
    )
    .unwrap();
    assert!(projection.contains("## Verification Commands\n\n- make test"));

    let confirmed = fixture
        .request(
            Method::POST,
            &format!("/api/loop-contracts/{contract_id}/confirm"),
            Some(json!({})),
            true,
        )
        .await;
    assert_eq!(confirmed.status, StatusCode::OK, "{}", confirmed.body);

    let immutable = fixture
        .request(
            Method::POST,
            &format!("/api/loop-contracts/{contract_id}/verification-commands"),
            Some(json!({"commands": ["cargo test"]})),
            true,
        )
        .await;
    assert_eq!(immutable.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn tampered_confirmed_contract_projection_removes_execution_authority() {
    let fixture = ApiFixture::completed_discovery();
    let contracts = fixture
        .request(
            Method::GET,
            &format!("/api/demands/{}/loop-contracts", fixture.demand_id),
            None,
            false,
        )
        .await;
    let contract_id = contracts.body[0]["id"].as_str().unwrap();
    fixture
        .request(
            Method::POST,
            &format!("/api/loop-contracts/{contract_id}/confirm"),
            Some(json!({})),
            true,
        )
        .await;
    std::fs::write(
        fixture
            .project_root
            .join(".ai-dev/loop-contracts")
            .join(format!("{contract_id}.md")),
        "# Tampered contract\n",
    )
    .unwrap();

    let after = fixture
        .request(
            Method::GET,
            &format!("/api/demands/{}/loop-contracts", fixture.demand_id),
            None,
            false,
        )
        .await;

    assert_eq!(after.body[0]["execution_authorized"], false);
}

#[tokio::test]
async fn retrying_contract_confirmation_is_idempotent_and_keeps_the_confirmed_projection() {
    let fixture = ApiFixture::completed_discovery();
    let contracts = fixture
        .request(
            Method::GET,
            &format!("/api/demands/{}/loop-contracts", fixture.demand_id),
            None,
            false,
        )
        .await;
    let contract_id = contracts.body[0]["id"].as_str().unwrap();
    for _ in 0..2 {
        let response = fixture
            .request(
                Method::POST,
                &format!("/api/loop-contracts/{contract_id}/confirm"),
                Some(json!({})),
                true,
            )
            .await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    }
    let projection = std::fs::read_to_string(
        fixture
            .project_root
            .join(".ai-dev/loop-contracts")
            .join(format!("{contract_id}.md")),
    )
    .unwrap();
    assert!(projection.contains("- Status: `confirmed`"));
}

#[tokio::test]
async fn tampered_task_context_prevents_contract_confirmation() {
    let fixture = ApiFixture::completed_discovery();
    let contracts = fixture
        .request(
            Method::GET,
            &format!("/api/demands/{}/loop-contracts", fixture.demand_id),
            None,
            false,
        )
        .await;
    let contract_id = contracts.body[0]["id"].as_str().unwrap();
    let task_id = contracts.body[0]["task_id"].as_str().unwrap();
    std::fs::write(
        fixture
            .project_root
            .join(".ai-dev/tasks")
            .join(task_id)
            .join("task-context.md"),
        "# Tampered task context\n",
    )
    .unwrap();

    let response = fixture
        .request(
            Method::POST,
            &format!("/api/loop-contracts/{contract_id}/confirm"),
            Some(json!({})),
            true,
        )
        .await;

    assert_eq!(response.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn tampered_frozen_files_remove_execution_authority_and_source_preview() {
    let fixture = ApiFixture::completed_discovery();
    let contracts = fixture
        .request(
            Method::GET,
            &format!("/api/demands/{}/loop-contracts", fixture.demand_id),
            None,
            false,
        )
        .await;
    let contract_id = contracts.body[0]["id"].as_str().unwrap();
    let confirmed = fixture
        .request(
            Method::POST,
            &format!("/api/loop-contracts/{contract_id}/confirm"),
            Some(json!({})),
            true,
        )
        .await;
    assert_eq!(confirmed.status, StatusCode::OK);
    let snapshot_id = confirmed.body["source_snapshot_id"].as_str().unwrap();
    let frozen_prd = fixture
        .project_root
        .join(".ai-dev/demands")
        .join(&fixture.demand_id)
        .join("source-of-truth-snapshots")
        .join(snapshot_id)
        .join("PRD.md");
    std::fs::write(frozen_prd, "# Tampered\n").unwrap();

    let contracts = fixture
        .request(
            Method::GET,
            &format!("/api/demands/{}/loop-contracts", fixture.demand_id),
            None,
            false,
        )
        .await;
    assert_eq!(contracts.status, StatusCode::OK);
    assert_eq!(contracts.body[0]["execution_authorized"], false);

    let source = fixture
        .request(
            Method::GET,
            &format!("/api/demands/{}/source-of-truth", fixture.demand_id),
            None,
            false,
        )
        .await;
    assert_eq!(source.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn rejected_delivery_plan_contract_cannot_be_reconfirmed() {
    let fixture = ApiFixture::completed_discovery();
    let contracts = fixture
        .request(
            Method::GET,
            &format!("/api/demands/{}/loop-contracts", fixture.demand_id),
            None,
            false,
        )
        .await;
    let contract_id = contracts.body[0]["id"].as_str().unwrap();
    fixture
        .contracts
        .set_status(
            &workbench_api::domain::ids::LoopContractId::new(contract_id),
            workbench_api::domain::loop_contract::LoopContractStatus::Rejected,
        )
        .unwrap();

    let response = fixture
        .request(
            Method::POST,
            &format!("/api/loop-contracts/{contract_id}/confirm"),
            Some(json!({})),
            true,
        )
        .await;

    assert_eq!(response.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn unknown_contract_confirmation_returns_not_found() {
    let fixture = ApiFixture::new();

    let response = fixture
        .request(
            Method::POST,
            "/api/loop-contracts/missing-contract/confirm",
            Some(json!({})),
            true,
        )
        .await;

    assert_eq!(response.status, StatusCode::NOT_FOUND);
}

struct ApiFixture {
    router: axum::Router,
    demand_id: String,
    session_id: String,
    project_root: std::path::PathBuf,
    service: DiscoveryService,
    contracts: LoopContractRepository,
    _temp: TempDir,
}

impl ApiFixture {
    fn new() -> Self {
        Self::build(false)
    }

    fn completed_discovery() -> Self {
        Self::build(true)
    }

    fn awaiting_freeze() -> Self {
        let fixture = Self::build(false);
        advance_to_awaiting_freeze_unconfirmed(
            &fixture.service,
            &workbench_api::domain::ids::DiscoverySessionId::new(&fixture.session_id),
        );
        confirm_freeze(
            &fixture.service,
            &workbench_api::domain::ids::DiscoverySessionId::new(&fixture.session_id),
        );
        fixture
    }

    fn awaiting_freeze_unconfirmed() -> Self {
        let fixture = Self::build(false);
        advance_to_awaiting_freeze_unconfirmed(
            &fixture.service,
            &workbench_api::domain::ids::DiscoverySessionId::new(&fixture.session_id),
        );
        fixture
    }

    fn build(complete: bool) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let project_root = temp.path().join("target-project");
        std::fs::create_dir(&project_root).unwrap();
        std::fs::write(
            project_root.join("Cargo.toml"),
            "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        let db = Database::open_in_memory().unwrap();
        let state = AppState::new(db.clone(), TOKEN.to_string(), ORIGIN.parse().unwrap()).unwrap();
        let projects = ProjectRepository::new(db.clone());
        let demands = DemandRepository::new(db.clone());
        let acknowledgements = PolicyAcknowledgementRepository::new(db.clone());
        let policy = bundled_policy().unwrap();
        let project = projects.create("Demo", &project_root).unwrap();
        acknowledgements
            .acknowledge(&project.id, &policy.reference())
            .unwrap();
        let presentation = bundled_presentation("system.demand-discovery", "1.0.0", "zh-CN")
            .unwrap()
            .unwrap();
        SystemPolicyPresentationRepository::new(db.clone())
            .upsert(&presentation)
            .unwrap();
        PolicyPresentationAcknowledgementRepository::new(db.clone())
            .acknowledge(&project.id, &presentation.reference)
            .unwrap();
        let demand = demands
            .create(&project.id, "Demand", "Build a local workbench")
            .unwrap();
        let service = DiscoveryService::new(db.clone());
        let session = service
            .create_session(&project.id, &demand.id, &policy.reference())
            .unwrap();

        if complete {
            advance_to_completed(&service, &session.id);
        }

        Self {
            router: build_router_with_state(state),
            demand_id: demand.id.as_str().to_string(),
            session_id: session.id.as_str().to_string(),
            project_root,
            service,
            contracts: LoopContractRepository::new(db),
            _temp: temp,
        }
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
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).to_string()))
        };
        ApiResponse { status, body }
    }
}

fn advance_to_completed(
    service: &DiscoveryService,
    session_id: &workbench_api::domain::ids::DiscoverySessionId,
) {
    advance_to_awaiting_freeze_unconfirmed(service, session_id);
    confirm_freeze(service, session_id);
    service.freeze_source_of_truth(session_id).unwrap();
    service
        .transition(session_id, DiscoverySessionStatus::PlanningTasks)
        .unwrap();
    service
        .create_delivery_plan(
            session_id,
            NewDeliveryPlan::new(vec![NewDiscoveryStory::new(
                "First vertical slice",
                "Deliver one testable path",
                vec!["The task produces observable evidence"],
                vec![NewDiscoveryTask::new(
                    "Implement vertical slice",
                    "Implement only the confirmed slice",
                    "Complete the first vertical slice",
                )],
            )]),
        )
        .unwrap();
    service
        .transition(session_id, DiscoverySessionStatus::AwaitingPlanConfirmation)
        .unwrap();
    let subject = service
        .confirmation_subject(session_id, DiscoveryCheckpoint::DeliveryPlanConfirmation)
        .unwrap();
    service
        .record_user_confirmation(
            session_id,
            DiscoveryCheckpoint::DeliveryPlanConfirmation,
            subject,
        )
        .unwrap();
    service.generate_task_contract_drafts(session_id).unwrap();
    service
        .record_discovery_evidence(
            session_id,
            "final_discovery_report",
            "All fixed outputs and bindings validated",
            json!({}),
        )
        .unwrap();
    service.complete_discovery(session_id).unwrap();
}

fn advance_to_awaiting_freeze_unconfirmed(
    service: &DiscoveryService,
    session_id: &workbench_api::domain::ids::DiscoverySessionId,
) {
    service
        .transition(session_id, DiscoverySessionStatus::Clarifying)
        .unwrap();
    service
        .transition(session_id, DiscoverySessionStatus::Drafting)
        .unwrap();
    for domain in REQUIRED_DISCOVERY_DOMAINS {
        service
            .resolve_domain(session_id, domain, DiscoveryDomainResolution::confirmed())
            .unwrap();
    }
    for gate in REQUIRED_READINESS_GATES {
        service
            .record_readiness_gate(session_id, gate, "validated by discovery")
            .unwrap();
    }
    service
        .transition(session_id, DiscoverySessionStatus::ReviewReady)
        .unwrap();
    for checkpoint in [
        DiscoveryCheckpoint::ScopeConfirmation,
        DiscoveryCheckpoint::DesignConfirmation,
    ] {
        let subject = service
            .confirmation_subject(session_id, checkpoint)
            .unwrap();
        service
            .record_user_confirmation(session_id, checkpoint, subject)
            .unwrap();
    }
    service
        .transition(
            session_id,
            DiscoverySessionStatus::AwaitingFreezeConfirmation,
        )
        .unwrap();
}

fn confirm_freeze(
    service: &DiscoveryService,
    session_id: &workbench_api::domain::ids::DiscoverySessionId,
) {
    let subject = service
        .confirmation_subject(
            session_id,
            DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
        )
        .unwrap();
    service
        .record_user_confirmation(
            session_id,
            DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
            subject,
        )
        .unwrap();
}

struct ApiResponse {
    status: StatusCode,
    body: Value,
}

fn content_hash_for_response_files(files: &Value) -> Value {
    let file_hashes = files
        .as_array()
        .unwrap()
        .iter()
        .map(|file| {
            let name = file["name"].as_str().unwrap().to_string();
            let content = file["content"].as_str().unwrap();
            let hash = format!("{:x}", Sha256::digest(content.as_bytes()));
            (name, hash)
        })
        .collect::<BTreeMap<_, _>>();
    let mut hasher = Sha256::new();
    for (name, hash) in file_hashes {
        hasher.update(name.as_bytes());
        hasher.update([0]);
        hasher.update(hash.as_bytes());
        hasher.update([0]);
    }
    Value::String(format!("{:x}", hasher.finalize()))
}
