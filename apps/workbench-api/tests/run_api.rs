use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tempfile::TempDir;
use tower::ServiceExt;

use workbench_api::agent::adapter::{
    ActionClass, ActionRequest, AgentAdapter, AgentAdapterError, AgentProposal, IterationResult,
};
use workbench_api::agent::fake::{
    FakeIteration, ScriptedFakeAdapter, ScriptedReviewer, ScriptedVerificationRunner,
};
use workbench_api::agent::task_context::{IterationContext, ReviewContext, VerificationContext};
use workbench_api::app::{build_router_with_state, AppState};
use workbench_api::db::repositories::{
    DeliveryPlanRepository, DemandRepository, LoopContractRepository,
    PolicyAcknowledgementRepository, PolicyPresentationAcknowledgementRepository,
    ProjectRepository, SystemPolicyPresentationRepository,
};
use workbench_api::db::Database;
use workbench_api::domain::discovery::{
    DiscoveryCheckpoint, DiscoveryDomainResolution, DiscoverySessionStatus, NewDeliveryPlan,
    NewDiscoveryStory, NewDiscoveryTask, REQUIRED_DISCOVERY_DOMAINS, REQUIRED_READINESS_GATES,
};
use workbench_api::domain::ids::{DiscoverySessionId, RunId};
use workbench_api::orchestration::reviewer::{
    ChangeReviewer, ReviewError, ReviewerResult, VerificationResult, VerificationRunner,
};
use workbench_api::orchestration::runtime::{
    RunCancellation, RuntimeCapabilities, RuntimeError, TaskExecutionRuntime, TaskRuntimeBundle,
    TaskRuntimeFactory,
};
use workbench_api::policies::demand_discovery::bundled_policy;
use workbench_api::policies::presentation::bundled_presentation;
use workbench_api::services::contract_service::ContractService;
use workbench_api::services::discovery_service::DiscoveryService;

const TOKEN: &str = "test-workbench-token";
const ORIGIN: &str = "http://127.0.0.1:5173";

#[tokio::test]
async fn start_returns_preparing_before_background_execution_passes() {
    let fixture = RunApiFixture::new(Arc::new(SuccessfulFactory));

    let started = fixture
        .request(
            Method::POST,
            &format!("/api/tasks/{}/runs", fixture.task_id),
            true,
        )
        .await;

    assert_eq!(started.status, StatusCode::ACCEPTED, "{}", started.body);
    assert_eq!(started.body["status"], "preparing");
    assert_eq!(started.body["task_id"], fixture.task_id);
    let run_id = started.body["id"].as_str().unwrap().to_string();

    let terminal = fixture.wait_for_status(&run_id, "passed").await;
    assert_eq!(terminal["status"], "passed");
    assert_eq!(terminal["stage"], "run_passed");
    assert_eq!(terminal["attempt"], 1);
    assert_eq!(terminal["source_snapshot_hash"].as_str().unwrap().len(), 64);
    assert!(fixture
        .project_root
        .join(".ai-dev/evidence")
        .join(&fixture.task_id)
        .join(&run_id)
        .join("manifest.json")
        .is_file());
}

#[tokio::test]
async fn unavailable_capabilities_return_conflict_before_run_creation() {
    let fixture = RunApiFixture::new(Arc::new(UnavailableFactory));

    let response = fixture
        .request(
            Method::POST,
            &format!("/api/tasks/{}/runs", fixture.task_id),
            true,
        )
        .await;

    assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.body);
    assert_eq!(response.body["details"]["maker_available"], false);
    assert_eq!(response.body["details"]["checker_available"], false);
    let run_count: i64 = fixture
        .connection()
        .query_row(
            "SELECT COUNT(*) FROM runs
             WHERE status IN ('queued', 'preparing', 'running', 'verifying', 'reviewing')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(run_count, 0);
}

#[tokio::test]
async fn active_change_intake_locks_run_start_before_creation() {
    let fixture = RunApiFixture::new(Arc::new(SuccessfulFactory));
    seed_active_change_intake(&fixture.database_path, &fixture.task_id);

    let response = fixture
        .request(
            Method::POST,
            &format!("/api/tasks/{}/runs", fixture.task_id),
            true,
        )
        .await;

    assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.body);
    assert!(response.body["error"]
        .as_str()
        .unwrap()
        .contains("active Change Intake"));
    let run_count: i64 = fixture
        .connection()
        .query_row(
            "SELECT COUNT(*) FROM runs
             WHERE status IN ('queued', 'preparing', 'running', 'verifying', 'reviewing')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(run_count, 0);
}

#[tokio::test]
async fn terminal_change_intake_history_does_not_lock_a_ready_task() {
    let fixture = RunApiFixture::new(Arc::new(SuccessfulFactory));
    seed_active_change_intake(&fixture.database_path, &fixture.task_id);
    fixture
        .connection()
        .execute(
            "UPDATE change_intake_sessions SET status = 'cancelled'
             WHERE id = 'change_intake_active'",
            [],
        )
        .unwrap();

    let response = fixture
        .request(
            Method::POST,
            &format!("/api/tasks/{}/runs", fixture.task_id),
            true,
        )
        .await;

    assert_eq!(response.status, StatusCode::ACCEPTED, "{}", response.body);
    assert_eq!(response.body["status"], "preparing");
}

#[tokio::test]
async fn missing_verification_executable_returns_conflict_before_run_creation() {
    let fixture = RunApiFixture::new(Arc::new(SuccessfulFactory));
    fixture
        .connection()
        .execute(
            "UPDATE loop_contracts
             SET verification_commands_json = '[\"./gradlew test\"]'
             WHERE task_id = ?1",
            [&fixture.task_id],
        )
        .unwrap();

    let response = fixture
        .request(
            Method::POST,
            &format!("/api/tasks/{}/runs", fixture.task_id),
            true,
        )
        .await;

    assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.body);
    assert_eq!(response.body["details"]["maker_available"], true);
    assert_eq!(response.body["details"]["verifier_available"], false);
    assert_eq!(response.body["details"]["checker_available"], true);
    let run_count: i64 = fixture
        .connection()
        .query_row("SELECT COUNT(*) FROM runs", [], |row| row.get(0))
        .unwrap();
    assert_eq!(run_count, 0);
}

#[tokio::test]
async fn repeated_cancel_is_durable_idempotent_and_reaches_one_terminal_event() {
    let factory = Arc::new(CancellableFactory::default());
    let fixture = RunApiFixture::new(factory.clone());
    let started = fixture
        .request(
            Method::POST,
            &format!("/api/tasks/{}/runs", fixture.task_id),
            true,
        )
        .await;
    let run_id = started.body["id"].as_str().unwrap().to_string();
    for _ in 0..100 {
        if factory.planning_started.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(factory.planning_started.load(Ordering::SeqCst));

    let first = fixture
        .request(Method::POST, &format!("/api/runs/{run_id}/cancel"), true)
        .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    let requested_at = first.body["cancellation_requested_at"]
        .as_str()
        .unwrap()
        .to_string();
    let terminal = fixture.wait_for_status(&run_id, "cancelled").await;
    assert_eq!(terminal["status"], "cancelled");

    let second = fixture
        .request(Method::POST, &format!("/api/runs/{run_id}/cancel"), true)
        .await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.body);
    assert_eq!(second.body["cancellation_requested_at"], requested_at);
    assert_eq!(second.body["status"], "cancelled");
    let connection = fixture.connection();
    let requested_events: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM run_events
             WHERE run_id = ?1 AND event_type = 'run_cancellation_requested'",
            [&run_id],
            |row| row.get(0),
        )
        .unwrap();
    let terminal_events: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM run_events
             WHERE run_id = ?1 AND event_type = 'run_cancelled'",
            [&run_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(requested_events, 1);
    assert_eq!(terminal_events, 1);
}

#[tokio::test]
async fn second_project_run_returns_the_active_run_identifiers() {
    let factory = Arc::new(CancellableFactory::default());
    let fixture = RunApiFixture::new(factory.clone());
    let first = fixture
        .request(
            Method::POST,
            &format!("/api/tasks/{}/runs", fixture.task_id),
            true,
        )
        .await;
    let run_id = first.body["id"].as_str().unwrap().to_string();
    for _ in 0..100 {
        if factory.planning_started.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let second = fixture
        .request(
            Method::POST,
            &format!("/api/tasks/{}/runs", fixture.second_task_id),
            true,
        )
        .await;

    assert_eq!(second.status, StatusCode::CONFLICT, "{}", second.body);
    assert_eq!(second.body["details"]["active_run_id"], run_id);
    assert_eq!(second.body["details"]["active_task_id"], fixture.task_id);
    assert!(second.body["details"]["active_demand_id"].is_string());
    fixture
        .request(Method::POST, &format!("/api/runs/{run_id}/cancel"), true)
        .await;
    fixture.wait_for_status(&run_id, "cancelled").await;
}

#[tokio::test]
async fn cancel_during_verification_reaches_cancelled() {
    assert_phase_cancellation(WaitingPhase::Verification).await;
}

#[tokio::test]
async fn cancel_during_checker_reaches_cancelled() {
    assert_phase_cancellation(WaitingPhase::Checker).await;
}

#[tokio::test]
async fn background_agent_panic_is_persisted_and_clears_the_live_handle() {
    let fixture = RunApiFixture::new(Arc::new(PanicExecutionFactory));
    let started = fixture
        .request(
            Method::POST,
            &format!("/api/tasks/{}/runs", fixture.task_id),
            true,
        )
        .await;
    let run_id = started.body["id"].as_str().unwrap().to_string();

    let terminal = fixture.wait_for_status(&run_id, "failed").await;

    assert_eq!(terminal["stage"], "run_failed");
    assert!(!fixture
        .runtime
        .has_active_handle(&RunId::new(&run_id))
        .unwrap());
    let failures: i64 = fixture
        .connection()
        .query_row(
            "SELECT COUNT(*) FROM run_events
             WHERE run_id = ?1 AND event_type = 'run_failed'",
            [&run_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(failures, 1);
}

#[tokio::test]
async fn terminal_persistence_failure_retains_the_live_handle() {
    let panicked = Arc::new(AtomicBool::new(false));
    let fixture = RunApiFixture::new(Arc::new(SignaledPanicFactory {
        panicked: panicked.clone(),
    }));
    fixture
        .connection()
        .execute_batch(
            "CREATE TRIGGER reject_runtime_failure
             BEFORE INSERT ON run_events
             WHEN NEW.event_type = 'run_failed'
             BEGIN SELECT RAISE(FAIL, 'injected terminal persistence failure'); END;",
        )
        .unwrap();
    let started = fixture
        .request(
            Method::POST,
            &format!("/api/tasks/{}/runs", fixture.task_id),
            true,
        )
        .await;
    let run_id = started.body["id"].as_str().unwrap().to_string();

    for _ in 0..100 {
        if panicked.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(panicked.load(Ordering::SeqCst));
    tokio::time::sleep(Duration::from_millis(50)).await;

    assert!(fixture
        .runtime
        .has_active_handle(&RunId::new(&run_id))
        .unwrap());
    let status: String = fixture
        .connection()
        .query_row("SELECT status FROM runs WHERE id = ?1", [&run_id], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(matches!(
        status.as_str(),
        "preparing" | "running" | "verifying" | "reviewing"
    ));
}

async fn assert_phase_cancellation(phase: WaitingPhase) {
    let factory = Arc::new(PhaseCancellableFactory::new(phase));
    let fixture = RunApiFixture::new(factory.clone());
    let started = fixture
        .request(
            Method::POST,
            &format!("/api/tasks/{}/runs", fixture.task_id),
            true,
        )
        .await;
    let run_id = started.body["id"].as_str().unwrap().to_string();
    for _ in 0..200 {
        if factory.phase_started.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(factory.phase_started.load(Ordering::SeqCst));
    let response = fixture
        .request(Method::POST, &format!("/api/runs/{run_id}/cancel"), true)
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    fixture.wait_for_status(&run_id, "cancelled").await;
    let cancelled_events: i64 = fixture
        .connection()
        .query_row(
            "SELECT COUNT(*) FROM run_events
             WHERE run_id = ?1 AND event_type = 'run_cancelled'",
            [&run_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(cancelled_events, 1);
}

#[tokio::test]
async fn sse_requires_browser_session_auth_resumes_after_cursor_and_closes_at_terminal() {
    let fixture = RunApiFixture::new(Arc::new(SuccessfulFactory));
    let started = fixture
        .request(
            Method::POST,
            &format!("/api/tasks/{}/runs", fixture.task_id),
            true,
        )
        .await;
    let run_id = started.body["id"].as_str().unwrap().to_string();
    fixture.wait_for_status(&run_id, "passed").await;

    let missing = fixture
        .raw_request(
            Method::GET,
            &format!("/api/runs/{run_id}/events/stream"),
            None,
            None,
        )
        .await;
    assert_eq!(missing.status, StatusCode::UNAUTHORIZED);
    let wrong_origin = fixture
        .raw_request(
            Method::GET,
            &format!("/api/runs/{run_id}/events/stream"),
            Some("http://example.test"),
            Some(TOKEN),
        )
        .await;
    assert_eq!(wrong_origin.status, StatusCode::FORBIDDEN);

    let proxied_same_origin = fixture
        .raw_request(
            Method::GET,
            &format!("/api/runs/{run_id}/events/stream"),
            None,
            Some(TOKEN),
        )
        .await;
    assert_eq!(proxied_same_origin.status, StatusCode::OK);
    assert!(proxied_same_origin
        .body
        .as_str()
        .unwrap()
        .contains("event: run_passed"));

    let connection = fixture.connection();
    let cursor: i64 = connection
        .query_row(
            "SELECT MIN(seq) FROM run_events WHERE run_id = ?1",
            [&run_id],
            |row| row.get(0),
        )
        .unwrap();
    let response = fixture
        .raw_request(
            Method::GET,
            &format!("/api/runs/{run_id}/events/stream?after_seq={cursor}"),
            Some(ORIGIN),
            Some(TOKEN),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK);
    let text = response.body.as_str().unwrap();
    assert!(!text.contains(&format!("id: {cursor}\n")));
    assert!(text.contains("event: run_passed"));
    let emitted_ids = text
        .lines()
        .filter_map(|line| line.strip_prefix("id: "))
        .map(|value| value.parse::<i64>().unwrap())
        .collect::<Vec<_>>();
    assert!(emitted_ids.iter().all(|seq| *seq > cursor));
    assert!(emitted_ids.windows(2).all(|pair| pair[0] < pair[1]));
}

#[tokio::test]
async fn sse_emits_a_heartbeat_while_the_run_is_active() {
    let factory = Arc::new(CancellableFactory::default());
    let fixture = RunApiFixture::new(factory.clone());
    let started = fixture
        .request(
            Method::POST,
            &format!("/api/tasks/{}/runs", fixture.task_id),
            true,
        )
        .await;
    let run_id = started.body["id"].as_str().unwrap().to_string();
    for _ in 0..100 {
        if factory.planning_started.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let cursor: i64 = fixture
        .connection()
        .query_row(
            "SELECT MAX(seq) FROM run_events WHERE run_id = ?1",
            [&run_id],
            |row| row.get(0),
        )
        .unwrap();
    let request = Request::builder()
        .method(Method::GET)
        .uri(format!(
            "/api/runs/{run_id}/events/stream?after_seq={cursor}"
        ))
        .header(header::ORIGIN, ORIGIN)
        .header("x-workbench-token", TOKEN)
        .body(Body::empty())
        .unwrap();
    let response = fixture.router.clone().oneshot(request).await.unwrap();
    let mut body = response.into_body();
    let frame = tokio::time::timeout(Duration::from_secs(3), body.frame())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let data = frame.into_data().unwrap();
    assert!(String::from_utf8_lossy(&data).contains(": heartbeat"));
    fixture
        .request(Method::POST, &format!("/api/runs/{run_id}/cancel"), true)
        .await;
    fixture.wait_for_status(&run_id, "cancelled").await;
}

#[tokio::test]
async fn sse_reports_storage_failure_before_closing() {
    let factory = Arc::new(CancellableFactory::default());
    let fixture = RunApiFixture::new(factory.clone());
    let started = fixture
        .request(
            Method::POST,
            &format!("/api/tasks/{}/runs", fixture.task_id),
            true,
        )
        .await;
    let run_id = started.body["id"].as_str().unwrap().to_string();
    for _ in 0..100 {
        if factory.planning_started.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let request = Request::builder()
        .method(Method::GET)
        .uri(format!("/api/runs/{run_id}/events/stream"))
        .header(header::ORIGIN, ORIGIN)
        .header("x-workbench-token", TOKEN)
        .body(Body::empty())
        .unwrap();
    let response = fixture.router.clone().oneshot(request).await.unwrap();
    let mut body = response.into_body();
    tokio::time::sleep(Duration::from_millis(150)).await;
    fixture
        .connection()
        .execute_batch("DROP TABLE run_events;")
        .unwrap();

    let streamed = tokio::time::timeout(Duration::from_secs(2), async {
        let mut streamed = String::new();
        while let Some(frame) = body.frame().await {
            let frame = frame.unwrap();
            if let Ok(data) = frame.into_data() {
                streamed.push_str(&String::from_utf8_lossy(&data));
                if streamed.contains("event: runtime_error") {
                    break;
                }
            }
        }
        streamed
    })
    .await;
    factory.cancelled.store(true, Ordering::SeqCst);

    let streamed = streamed.unwrap();
    assert!(streamed.contains("event: runtime_error"), "{streamed}");
    assert!(streamed.contains("run event stream storage failure"));
}

struct SuccessfulFactory;

impl TaskRuntimeFactory for SuccessfulFactory {
    fn check_capabilities(&self) -> Result<RuntimeCapabilities, RuntimeError> {
        Ok(RuntimeCapabilities {
            adapter_kind: "fake".to_string(),
            maker_available: true,
            verifier_available: true,
            checker_available: true,
        })
    }

    fn create_bundle(&self, _run_id: &RunId) -> Result<TaskRuntimeBundle, RuntimeError> {
        let maker = ScriptedFakeAdapter::new(vec![FakeIteration::new(
            AgentProposal::new(
                "Implement the bounded change",
                vec![ActionRequest::new(
                    ActionClass::ModifyProjectFiles,
                    "src/feature.rs",
                )],
            ),
            IterationResult::changed("workspace-v1", vec!["src/feature.rs"])
                .with_summary("Implemented the bounded change")
                .with_change_summary("Created src/feature.rs inside the confirmed boundary")
                .recommending_completion(),
        )]);
        Ok(TaskRuntimeBundle {
            maker: Box::new(maker),
            verifier: Box::new(ScriptedVerificationRunner::new(vec![
                VerificationResult::passed("all deterministic checks passed"),
            ])),
            checker: Box::new(ScriptedReviewer::new(vec![ReviewerResult::approved(
                "the change satisfies the frozen contract",
            )])),
            cancellation: RunCancellation::noop(),
        })
    }
}

struct UnavailableFactory;

impl TaskRuntimeFactory for UnavailableFactory {
    fn check_capabilities(&self) -> Result<RuntimeCapabilities, RuntimeError> {
        Ok(RuntimeCapabilities {
            adapter_kind: "fake".to_string(),
            maker_available: false,
            verifier_available: true,
            checker_available: false,
        })
    }

    fn create_bundle(&self, _run_id: &RunId) -> Result<TaskRuntimeBundle, RuntimeError> {
        panic!("unavailable capabilities must prevent bundle creation")
    }
}

struct PanicExecutionFactory;

impl TaskRuntimeFactory for PanicExecutionFactory {
    fn check_capabilities(&self) -> Result<RuntimeCapabilities, RuntimeError> {
        Ok(RuntimeCapabilities {
            adapter_kind: "fake".to_string(),
            maker_available: true,
            verifier_available: true,
            checker_available: true,
        })
    }

    fn create_bundle(&self, _run_id: &RunId) -> Result<TaskRuntimeBundle, RuntimeError> {
        Ok(TaskRuntimeBundle {
            maker: Box::new(PanickingMaker),
            verifier: Box::new(ScriptedVerificationRunner::new(vec![])),
            checker: Box::new(ScriptedReviewer::new(vec![])),
            cancellation: RunCancellation::noop(),
        })
    }
}

struct SignaledPanicFactory {
    panicked: Arc<AtomicBool>,
}

impl TaskRuntimeFactory for SignaledPanicFactory {
    fn check_capabilities(&self) -> Result<RuntimeCapabilities, RuntimeError> {
        Ok(RuntimeCapabilities {
            adapter_kind: "fake".to_string(),
            maker_available: true,
            verifier_available: true,
            checker_available: true,
        })
    }

    fn create_bundle(&self, _run_id: &RunId) -> Result<TaskRuntimeBundle, RuntimeError> {
        Ok(TaskRuntimeBundle {
            maker: Box::new(SignaledPanickingMaker {
                panicked: self.panicked.clone(),
            }),
            verifier: Box::new(ScriptedVerificationRunner::new(vec![])),
            checker: Box::new(ScriptedReviewer::new(vec![])),
            cancellation: RunCancellation::noop(),
        })
    }
}

struct SignaledPanickingMaker {
    panicked: Arc<AtomicBool>,
}

impl AgentAdapter for SignaledPanickingMaker {
    fn kind(&self) -> &str {
        "fake"
    }

    fn propose(&mut self, _context: &IterationContext) -> Result<AgentProposal, AgentAdapterError> {
        self.panicked.store(true, Ordering::SeqCst);
        panic!("injected background panic")
    }

    fn execute(
        &mut self,
        _context: &IterationContext,
        _proposal: &AgentProposal,
        _authorized_actions: &[ActionRequest],
    ) -> Result<IterationResult, AgentAdapterError> {
        unreachable!()
    }
}

struct PanickingMaker;

impl AgentAdapter for PanickingMaker {
    fn kind(&self) -> &str {
        "fake"
    }

    fn propose(&mut self, _context: &IterationContext) -> Result<AgentProposal, AgentAdapterError> {
        panic!("injected background panic")
    }

    fn execute(
        &mut self,
        _context: &IterationContext,
        _proposal: &AgentProposal,
        _authorized_actions: &[ActionRequest],
    ) -> Result<IterationResult, AgentAdapterError> {
        unreachable!()
    }
}

#[derive(Default)]
struct CancellableFactory {
    planning_started: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
}

impl TaskRuntimeFactory for CancellableFactory {
    fn check_capabilities(&self) -> Result<RuntimeCapabilities, RuntimeError> {
        Ok(RuntimeCapabilities {
            adapter_kind: "fake".to_string(),
            maker_available: true,
            verifier_available: true,
            checker_available: true,
        })
    }

    fn create_bundle(&self, _run_id: &RunId) -> Result<TaskRuntimeBundle, RuntimeError> {
        let maker = WaitingMaker {
            planning_started: self.planning_started.clone(),
            cancelled: self.cancelled.clone(),
        };
        let cancelled = self.cancelled.clone();
        Ok(TaskRuntimeBundle {
            maker: Box::new(maker),
            verifier: Box::new(ScriptedVerificationRunner::new(vec![])),
            checker: Box::new(ScriptedReviewer::new(vec![])),
            cancellation: RunCancellation::new(
                move |_| {
                    cancelled.store(true, Ordering::SeqCst);
                    Ok(())
                },
                |_| Ok(()),
                |_| Ok(()),
            ),
        })
    }
}

struct WaitingMaker {
    planning_started: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WaitingPhase {
    Verification,
    Checker,
}

struct PhaseCancellableFactory {
    phase: WaitingPhase,
    phase_started: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
}

impl PhaseCancellableFactory {
    fn new(phase: WaitingPhase) -> Self {
        Self {
            phase,
            phase_started: Arc::new(AtomicBool::new(false)),
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl TaskRuntimeFactory for PhaseCancellableFactory {
    fn check_capabilities(&self) -> Result<RuntimeCapabilities, RuntimeError> {
        Ok(RuntimeCapabilities {
            adapter_kind: "fake".to_string(),
            maker_available: true,
            verifier_available: true,
            checker_available: true,
        })
    }

    fn create_bundle(&self, _run_id: &RunId) -> Result<TaskRuntimeBundle, RuntimeError> {
        let maker = successful_maker();
        let verifier: Box<dyn VerificationRunner + Send> =
            if self.phase == WaitingPhase::Verification {
                Box::new(WaitingVerifier {
                    started: self.phase_started.clone(),
                    cancelled: self.cancelled.clone(),
                })
            } else {
                Box::new(ScriptedVerificationRunner::new(vec![
                    VerificationResult::passed("all checks passed"),
                ]))
            };
        let checker: Box<dyn ChangeReviewer + Send> = if self.phase == WaitingPhase::Checker {
            Box::new(WaitingChecker {
                started: self.phase_started.clone(),
                cancelled: self.cancelled.clone(),
            })
        } else {
            Box::new(ScriptedReviewer::new(vec![ReviewerResult::approved(
                "approved",
            )]))
        };
        let cancelled = self.cancelled.clone();
        Ok(TaskRuntimeBundle {
            maker: Box::new(maker),
            verifier,
            checker,
            cancellation: RunCancellation::new(
                |_| Ok(()),
                move |_| {
                    cancelled.store(true, Ordering::SeqCst);
                    Ok(())
                },
                {
                    let cancelled = self.cancelled.clone();
                    move |_| {
                        cancelled.store(true, Ordering::SeqCst);
                        Ok(())
                    }
                },
            ),
        })
    }
}

struct WaitingVerifier {
    started: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
}

impl VerificationRunner for WaitingVerifier {
    fn verify(
        &mut self,
        _context: &VerificationContext,
        _result: &IterationResult,
    ) -> Result<VerificationResult, ReviewError> {
        self.started.store(true, Ordering::SeqCst);
        while !self.cancelled.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        Err(ReviewError::Runtime("verification cancelled".to_string()))
    }
}

struct WaitingChecker {
    started: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
}

impl ChangeReviewer for WaitingChecker {
    fn review(
        &mut self,
        _context: &ReviewContext,
        _result: &IterationResult,
        _verification: &VerificationResult,
    ) -> Result<ReviewerResult, ReviewError> {
        self.started.store(true, Ordering::SeqCst);
        while !self.cancelled.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        Err(ReviewError::Runtime("Checker cancelled".to_string()))
    }
}

fn successful_maker() -> ScriptedFakeAdapter {
    ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "Implement the bounded change",
            vec![ActionRequest::new(
                ActionClass::ModifyProjectFiles,
                "src/feature.rs",
            )],
        ),
        IterationResult::changed("workspace-v1", vec!["src/feature.rs"])
            .with_summary("Implemented the bounded change")
            .with_change_summary("Created src/feature.rs")
            .recommending_completion(),
    )])
}

impl AgentAdapter for WaitingMaker {
    fn kind(&self) -> &str {
        "fake"
    }

    fn propose(&mut self, _context: &IterationContext) -> Result<AgentProposal, AgentAdapterError> {
        self.planning_started.store(true, Ordering::SeqCst);
        while !self.cancelled.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        Err(AgentAdapterError::Runtime(
            "scripted Maker cancelled".to_string(),
        ))
    }

    fn execute(
        &mut self,
        _context: &IterationContext,
        _proposal: &AgentProposal,
        _authorized_actions: &[ActionRequest],
    ) -> Result<IterationResult, AgentAdapterError> {
        panic!("cancelled planning must not reach execution")
    }
}

struct RunApiFixture {
    _temp: TempDir,
    database_path: std::path::PathBuf,
    router: axum::Router,
    runtime: TaskExecutionRuntime,
    project_root: std::path::PathBuf,
    task_id: String,
    second_task_id: String,
}

impl RunApiFixture {
    fn new(factory: Arc<dyn TaskRuntimeFactory>) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let project_root = temp.path().join("target-project");
        std::fs::create_dir(&project_root).unwrap();
        std::fs::write(
            project_root.join("Cargo.toml"),
            "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        let database_path = temp.path().join("workbench.db");
        let db = Database::open(&database_path).unwrap();
        let projects = ProjectRepository::new(db.clone());
        let demands = DemandRepository::new(db.clone());
        let acknowledgements = PolicyAcknowledgementRepository::new(db.clone());
        let policy = bundled_policy().unwrap();
        workbench_api::db::repositories::SystemLoopPolicyRepository::new(db.clone())
            .upsert(&policy)
            .unwrap();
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
            .create(&project.id, "Demand", "Build a bounded task loop")
            .unwrap();
        let service = DiscoveryService::new(db.clone());
        let session = service
            .create_session(&project.id, &demand.id, &policy.reference())
            .unwrap();
        complete_discovery(&service, &session.id);
        let plan = DeliveryPlanRepository::new(db.clone())
            .find_for_session(&session.id)
            .unwrap()
            .unwrap();
        let contracts = ContractService::new(db.clone());
        let repository = LoopContractRepository::new(db.clone());
        let first_contract_id = plan.contract_ids[0].clone();
        let second_contract_id = plan.contract_ids[1].clone();
        contracts.confirm(&first_contract_id).unwrap();
        contracts.confirm(&second_contract_id).unwrap();
        let task_id = repository
            .find(&first_contract_id)
            .unwrap()
            .unwrap()
            .task_id
            .to_string();
        let second_task_id = repository
            .find(&second_contract_id)
            .unwrap()
            .unwrap()
            .task_id
            .to_string();
        let state = AppState::with_runtime_factory(
            db.clone(),
            TOKEN.to_string(),
            ORIGIN.parse().unwrap(),
            factory,
        )
        .unwrap();
        let runtime = state.runtime.clone();
        Self {
            _temp: temp,
            database_path,
            router: build_router_with_state(state),
            runtime,
            project_root,
            task_id,
            second_task_id,
        }
    }

    fn connection(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(&self.database_path).unwrap()
    }

    async fn request(&self, method: Method, uri: &str, authenticated: bool) -> ApiResponse {
        self.raw_request(
            method,
            uri,
            authenticated.then_some(ORIGIN),
            authenticated.then_some(TOKEN),
        )
        .await
    }

    async fn raw_request(
        &self,
        method: Method,
        uri: &str,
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
        let response = self
            .router
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let body = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).to_string()));
        ApiResponse { status, body }
    }

    async fn wait_for_status(&self, run_id: &str, expected: &str) -> Value {
        for _ in 0..100 {
            let response = self
                .request(Method::GET, &format!("/api/runs/{run_id}"), false)
                .await;
            if response.body["status"] == expected {
                return response.body;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("run {run_id} did not reach {expected}")
    }
}

struct ApiResponse {
    status: StatusCode,
    body: Value,
}

fn seed_active_change_intake(database_path: &std::path::Path, task_id: &str) {
    let connection = rusqlite::Connection::open(database_path).unwrap();
    connection
        .execute(
            "INSERT INTO runs
             (id, task_id, loop_contract_id, source_snapshot_id, source_snapshot_hash,
              task_context_hash, adapter_kind, status, attempt)
             SELECT 'run_fixture', t.id, t.loop_contract_id, t.source_snapshot_id,
                    c.source_snapshot_hash, t.task_context_hash, 'fake', 'failed', 99
             FROM internal_tasks t JOIN loop_contracts c ON c.id = t.loop_contract_id
             WHERE t.id = ?1",
            [task_id],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO acceptance_records
             (id, project_id, demand_id, task_id, run_id, policy_id, policy_version,
              policy_hash, policy_acknowledgement_id, presentation_locale,
              presentation_version, presentation_hash, presentation_acknowledgement_id,
              decision, reason, source_snapshot_id, source_snapshot_hash, task_context_hash,
              loop_contract_id, loop_contract_hash, evidence_manifest_hash,
              change_summary_hash, reviewer_result_hash, record_path, record_hash)
             SELECT 'acceptance_fixture', t.project_id, t.demand_id, t.id, 'run_fixture',
                    pa.policy_id, pa.policy_version, pa.policy_hash, pa.id,
                    ppa.locale, ppa.presentation_version, ppa.presentation_hash, ppa.id,
                    'change_requested', 'fixture', t.source_snapshot_id,
                    c.source_snapshot_hash, t.task_context_hash, t.loop_contract_id,
                    'contract_hash', 'manifest_hash', 'change_hash', 'reviewer_hash',
                    '.ai-dev/acceptance/fixture.md', 'record_hash'
             FROM internal_tasks t
             JOIN loop_contracts c ON c.id = t.loop_contract_id
             JOIN project_policy_acknowledgements pa ON pa.project_id = t.project_id
             JOIN project_policy_presentation_acknowledgements ppa
               ON ppa.project_id = t.project_id AND ppa.policy_id = pa.policy_id
              AND ppa.policy_version = pa.policy_version AND ppa.policy_hash = pa.policy_hash
             WHERE t.id = ?1 LIMIT 1",
            [task_id],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO change_intake_sessions
             (id, project_id, demand_id, acceptance_id, run_id, task_id, loop_contract_id,
              source_snapshot_id, policy_id, policy_version, policy_hash,
              policy_acknowledgement_id, presentation_locale, presentation_version,
              presentation_hash, presentation_acknowledgement_id, status, stage, context_hash,
              draft_path)
             SELECT 'change_intake_active', t.project_id, t.demand_id, a.id,
                    a.run_id, t.id, t.loop_contract_id, t.source_snapshot_id,
                    a.policy_id, a.policy_version, a.policy_hash, a.policy_acknowledgement_id,
                    a.presentation_locale, a.presentation_version, a.presentation_hash,
                    a.presentation_acknowledgement_id,
                    'created', 'load_context', 'context_hash',
                    '.ai-dev/change-intake/demand_fixture/change_intake_active/draft.md'
             FROM internal_tasks t JOIN acceptance_records a ON a.task_id = t.id
             WHERE t.id = ?1",
            [task_id],
        )
        .unwrap();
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
    let freeze_subject = service
        .confirmation_subject(
            session_id,
            DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
        )
        .unwrap();
    service
        .record_user_confirmation(
            session_id,
            DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
            freeze_subject,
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
                "First vertical slice",
                "Deliver one testable path",
                vec!["The task produces observable evidence"],
                vec![
                    NewDiscoveryTask::new(
                        "Implement vertical slice",
                        "Implement only the confirmed slice",
                        "Complete the first vertical slice",
                    ),
                    NewDiscoveryTask::new(
                        "Implement follow-up slice",
                        "Implement only the second confirmed slice",
                        "Complete the second vertical slice",
                    ),
                ],
            )]),
        )
        .unwrap();
    service
        .transition(session_id, DiscoverySessionStatus::AwaitingPlanConfirmation)
        .unwrap();
    let plan_subject = service
        .confirmation_subject(session_id, DiscoveryCheckpoint::DeliveryPlanConfirmation)
        .unwrap();
    service
        .record_user_confirmation(
            session_id,
            DiscoveryCheckpoint::DeliveryPlanConfirmation,
            plan_subject,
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
