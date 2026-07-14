#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tempfile::TempDir;
use tower::ServiceExt;

use workbench_api::agent::adapter::{AdapterAvailabilityStatus, AgentAdapter};
use workbench_api::agent::codex_cli::{CodexCliAdapter, CodexCliConfig};
use workbench_api::agent::codex_reviewer::{CodexCliReviewer, CodexCliReviewerConfig};
use workbench_api::app::{build_router_with_state, AppState};
use workbench_api::db::repositories::{
    DeliveryPlanRepository, DemandRepository, LoopContractRepository,
    PolicyAcknowledgementRepository, PolicyPresentationAcknowledgementRepository,
    ProjectRepository, SystemLoopPolicyRepository, SystemPolicyPresentationRepository,
};
use workbench_api::db::Database;
use workbench_api::domain::discovery::{
    DiscoveryCheckpoint, DiscoveryDomainResolution, DiscoverySessionStatus, NewDeliveryPlan,
    NewDiscoveryStory, NewDiscoveryTask, REQUIRED_DISCOVERY_DOMAINS, REQUIRED_READINESS_GATES,
};
use workbench_api::domain::ids::{DiscoverySessionId, RunId};
use workbench_api::orchestration::runtime::{
    RunCancellation, RuntimeCapabilities, RuntimeError, TaskRuntimeBundle, TaskRuntimeFactory,
};
use workbench_api::policies::demand_discovery;
use workbench_api::policies::presentation::bundled_presentation;
use workbench_api::services::contract_service::ContractService;
use workbench_api::services::discovery_service::DiscoveryService;
use workbench_api::verification::runner::LocalVerificationRunner;

const TOKEN: &str = "vertical-slice-token";
const ORIGIN: &str = "http://127.0.0.1:5173";

#[tokio::test]
async fn fake_codex_closes_the_evidence_acceptance_and_feedback_loop() {
    let fixture = VerticalSliceFixture::new();
    let started = request_json(
        &fixture.router,
        Method::POST,
        &format!("/api/tasks/{}/runs", fixture.task_id),
        None,
        true,
    )
    .await;
    assert_eq!(started.status, StatusCode::ACCEPTED, "{}", started.body);
    assert_eq!(started.body["status"], "preparing");
    let run_id = started.body["id"].as_str().unwrap().to_string();

    let stream = request_text(
        &fixture.router,
        Method::GET,
        &format!("/api/runs/{run_id}/events/stream"),
        true,
    )
    .await;
    assert_eq!(stream.status, StatusCode::OK, "{}", stream.body);
    if !stream.body.contains("event: run_passed") {
        let diagnostic = fixture.task_evidence().await;
        panic!(
            "vertical slice did not pass:\n{}\n{}",
            stream.body,
            serde_json::to_string_pretty(&diagnostic).unwrap()
        );
    }
    for event in [
        "planning_started",
        "execution_completed",
        "verification_completed",
        "review_completed",
        "run_passed",
    ] {
        assert!(
            stream.body.contains(&format!("event: {event}")),
            "missing {event} in persisted SSE stream:\n{}",
            stream.body
        );
    }

    let run = request_json(
        &fixture.router,
        Method::GET,
        &format!("/api/runs/{run_id}"),
        None,
        false,
    )
    .await;
    assert_eq!(run.status, StatusCode::OK, "{}", run.body);
    assert_eq!(run.body["status"], "passed");
    assert_eq!(run.body["stage"], "run_passed");
    assert_eq!(run.body["adapter_kind"], "codex_cli");

    let before_acceptance = fixture.task_evidence().await;
    assert_eq!(before_acceptance["task"]["status"], "passed");
    assert_eq!(before_acceptance["demand"]["status"], "awaiting_acceptance");
    assert_eq!(before_acceptance["run"]["status"], "passed");
    assert_eq!(before_acceptance["completion_integrity"]["status"], "valid");
    assert_eq!(before_acceptance["bindings"]["current"], true);
    assert_eq!(before_acceptance["iterations"].as_array().unwrap().len(), 1);
    assert_eq!(
        before_acceptance["iterations"][0]["reviewer"]["status"],
        "approved"
    );
    assert!(before_acceptance["evidence_items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["command"] == "cargo test" && item["status"] == "passed"));
    let artifacts = before_acceptance["artifacts"].as_array().unwrap();
    assert!(!artifacts.is_empty());
    assert!(artifacts
        .iter()
        .all(|artifact| artifact["integrity"] == "valid"));
    for required in ["evidence_manifest", "change_summary", "reviewer"] {
        assert!(
            artifacts
                .iter()
                .any(|artifact| artifact["kind"] == required),
            "missing required {required} artifact"
        );
    }

    let acceptance_policy = request_json(
        &fixture.router,
        Method::GET,
        "/api/system-loop-policies/system.acceptance/versions/1.0.0",
        None,
        false,
    )
    .await;
    assert_eq!(acceptance_policy.status, StatusCode::OK);
    let acknowledgement = request_json(
        &fixture.router,
        Method::POST,
        &format!(
            "/api/projects/{}/policy-acknowledgements",
            fixture.project_id
        ),
        Some(json!({
            "policy_id": acceptance_policy.body["policy_id"],
            "version": acceptance_policy.body["version"],
            "content_hash": acceptance_policy.body["content_hash"],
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
    let presentation_acknowledgement = request_json(
        &fixture.router,
        Method::POST,
        &format!(
            "/api/projects/{}/policy-presentation-acknowledgements",
            fixture.project_id
        ),
        Some(acceptance_policy.body["presentation"]["reference"].clone()),
        true,
    )
    .await;
    assert_eq!(
        presentation_acknowledgement.status,
        StatusCode::CREATED,
        "{}",
        presentation_acknowledgement.body
    );

    let accepted = request_json(
        &fixture.router,
        Method::POST,
        &format!("/api/runs/{run_id}/acceptance"),
        Some(json!({"decision": "accepted"})),
        true,
    )
    .await;
    assert_eq!(accepted.status, StatusCode::OK, "{}", accepted.body);
    assert_eq!(accepted.body["decision"], "accepted");
    let candidate_id = accepted.body["knowledge_candidate_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(fixture
        .project_root
        .join(accepted.body["record_path"].as_str().unwrap())
        .is_file());

    let after_acceptance = fixture.task_evidence().await;
    assert_eq!(after_acceptance["demand"]["status"], "accepted");
    assert_eq!(after_acceptance["acceptance"]["id"], accepted.body["id"]);
    assert_eq!(after_acceptance["acceptance_integrity"]["status"], "valid");
    assert_eq!(after_acceptance["knowledge_candidate"]["id"], candidate_id);
    assert_eq!(
        after_acceptance["knowledge_candidate"]["status"],
        "suggested"
    );
    assert_eq!(
        after_acceptance["knowledge_candidate_integrity"]["status"],
        "valid"
    );
    let candidate_path = after_acceptance["knowledge_candidate"]["metadata"]["record_path"]
        .as_str()
        .unwrap();
    assert!(fixture.project_root.join(candidate_path).is_file());

    let feedback = request_json(
        &fixture.router,
        Method::POST,
        &format!("/api/knowledge-candidates/{candidate_id}/feedback"),
        Some(json!({"value": 1, "note": "Confirmed by the vertical slice"})),
        true,
    )
    .await;
    assert_eq!(feedback.status, StatusCode::OK, "{}", feedback.body);
    assert_eq!(feedback.body["candidate"]["status"], "trusted");
    assert_eq!(feedback.body["feedback"]["value"], 1);

    let VerticalSliceFixture {
        temp,
        database_path,
        project_root,
        executable,
        checker_response,
        router,
        project_id: _,
        task_id,
    } = fixture;
    drop(router);

    let reopened = Database::open(&database_path).unwrap();
    let factory = Arc::new(FakeCodexRuntimeFactory::new(
        reopened.clone(),
        executable,
        checker_response,
        task_id.clone(),
    ));
    let state = AppState::with_runtime_factory_reconciled(
        reopened,
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
        factory,
    )
    .unwrap();
    assert_eq!(state.recovery_report.evidence_integrity_issues, 0);
    assert_eq!(state.recovery_report.acceptance_integrity_issues, 0);
    assert_eq!(state.recovery_report.acceptance_intent_integrity_issues, 0);
    assert_eq!(state.recovery_report.pending_acceptance_intents, 0);
    let reopened_router = build_router_with_state(state);
    let chain = request_json(
        &reopened_router,
        Method::GET,
        &format!("/api/tasks/{task_id}/evidence"),
        None,
        false,
    )
    .await;
    assert_eq!(chain.status, StatusCode::OK, "{}", chain.body);
    assert_eq!(chain.body["completion_integrity"]["status"], "valid");
    assert_eq!(chain.body["acceptance_integrity"]["status"], "valid");
    assert_eq!(
        chain.body["knowledge_candidate_integrity"]["status"],
        "valid"
    );
    assert_eq!(chain.body["knowledge_candidate"]["status"], "trusted");
    assert_eq!(chain.body["feedback"]["value"], 1);
    assert!(project_root.join(candidate_path).is_file());
    drop(temp);
}

struct VerticalSliceFixture {
    temp: TempDir,
    database_path: PathBuf,
    project_root: PathBuf,
    executable: PathBuf,
    checker_response: PathBuf,
    router: axum::Router,
    project_id: String,
    task_id: String,
}

impl VerticalSliceFixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let project_root = temp.path().join("project");
        create_rust_project(&project_root);
        let database_path = temp.path().join("workbench.db");
        let db = Database::open(&database_path).unwrap();

        let discovery_policy = demand_discovery::bundled_policy().unwrap();
        SystemLoopPolicyRepository::new(db.clone())
            .upsert(&discovery_policy)
            .unwrap();
        let project = ProjectRepository::new(db.clone())
            .create("Evidence acceptance vertical slice", &project_root)
            .unwrap();
        PolicyAcknowledgementRepository::new(db.clone())
            .acknowledge(&project.id, &discovery_policy.reference())
            .unwrap();
        let discovery_presentation =
            bundled_presentation("system.demand-discovery", "1.0.0", "zh-CN")
                .unwrap()
                .unwrap();
        SystemPolicyPresentationRepository::new(db.clone())
            .upsert(&discovery_presentation)
            .unwrap();
        PolicyPresentationAcknowledgementRepository::new(db.clone())
            .acknowledge(&project.id, &discovery_presentation.reference)
            .unwrap();
        let demand = DemandRepository::new(db.clone())
            .create(
                &project.id,
                "Close one Codex-backed loop",
                "Turn a bounded demand into verified evidence and a human acceptance record",
            )
            .unwrap();
        let discovery = DiscoveryService::new(db.clone());
        let session = discovery
            .create_session(&project.id, &demand.id, &discovery_policy.reference())
            .unwrap();
        complete_discovery(&discovery, &session.id);
        let plan = DeliveryPlanRepository::new(db.clone())
            .find_for_session(&session.id)
            .unwrap()
            .unwrap();
        let contract_id = plan.contract_ids[0].clone();
        let contract_repository = LoopContractRepository::new(db.clone());
        let draft = contract_repository.review(&contract_id).unwrap().unwrap();
        assert_eq!(draft.terms.verification_commands, vec!["cargo test"]);
        ContractService::new(db.clone())
            .confirm(&contract_id)
            .unwrap();
        let confirmed = contract_repository.review(&contract_id).unwrap().unwrap();
        assert!(confirmed.execution_authorized);

        let checker_response = temp.path().join("checker-response.json");
        fs::write(
            &checker_response,
            serde_json::to_vec_pretty(&checker_response_for(&confirmed.terms)).unwrap(),
        )
        .unwrap();
        let executable = temp.path().join("fake-codex");
        write_executable(&executable, &fake_codex_script(&checker_response));
        let factory = Arc::new(FakeCodexRuntimeFactory::new(
            db.clone(),
            executable.clone(),
            checker_response.clone(),
            confirmed.task_id.to_string(),
        ));
        let state =
            AppState::with_runtime_factory(db, TOKEN.to_string(), ORIGIN.parse().unwrap(), factory)
                .unwrap();
        Self {
            temp,
            database_path,
            project_root,
            executable,
            checker_response,
            router: build_router_with_state(state),
            project_id: project.id.to_string(),
            task_id: confirmed.task_id.to_string(),
        }
    }

    async fn task_evidence(&self) -> Value {
        let response = request_json(
            &self.router,
            Method::GET,
            &format!("/api/tasks/{}/evidence", self.task_id),
            None,
            false,
        )
        .await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.body);
        response.body
    }
}

#[derive(Clone)]
struct FakeCodexRuntimeFactory {
    db: Database,
    maker_config: CodexCliConfig,
    checker_config: CodexCliReviewerConfig,
    checker_response: PathBuf,
    checker_response_template: String,
    task_id: String,
}

impl FakeCodexRuntimeFactory {
    fn new(db: Database, executable: PathBuf, checker_response: PathBuf, task_id: String) -> Self {
        let checker_response_template = fs::read_to_string(&checker_response).unwrap();
        Self {
            db,
            maker_config: CodexCliConfig {
                executable: executable.clone(),
                availability_timeout: Duration::from_secs(2),
                planning_timeout: Duration::from_secs(5),
                execution_timeout: Duration::from_secs(10),
                max_output_bytes: 64 * 1024,
            },
            checker_config: CodexCliReviewerConfig {
                executable,
                timeout: Duration::from_secs(5),
                max_output_bytes: 64 * 1024,
            },
            checker_response,
            checker_response_template,
            task_id,
        }
    }
}

impl TaskRuntimeFactory for FakeCodexRuntimeFactory {
    fn check_capabilities(&self) -> Result<RuntimeCapabilities, RuntimeError> {
        let maker = CodexCliAdapter::new(self.maker_config.clone());
        let availability = maker.check_available()?;
        let ready = availability.status == AdapterAvailabilityStatus::Available;
        Ok(RuntimeCapabilities {
            adapter_kind: maker.kind().to_string(),
            maker_available: ready,
            verifier_available: true,
            checker_available: ready,
        })
    }

    fn create_bundle(&self, run_id: &RunId) -> Result<TaskRuntimeBundle, RuntimeError> {
        let evidence_ref = format!(
            ".ai-dev/evidence/{}/{}/test-output.md",
            self.task_id, run_id
        );
        fs::write(
            &self.checker_response,
            self.checker_response_template
                .replace("__VERIFICATION_EVIDENCE__", &evidence_ref),
        )
        .map_err(|error| RuntimeError::Spawn(error.to_string()))?;
        Ok(TaskRuntimeBundle {
            maker: Box::new(CodexCliAdapter::new(self.maker_config.clone())),
            verifier: Box::new(LocalVerificationRunner::new(self.db.clone())),
            checker: Box::new(CodexCliReviewer::new(self.checker_config.clone())),
            cancellation: RunCancellation::noop(),
        })
    }
}

struct ApiResponse {
    status: StatusCode,
    body: Value,
}

struct TextResponse {
    status: StatusCode,
    body: String,
}

async fn request_json(
    router: &axum::Router,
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
    let response = router
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
    ApiResponse { status, body }
}

async fn request_text(
    router: &axum::Router,
    method: Method,
    uri: &str,
    authenticated: bool,
) -> TextResponse {
    let mut request = Request::builder().method(method).uri(uri);
    if authenticated {
        request = request
            .header(header::ORIGIN, ORIGIN)
            .header("x-workbench-token", TOKEN);
    }
    let response = router
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = tokio::time::timeout(Duration::from_secs(20), response.into_body().collect())
        .await
        .expect("SSE stream should reach a terminal event")
        .unwrap()
        .to_bytes();
    TextResponse {
        status,
        body: String::from_utf8_lossy(&bytes).into_owned(),
    }
}

fn create_rust_project(project_root: &Path) {
    fs::create_dir_all(project_root.join("src")).unwrap();
    fs::write(
        project_root.join("Cargo.toml"),
        "[package]\nname = \"vertical-slice-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(
        project_root.join("Cargo.lock"),
        "# This file is automatically @generated by Cargo.\n# It is not intended for manual editing.\nversion = 4\n\n[[package]]\nname = \"vertical-slice-fixture\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(
        project_root.join("src/lib.rs"),
        "pub fn ready() -> bool { true }\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn fixture_is_ready() {\n        assert!(super::ready());\n        assert!(include_str!(\"../README.md\").contains(\"accepted vertical slice\"));\n    }\n}\n",
    )
    .unwrap();
    fs::write(project_root.join("README.md"), "before\n").unwrap();
}

fn complete_discovery(service: &DiscoveryService, session_id: &DiscoverySessionId) {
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
            .record_readiness_gate(session_id, gate, "validated by the vertical slice")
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
    service.freeze_source_of_truth(session_id).unwrap();
    service
        .transition(session_id, DiscoverySessionStatus::PlanningTasks)
        .unwrap();
    service
        .create_delivery_plan(
            session_id,
            NewDeliveryPlan::new(vec![NewDiscoveryStory::new(
                "Codex-backed evidence slice",
                "Deliver one bounded and independently checked task",
                vec!["README contains the accepted completion marker"],
                vec![NewDiscoveryTask::new(
                    "Implement the vertical slice marker",
                    "Update only the confirmed README marker and prove it with cargo test",
                    "Close the bounded Codex-backed task loop",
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
            "All fixed discovery outputs and decision boundaries are confirmed",
            json!({}),
        )
        .unwrap();
    service.complete_discovery(session_id).unwrap();
}

fn checker_response_for(
    terms: &workbench_api::domain::loop_contract::TaskLoopContractTerms,
) -> Value {
    json!({
        "status": "approved",
        "summary": "The isolated implementation and deterministic verification satisfy the confirmed contract",
        "findings": [],
        "criterion_results": terms.success_criteria.iter().map(|criterion| json!({
            "criterion": criterion,
            "satisfied": true,
            "evidence_refs": ["README.md"],
        })).collect::<Vec<_>>(),
        "evidence_results": terms.evidence_required.iter().map(|requirement| json!({
            "requirement": requirement,
            "satisfied": true,
            "evidence_refs": ["__VERIFICATION_EVIDENCE__"],
        })).collect::<Vec<_>>(),
    })
}

fn write_executable(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).unwrap();
}

fn fake_codex_script(checker_response: &Path) -> String {
    format!(
        r#"#!/bin/sh
set -eu
if [ "${{1:-}}" = "--version" ]; then
  printf 'codex-cli 0.144.1\n'
  exit 0
fi
if [ "${{1:-}}" = "exec" ] && [ "${{2:-}}" = "--help" ]; then
  printf '%s\n' '--json --output-schema --ephemeral --sandbox read-only workspace-write'
  exit 0
fi

out=''
sandbox=''
checker='false'
previous=''
for arg in "$@"; do
  if [ "$previous" = '--disable' ] && [ "$arg" = 'shell_tool' ]; then checker='true'; fi
  if [ "$previous" = '-o' ]; then out="$arg"; fi
  if [ "$previous" = '--sandbox' ]; then sandbox="$arg"; fi
  previous="$arg"
done
cat >/dev/null

if [ "$checker" = 'true' ]; then
  grep -Fxq 'accepted vertical slice' README.md
  cp '{checker_response}' "$out"
  printf '%s\n' '{{"type":"turn.started"}}'
  exit 0
fi

if [ "$sandbox" = 'read-only' ]; then
  cat > "$out" <<'JSON'
{{"goal":"Close the bounded Codex-backed task loop","current_understanding":{{"scope":"README.md only"}},"planned_steps":["Write the confirmed completion marker","Run the confirmed backend verification"],"expected_files":["README.md"],"requested_actions":[{{"class":"modify_project_files","target":"README.md"}},{{"class":"run_verification","target":"cargo test"}}],"verification_intent":{{"command":"cargo test"}},"known_uncertainty":{{}},"contract_clauses":["Modify product and test files required by this task","Run deterministic verification commands listed by the contract"],"material_decisions":[{{"decision_class":"autonomous","category":"implementation_order","decision":"Update README.md before verification","rationale":"Routine implementation order is delegated by the confirmed contract","authority_source":"contract.decision_boundary.autonomous_decisions"}}]}}
JSON
  printf '%s\n' '{{"type":"thread.started","thread_id":"vertical-plan"}}'
  printf '%s\n' '{{"type":"turn.started"}}'
  printf '%s\n' '{{"type":"turn.completed","usage":{{"input_tokens":5,"output_tokens":7}}}}'
  exit 0
fi

printf 'accepted vertical slice\n' > README.md
cat > "$out" <<'JSON'
{{"summary":"Updated the authorized README file","change_summary":"README.md now contains the accepted vertical slice marker","completion_recommended":true}}
JSON
printf '%s\n' '{{"type":"thread.started","thread_id":"vertical-exec"}}'
printf '%s\n' '{{"type":"turn.started"}}'
printf '%s\n' '{{"type":"item.completed","item":{{"type":"file_change","path":"README.md"}}}}'
printf '%s\n' '{{"type":"turn.completed","usage":{{"input_tokens":8,"output_tokens":9}}}}'
"#,
        checker_response = checker_response.display(),
    )
}
