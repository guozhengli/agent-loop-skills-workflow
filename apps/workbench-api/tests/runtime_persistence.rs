use std::sync::{Arc, Barrier};

use serde_json::json;
use tempfile::TempDir;

use workbench_api::agent::adapter::{ActionClass, ActionRequest, AgentProposal, IterationResult};
use workbench_api::agent::events::AgentEvent;
use workbench_api::agent::fake::{
    FakeIteration, ScriptedFakeAdapter, ScriptedReviewer, ScriptedVerificationRunner,
};
use workbench_api::db::repositories::{
    DeliveryPlanRepository, DemandRepository, LoopContractRepository,
    PolicyAcknowledgementRepository, ProjectRepository, RunEventRepository,
    SystemLoopPolicyRepository,
};
use workbench_api::db::Database;
use workbench_api::domain::discovery::{
    DiscoveryCheckpoint, DiscoveryDomainResolution, DiscoverySessionStatus, NewDeliveryPlan,
    NewDiscoveryStory, NewDiscoveryTask, REQUIRED_DISCOVERY_DOMAINS, REQUIRED_READINESS_GATES,
};
use workbench_api::domain::ids::{DiscoverySessionId, RunId};
use workbench_api::orchestration::coordinator::LoopCoordinator;
use workbench_api::orchestration::reviewer::{ReviewerResult, VerificationResult};
use workbench_api::policies::demand_discovery::bundled_policy;
use workbench_api::services::contract_service::ContractService;
use workbench_api::services::discovery_service::DiscoveryService;

#[test]
fn append_assigns_consecutive_sequence_numbers() {
    let fixture = RunEventFixture::new();

    let first = fixture
        .events
        .append(&fixture.run_id, "first", json!({ "value": 1 }))
        .unwrap();
    let second = fixture
        .events
        .append(&fixture.run_id, "second", json!({ "value": 2 }))
        .unwrap();

    assert_eq!(first.seq, 1);
    assert_eq!(second.seq, 2);
    assert_eq!(first.run_id, fixture.run_id);
    assert_eq!(first.event_type, "first");
    assert_eq!(first.payload, json!({ "value": 1 }));
    assert!(!first.created_at.is_empty());
}

#[test]
fn concurrent_append_assigns_unique_consecutive_sequence_numbers() {
    const APPEND_COUNT: usize = 16;

    let fixture = RunEventFixture::new();
    let barrier = Arc::new(Barrier::new(APPEND_COUNT));
    let handles = (0..APPEND_COUNT)
        .map(|index| {
            let database_path = fixture.database_path.clone();
            let run_id = fixture.run_id.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                let events = RunEventRepository::new(Database::open(&database_path).unwrap());
                barrier.wait();
                events
                    .append(&run_id, "concurrent", json!({ "index": index }))
                    .unwrap()
                    .seq
            })
        })
        .collect::<Vec<_>>();

    let mut sequences = handles
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .collect::<Vec<_>>();
    sequences.sort_unstable();

    assert_eq!(sequences, (1..=APPEND_COUNT as i64).collect::<Vec<_>>());

    let events = RunEventRepository::new(Database::open(&fixture.database_path).unwrap());
    let persisted = events
        .list_after(&fixture.run_id, 0, APPEND_COUNT + 1)
        .unwrap();
    assert_eq!(persisted.len(), APPEND_COUNT);
    assert_eq!(
        persisted.iter().map(|event| event.seq).collect::<Vec<_>>(),
        (1..=APPEND_COUNT as i64).collect::<Vec<_>>()
    );
}

#[test]
fn concurrent_append_in_deferred_transactions_assigns_consecutive_sequences() {
    const APPEND_COUNT: usize = 8;

    let fixture = RunEventFixture::new();
    let barrier = Arc::new(Barrier::new(APPEND_COUNT));
    let handles = (0..APPEND_COUNT)
        .map(|index| {
            let database_path = fixture.database_path.clone();
            let run_id = fixture.run_id.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                let events = RunEventRepository::new(Database::open(&database_path)?);
                let mut connection = rusqlite::Connection::open(&database_path)?;
                connection.busy_timeout(std::time::Duration::from_secs(5))?;
                let transaction = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Deferred)?;
                barrier.wait();
                let event = events.append_in_transaction(
                    &transaction,
                    &run_id,
                    "concurrent_deferred",
                    &json!({ "index": index }),
                )?;
                transaction.commit()?;
                Ok::<_, workbench_api::db::DbError>(event.seq)
            })
        })
        .collect::<Vec<_>>();

    let mut sequences = handles
        .into_iter()
        .map(|handle| handle.join().unwrap().unwrap())
        .collect::<Vec<_>>();
    sequences.sort_unstable();

    assert_eq!(sequences, (1..=APPEND_COUNT as i64).collect::<Vec<_>>());

    let events = RunEventRepository::new(Database::open(&fixture.database_path).unwrap());
    let persisted = events
        .list_after(&fixture.run_id, 0, APPEND_COUNT + 1)
        .unwrap();
    assert_eq!(persisted.len(), APPEND_COUNT);
    assert_eq!(
        persisted.iter().map(|event| event.seq).collect::<Vec<_>>(),
        (1..=APPEND_COUNT as i64).collect::<Vec<_>>()
    );
}

#[test]
fn list_after_applies_exclusive_sequence_and_limit() {
    let fixture = RunEventFixture::new();
    for index in 1..=5 {
        fixture
            .events
            .append(&fixture.run_id, "event", json!({ "index": index }))
            .unwrap();
    }

    let limit: usize = 2;
    let events = fixture
        .events
        .list_after(&fixture.run_id, 2, limit)
        .unwrap();

    assert_eq!(
        events.iter().map(|event| event.seq).collect::<Vec<_>>(),
        vec![3, 4]
    );
    assert_eq!(events[0].payload, json!({ "index": 3 }));
}

#[test]
fn list_after_with_zero_limit_returns_no_events() {
    let fixture = RunEventFixture::new();
    fixture
        .events
        .append(&fixture.run_id, "event", json!({ "index": 1 }))
        .unwrap();

    let limit: usize = 0;
    let events = fixture
        .events
        .list_after(&fixture.run_id, 0, limit)
        .unwrap();

    assert!(events.is_empty());
}

#[test]
fn coordinator_runtime_events_remain_redacted() {
    let fixture = CoordinatorFixture::new();
    let mut proposal = AgentProposal::new(
        "persist runtime events",
        vec![ActionRequest::new(
            ActionClass::ModifyProjectFiles,
            "src/feature.rs",
        )],
    );
    proposal.runtime_events.push(AgentEvent {
        event_type: "codex_jsonl".to_string(),
        payload: json!({
            "text": "OPENAI_API_KEY=sk-runtime-secret",
            "access_token": "runtime-token"
        }),
    });
    let mut adapter = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        proposal,
        IterationResult::changed("workspace-v1", vec!["src/feature.rs"]),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::failed(
        "test_failure",
        "one deterministic test failed",
    )]);
    let mut reviewer = ScriptedReviewer::new(vec![ReviewerResult::changes_requested(vec![
        "repair the failing check",
    ])]);

    let outcome = fixture
        .coordinator
        .run_next_iteration(&fixture.task_id, &mut adapter, &mut verifier, &mut reviewer)
        .unwrap();
    let persisted = serde_json::to_string(
        &fixture
            .events
            .list_after(&outcome.run.id, 0, usize::MAX)
            .unwrap(),
    )
    .unwrap();

    assert!(!persisted.contains("sk-runtime-secret"));
    assert!(!persisted.contains("runtime-token"));
    assert!(persisted.contains("[REDACTED]"));
}

struct RunEventFixture {
    _temp: TempDir,
    database_path: std::path::PathBuf,
    events: RunEventRepository,
    run_id: RunId,
}

impl RunEventFixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let database_path = temp.path().join("workbench.db");
        let db = Database::open(&database_path).unwrap();
        let run_id = RunId::generate();
        let connection = rusqlite::Connection::open(&database_path).unwrap();
        connection
            .execute_batch("PRAGMA foreign_keys = OFF;")
            .unwrap();
        connection
            .execute(
                "INSERT INTO runs
                 (id, task_id, loop_contract_id, source_snapshot_id,
                  source_snapshot_hash, task_context_hash, adapter_kind, status, attempt)
                 VALUES (?1, 'task_fixture', 'contract_fixture', 'snapshot_fixture',
                         'snapshot-hash', 'task-hash', 'fake', 'running', 1)",
                [run_id.as_str()],
            )
            .unwrap();

        Self {
            _temp: temp,
            database_path,
            events: RunEventRepository::new(db),
            run_id,
        }
    }
}

struct CoordinatorFixture {
    _temp: TempDir,
    task_id: workbench_api::domain::ids::TaskId,
    events: RunEventRepository,
    coordinator: LoopCoordinator,
}

impl CoordinatorFixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let project_root = temp.path().join("target-project");
        std::fs::create_dir(&project_root).unwrap();
        std::fs::write(
            project_root.join("Cargo.toml"),
            "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        let db = Database::open(&temp.path().join("workbench.db")).unwrap();
        let projects = ProjectRepository::new(db.clone());
        let demands = DemandRepository::new(db.clone());
        let acknowledgements = PolicyAcknowledgementRepository::new(db.clone());
        let policy = bundled_policy().unwrap();
        SystemLoopPolicyRepository::new(db.clone())
            .upsert(&policy)
            .unwrap();
        let project = projects.create("Demo", &project_root).unwrap();
        acknowledgements
            .acknowledge(&project.id, &policy.reference())
            .unwrap();
        let demand = demands
            .create(&project.id, "Demand", "Build a bounded task loop")
            .unwrap();
        let discovery = DiscoveryService::new(db.clone());
        let session = discovery
            .create_session(&project.id, &demand.id, &policy.reference())
            .unwrap();
        complete_discovery(&discovery, &session.id);
        let plans = DeliveryPlanRepository::new(db.clone());
        let contract_id = plans
            .find_for_session(&session.id)
            .unwrap()
            .unwrap()
            .contract_ids[0]
            .clone();
        let contracts = ContractService::new(db.clone());
        contracts.confirm(&contract_id).unwrap();
        let task_id = LoopContractRepository::new(db.clone())
            .find(&contract_id)
            .unwrap()
            .unwrap()
            .task_id;

        Self {
            _temp: temp,
            task_id,
            events: RunEventRepository::new(db.clone()),
            coordinator: LoopCoordinator::new(db),
        }
    }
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
