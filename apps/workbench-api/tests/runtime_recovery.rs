use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use tempfile::TempDir;

use workbench_api::agent::adapter::{ActionClass, ActionRequest, AgentProposal, IterationResult};
use workbench_api::agent::fake::{
    FakeIteration, ScriptedFakeAdapter, ScriptedReviewer, ScriptedVerificationRunner,
};
use workbench_api::app::AppState;
use workbench_api::db::repositories::{
    DeliveryPlanRepository, DemandRepository, LoopContractRepository,
    PolicyAcknowledgementRepository, PolicyPresentationAcknowledgementRepository,
    ProjectRepository, RunRepository, SystemLoopPolicyRepository,
    SystemPolicyPresentationRepository,
};
use workbench_api::db::Database;
use workbench_api::domain::discovery::{
    DiscoveryCheckpoint, DiscoveryDomainResolution, DiscoverySessionStatus, NewDeliveryPlan,
    NewDiscoveryStory, NewDiscoveryTask, REQUIRED_DISCOVERY_DOMAINS, REQUIRED_READINESS_GATES,
};
use workbench_api::domain::ids::{DiscoverySessionId, RunId, TaskId};
use workbench_api::domain::run::RunStatus;
use workbench_api::orchestration::coordinator::LoopCoordinator;
use workbench_api::orchestration::reviewer::{ReviewerResult, VerificationResult};
use workbench_api::orchestration::runtime::{
    RunCancellation, RuntimeCapabilities, RuntimeError, RuntimeOrphanReport, TaskRuntimeBundle,
    TaskRuntimeFactory,
};
use workbench_api::policies::demand_discovery::bundled_policy;
use workbench_api::policies::presentation::bundled_presentation;
use workbench_api::services::contract_service::ContractService;
use workbench_api::services::discovery_service::DiscoveryService;

const TOKEN: &str = "test-workbench-token";
const ORIGIN: &str = "http://127.0.0.1:5173";

#[tokio::test]
async fn startup_resumes_a_safe_preparing_run() {
    let fixture = RecoveryFixture::new();
    let run = LoopCoordinator::new(fixture.db.clone())
        .prepare_run(&fixture.task_id, "fake")
        .unwrap();

    let state = AppState::with_runtime_factory_reconciled(
        fixture.db.clone(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
        Arc::new(SuccessfulFactory),
    )
    .unwrap();

    assert_eq!(state.recovery_report.resumed, 1);
    for _ in 0..100 {
        let current = RunRepository::new(fixture.db.clone())
            .find(&run.id)
            .unwrap()
            .unwrap();
        if current.status == RunStatus::Passed {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("recovered run did not reach passed");
}

#[tokio::test]
async fn startup_blocks_a_prepared_iteration_without_replaying_mutation() {
    let fixture = RecoveryFixture::new();
    let run = LoopCoordinator::new(fixture.db.clone())
        .prepare_run(&fixture.task_id, "fake")
        .unwrap();
    fixture
        .connection()
        .execute(
            "INSERT INTO run_iterations
             (id, run_id, sequence, status, observed_state_hash)
             VALUES ('iteration_interrupted', ?1, 1, 'prepared', '')",
            [run.id.as_str()],
        )
        .unwrap();

    let state = AppState::with_runtime_factory_reconciled(
        fixture.db.clone(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
        Arc::new(PanicFactory),
    )
    .unwrap();

    assert_eq!(state.recovery_report.blocked, 1);
    let current = RunRepository::new(fixture.db.clone())
        .find(&run.id)
        .unwrap()
        .unwrap();
    assert_eq!(current.status, RunStatus::Blocked);
    let connection = fixture.connection();
    let iteration_status: String = connection
        .query_row(
            "SELECT status FROM run_iterations WHERE id = 'iteration_interrupted'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(iteration_status, "interrupted");
    let run_blocked: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM run_events
             WHERE run_id = ?1 AND event_type = 'run_blocked'",
            [run.id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(run_blocked, 1);
}

#[tokio::test]
async fn startup_honors_a_durable_cancellation_before_capability_checks() {
    let fixture = RecoveryFixture::new();
    let runs = RunRepository::new(fixture.db.clone());
    let run = LoopCoordinator::new(fixture.db.clone())
        .prepare_run(&fixture.task_id, "fake")
        .unwrap();
    runs.request_cancellation(&run.id).unwrap();

    let state = AppState::with_runtime_factory_reconciled(
        fixture.db.clone(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
        Arc::new(PanicFactory),
    )
    .unwrap();

    assert_eq!(state.recovery_report.cancelled, 1);
    assert_eq!(
        runs.find(&run.id).unwrap().unwrap().status,
        RunStatus::Cancelled
    );
    let cancelled_events: i64 = fixture
        .connection()
        .query_row(
            "SELECT COUNT(*) FROM run_events
             WHERE run_id = ?1 AND event_type = 'run_cancelled'",
            [run.id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(cancelled_events, 1);
}

#[tokio::test]
async fn startup_finalizes_a_persisted_passed_candidate_without_runtime_capabilities() {
    let fixture = RecoveryFixture::new();
    let connection = fixture.connection();
    connection
        .execute_batch(
            "CREATE TRIGGER hold_passed_candidate
             BEFORE INSERT ON run_events
             WHEN NEW.event_type = 'run_passed'
             BEGIN SELECT RAISE(FAIL, 'hold passed candidate'); END;",
        )
        .unwrap();
    let coordinator = LoopCoordinator::new(fixture.db.clone());
    let run = coordinator.prepare_run(&fixture.task_id, "fake").unwrap();
    let mut bundle = SuccessfulFactory.create_bundle(&run.id).unwrap();
    coordinator
        .execute_prepared_run(
            &run.id,
            &fixture.task_id,
            bundle.maker.as_mut(),
            bundle.verifier.as_mut(),
            bundle.checker.as_mut(),
        )
        .unwrap_err();
    connection
        .execute_batch("DROP TRIGGER hold_passed_candidate;")
        .unwrap();

    let state = AppState::with_runtime_factory_reconciled(
        fixture.db.clone(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
        Arc::new(PanicFactory),
    )
    .unwrap();

    assert_eq!(state.recovery_report.resumed, 1);
    assert_eq!(
        RunRepository::new(fixture.db.clone())
            .find(&run.id)
            .unwrap()
            .unwrap()
            .status,
        RunStatus::Passed
    );
}

#[tokio::test]
async fn startup_reconciles_orphans_before_resuming_runs() {
    let fixture = RecoveryFixture::new();
    let run = LoopCoordinator::new(fixture.db.clone())
        .prepare_run(&fixture.task_id, "fake")
        .unwrap();
    let reconciled = Arc::new(AtomicBool::new(false));

    let state = AppState::with_runtime_factory_reconciled(
        fixture.db.clone(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
        Arc::new(OrderedRecoveryFactory {
            reconciled: reconciled.clone(),
        }),
    )
    .unwrap();

    assert!(reconciled.load(Ordering::SeqCst));
    assert_eq!(state.recovery_report.resumed, 1);
    assert_eq!(state.recovery_report.orphan_processes_terminated, 1);
    for _ in 0..100 {
        if RunRepository::new(fixture.db.clone())
            .find(&run.id)
            .unwrap()
            .unwrap()
            .status
            == RunStatus::Passed
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("recovered run did not reach passed");
}

#[tokio::test]
async fn startup_blocks_one_recovery_error_and_continues_other_runs() {
    let fixture = RecoveryFixture::new();
    let failing_run = LoopCoordinator::new(fixture.db.clone())
        .prepare_run(&fixture.task_id, "fake")
        .unwrap();
    let healthy_task = fixture.add_project_task("Healthy");
    let healthy_run = LoopCoordinator::new(fixture.db.clone())
        .prepare_run(&healthy_task, "fake")
        .unwrap();

    let state = AppState::with_runtime_factory_reconciled(
        fixture.db.clone(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
        Arc::new(SelectiveRecoveryFactory {
            failing_run_id: failing_run.id.clone(),
        }),
    )
    .unwrap();

    assert_eq!(state.recovery_report.blocked, 1);
    assert_eq!(state.recovery_report.recovery_errors, 1);
    assert_eq!(state.recovery_report.resumed, 1);
    assert_eq!(
        RunRepository::new(fixture.db.clone())
            .find(&failing_run.id)
            .unwrap()
            .unwrap()
            .status,
        RunStatus::Blocked
    );
    for _ in 0..100 {
        if RunRepository::new(fixture.db.clone())
            .find(&healthy_run.id)
            .unwrap()
            .unwrap()
            .status
            == RunStatus::Passed
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("healthy recovered run did not reach passed");
}

#[test]
fn startup_reports_malformed_prepared_acceptance_intents() {
    let fixture = RecoveryFixture::new();
    let coordinator = LoopCoordinator::new(fixture.db.clone());
    let run = coordinator.prepare_run(&fixture.task_id, "fake").unwrap();
    let mut bundle = SuccessfulFactory.create_bundle(&run.id).unwrap();
    coordinator
        .execute_prepared_run(
            &run.id,
            &fixture.task_id,
            bundle.maker.as_mut(),
            bundle.verifier.as_mut(),
            bundle.checker.as_mut(),
        )
        .unwrap();
    fixture
        .connection()
        .execute(
            "INSERT INTO acceptance_write_intents
             (id, acceptance_id, run_id, decision_json, expected_state_json,
              projection_json, status)
             VALUES ('intent_invalid', 'acceptance_invalid', ?1, '[]', '{}', '{}', 'prepared')",
            [run.id.as_str()],
        )
        .unwrap();

    let state = AppState::with_runtime_factory_reconciled(
        fixture.db.clone(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
        Arc::new(PanicFactory),
    )
    .unwrap();

    assert_eq!(state.recovery_report.pending_acceptance_intents, 0);
    assert_eq!(state.recovery_report.acceptance_intent_integrity_issues, 1);
    assert_eq!(state.recovery_report.acceptance_intents_failed, 1);
    let intent_status: String = fixture
        .connection()
        .query_row(
            "SELECT status FROM acceptance_write_intents WHERE id = 'intent_invalid'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(intent_status, "failed");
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
        Ok(TaskRuntimeBundle {
            maker: Box::new(ScriptedFakeAdapter::new(vec![FakeIteration::new(
                AgentProposal::new(
                    "Implement the bounded change",
                    vec![ActionRequest::new(
                        ActionClass::ModifyProjectFiles,
                        "src/feature.rs",
                    )],
                ),
                IterationResult::changed("workspace-v1", vec!["src/feature.rs"])
                    .with_summary("Implemented the bounded change")
                    .with_change_summary("Created the confirmed file")
                    .recommending_completion(),
            )])),
            verifier: Box::new(ScriptedVerificationRunner::new(vec![
                VerificationResult::passed("all checks passed"),
            ])),
            checker: Box::new(ScriptedReviewer::new(vec![ReviewerResult::approved(
                "the change satisfies the confirmed contract",
            )])),
            cancellation: RunCancellation::noop(),
        })
    }
}

struct PanicFactory;

impl TaskRuntimeFactory for PanicFactory {
    fn check_capabilities(&self) -> Result<RuntimeCapabilities, RuntimeError> {
        panic!("terminal recovery classification must happen before capability checks")
    }

    fn create_bundle(&self, _run_id: &RunId) -> Result<TaskRuntimeBundle, RuntimeError> {
        panic!("blocked or cancelled recovery must not create a runtime bundle")
    }
}

struct OrderedRecoveryFactory {
    reconciled: Arc<AtomicBool>,
}

impl TaskRuntimeFactory for OrderedRecoveryFactory {
    fn check_capabilities(&self) -> Result<RuntimeCapabilities, RuntimeError> {
        assert!(self.reconciled.load(Ordering::SeqCst));
        SuccessfulFactory.check_capabilities()
    }

    fn create_bundle(&self, run_id: &RunId) -> Result<TaskRuntimeBundle, RuntimeError> {
        SuccessfulFactory.create_bundle(run_id)
    }

    fn reconcile_orphans(&self) -> Result<RuntimeOrphanReport, RuntimeError> {
        self.reconciled.store(true, Ordering::SeqCst);
        Ok(RuntimeOrphanReport {
            terminated: 1,
            already_exited: 0,
            skipped: 0,
        })
    }
}

struct SelectiveRecoveryFactory {
    failing_run_id: RunId,
}

impl TaskRuntimeFactory for SelectiveRecoveryFactory {
    fn check_capabilities(&self) -> Result<RuntimeCapabilities, RuntimeError> {
        SuccessfulFactory.check_capabilities()
    }

    fn create_bundle(&self, run_id: &RunId) -> Result<TaskRuntimeBundle, RuntimeError> {
        if *run_id == self.failing_run_id {
            return Err(RuntimeError::Cancellation(
                "injected per-run recovery failure".to_string(),
            ));
        }
        SuccessfulFactory.create_bundle(run_id)
    }
}

struct RecoveryFixture {
    _temp: TempDir,
    database_path: std::path::PathBuf,
    db: Database,
    task_id: TaskId,
}

impl RecoveryFixture {
    fn new() -> Self {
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
        let policy = bundled_policy().unwrap();
        SystemLoopPolicyRepository::new(db.clone())
            .upsert(&policy)
            .unwrap();
        let project = ProjectRepository::new(db.clone())
            .create("Demo", &project_root)
            .unwrap();
        PolicyAcknowledgementRepository::new(db.clone())
            .acknowledge(&project.id, &policy.reference())
            .unwrap();
        acknowledge_presentation(&db, &project.id);
        let demand = DemandRepository::new(db.clone())
            .create(&project.id, "Demand", "Build a bounded task loop")
            .unwrap();
        let discovery = DiscoveryService::new(db.clone());
        let session = discovery
            .create_session(&project.id, &demand.id, &policy.reference())
            .unwrap();
        complete_discovery(&discovery, &session.id);
        let plan = DeliveryPlanRepository::new(db.clone())
            .find_for_session(&session.id)
            .unwrap()
            .unwrap();
        let contract_id = plan.contract_ids[0].clone();
        ContractService::new(db.clone())
            .confirm(&contract_id)
            .unwrap();
        let task_id = LoopContractRepository::new(db.clone())
            .find(&contract_id)
            .unwrap()
            .unwrap()
            .task_id;
        Self {
            _temp: temp,
            database_path,
            db,
            task_id,
        }
    }

    fn connection(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(&self.database_path).unwrap()
    }

    fn add_project_task(&self, name: &str) -> TaskId {
        let root = self._temp.path().join(format!("{name}-project"));
        std::fs::create_dir(&root).unwrap();
        std::fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        let policy = bundled_policy().unwrap();
        let project = ProjectRepository::new(self.db.clone())
            .create(name, &root)
            .unwrap();
        PolicyAcknowledgementRepository::new(self.db.clone())
            .acknowledge(&project.id, &policy.reference())
            .unwrap();
        acknowledge_presentation(&self.db, &project.id);
        let demand = DemandRepository::new(self.db.clone())
            .create(&project.id, "Demand", "Build a bounded task loop")
            .unwrap();
        let discovery = DiscoveryService::new(self.db.clone());
        let session = discovery
            .create_session(&project.id, &demand.id, &policy.reference())
            .unwrap();
        complete_discovery(&discovery, &session.id);
        let plan = DeliveryPlanRepository::new(self.db.clone())
            .find_for_session(&session.id)
            .unwrap()
            .unwrap();
        let contract_id = plan.contract_ids[0].clone();
        ContractService::new(self.db.clone())
            .confirm(&contract_id)
            .unwrap();
        LoopContractRepository::new(self.db.clone())
            .find(&contract_id)
            .unwrap()
            .unwrap()
            .task_id
    }
}

fn acknowledge_presentation(db: &Database, project_id: &workbench_api::domain::ids::ProjectId) {
    let presentation = bundled_presentation("system.demand-discovery", "1.0.0", "zh-CN")
        .unwrap()
        .unwrap();
    SystemPolicyPresentationRepository::new(db.clone())
        .upsert(&presentation)
        .unwrap();
    PolicyPresentationAcknowledgementRepository::new(db.clone())
        .acknowledge(project_id, &presentation.reference)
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
