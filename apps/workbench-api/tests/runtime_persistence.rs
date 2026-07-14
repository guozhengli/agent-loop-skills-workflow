use std::sync::{Arc, Barrier};

use serde_json::json;
use tempfile::TempDir;

use workbench_api::agent::adapter::{ActionClass, ActionRequest, AgentProposal, IterationResult};
use workbench_api::agent::events::AgentEvent;
use workbench_api::agent::fake::{
    FakeIteration, ScriptedFakeAdapter, ScriptedReviewer, ScriptedVerificationRunner,
};
use workbench_api::db::repositories::{
    DeliveryPlanRepository, DemandRepository, InternalTaskRepository, LoopContractRepository,
    PolicyAcknowledgementRepository, PolicyPresentationAcknowledgementRepository,
    ProjectRepository, RunEventRepository, RunRepository, SystemLoopPolicyRepository,
    SystemPolicyPresentationRepository,
};
use workbench_api::db::{Database, DbError};
use workbench_api::domain::demand::DemandStatus;
use workbench_api::domain::discovery::{
    DiscoveryCheckpoint, DiscoveryDomainResolution, DiscoverySessionStatus, NewDeliveryPlan,
    NewDiscoveryStory, NewDiscoveryTask, REQUIRED_DISCOVERY_DOMAINS, REQUIRED_READINESS_GATES,
};
use workbench_api::domain::ids::{DemandId, DiscoverySessionId, RunId};
use workbench_api::domain::run::RunStatus;
use workbench_api::domain::task::TaskStatus;
use workbench_api::orchestration::coordinator::LoopCoordinator;
use workbench_api::orchestration::reviewer::{ReviewerResult, VerificationResult};
use workbench_api::policies::demand_discovery::bundled_policy;
use workbench_api::policies::presentation::bundled_presentation;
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

#[test]
fn conditional_transitions_reject_stale_expected_status_and_illegal_edges() {
    let fixture = CoordinatorFixture::new();
    let run = fixture
        .runs
        .prepare_execution(&fixture.task_id, "fake")
        .unwrap();

    let stale = fixture
        .runs
        .transition(&run.id, RunStatus::Queued, RunStatus::Preparing)
        .unwrap_err();
    let illegal = fixture
        .runs
        .transition(&run.id, RunStatus::Preparing, RunStatus::Reviewing)
        .unwrap_err();

    assert!(matches!(stale, DbError::InvalidStateTransition));
    assert!(matches!(illegal, DbError::InvalidStateTransition));
    assert_eq!(
        fixture.runs.find(&run.id).unwrap().unwrap().status,
        RunStatus::Preparing
    );
}

#[test]
fn public_run_and_task_transitions_reject_iteration_back_edges() {
    let fixture = CoordinatorFixture::new();
    let run = fixture
        .runs
        .prepare_execution(&fixture.task_id, "fake")
        .unwrap();
    fixture
        .runs
        .transition(&run.id, RunStatus::Preparing, RunStatus::Running)
        .unwrap();
    fixture
        .runs
        .transition(&run.id, RunStatus::Running, RunStatus::Verifying)
        .unwrap();
    fixture
        .tasks
        .transition(&fixture.task_id, TaskStatus::Running, TaskStatus::Verifying)
        .unwrap();
    fixture
        .runs
        .transition(&run.id, RunStatus::Verifying, RunStatus::Reviewing)
        .unwrap();

    let run_error = fixture
        .runs
        .transition(&run.id, RunStatus::Reviewing, RunStatus::Running)
        .unwrap_err();
    let task_error = fixture
        .tasks
        .transition(&fixture.task_id, TaskStatus::Verifying, TaskStatus::Running)
        .unwrap_err();

    assert!(matches!(run_error, DbError::InvalidStateTransition));
    assert!(matches!(task_error, DbError::InvalidStateTransition));
    assert_eq!(
        fixture.runs.find(&run.id).unwrap().unwrap().status,
        RunStatus::Reviewing
    );
    assert_eq!(
        fixture
            .tasks
            .find(&fixture.task_id)
            .unwrap()
            .unwrap()
            .status,
        TaskStatus::Verifying
    );
}

#[test]
fn typed_task_and_demand_transitions_use_expected_status() {
    let fixture = CoordinatorFixture::new();

    fixture
        .tasks
        .transition(&fixture.task_id, TaskStatus::Ready, TaskStatus::Running)
        .unwrap();
    fixture
        .demands
        .transition(
            &fixture.demand_id,
            DemandStatus::Planned,
            DemandStatus::Executing,
        )
        .unwrap();

    assert!(matches!(
        fixture
            .tasks
            .transition(&fixture.task_id, TaskStatus::Ready, TaskStatus::Running)
            .unwrap_err(),
        DbError::InvalidStateTransition
    ));
    assert!(matches!(
        fixture
            .demands
            .transition(
                &fixture.demand_id,
                DemandStatus::Planned,
                DemandStatus::Executing,
            )
            .unwrap_err(),
        DbError::InvalidStateTransition
    ));
}

#[test]
fn prepare_execution_atomically_claims_run_task_and_demand() {
    let fixture = CoordinatorFixture::new();

    let run = fixture
        .runs
        .prepare_execution(&fixture.task_id, "fake")
        .unwrap();

    assert_eq!(run.status, RunStatus::Preparing);
    assert_eq!(
        fixture
            .tasks
            .find(&fixture.task_id)
            .unwrap()
            .unwrap()
            .status,
        TaskStatus::Running
    );
    assert_eq!(
        fixture
            .demands
            .find(&fixture.demand_id)
            .unwrap()
            .unwrap()
            .status,
        DemandStatus::Executing
    );
    let events = fixture.events.list_after(&run.id, 0, usize::MAX).unwrap();
    assert_eq!(
        events
            .iter()
            .map(|event| event.event_type.as_str())
            .collect::<Vec<_>>(),
        vec!["run_prepared"]
    );
}

#[test]
fn create_delegates_to_atomic_execution_preparation() {
    let fixture = CoordinatorFixture::new();

    let run = fixture.runs.create(&fixture.task_id, "fake").unwrap();

    assert_eq!(run.status, RunStatus::Preparing);
    assert_eq!(
        fixture
            .tasks
            .find(&fixture.task_id)
            .unwrap()
            .unwrap()
            .status,
        TaskStatus::Running
    );
    assert_eq!(
        fixture
            .demands
            .find(&fixture.demand_id)
            .unwrap()
            .unwrap()
            .status,
        DemandStatus::Executing
    );
}

#[test]
fn prepare_execution_rejects_an_active_change_intake_in_the_same_transaction() {
    let fixture = CoordinatorFixture::new();
    seed_active_change_intake(&fixture.database_path, fixture.task_id.as_str());

    let error = fixture
        .runs
        .prepare_execution(&fixture.task_id, "fake")
        .unwrap_err();

    assert!(
        error.to_string().contains("active Change Intake"),
        "{error}"
    );
    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    let run_count: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM runs
             WHERE status IN ('queued', 'preparing', 'running', 'verifying', 'reviewing')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(run_count, 0);
    assert_eq!(
        fixture
            .tasks
            .find(&fixture.task_id)
            .unwrap()
            .unwrap()
            .status,
        TaskStatus::Ready
    );
    assert_eq!(
        fixture
            .demands
            .find(&fixture.demand_id)
            .unwrap()
            .unwrap()
            .status,
        DemandStatus::Planned
    );
}

#[test]
fn concurrent_prepare_execution_returns_a_domain_conflict_instead_of_database_busy() {
    let fixture = CoordinatorFixture::new();
    let first = RunRepository::new(Database::open(&fixture.database_path).unwrap());
    let second = RunRepository::new(Database::open(&fixture.database_path).unwrap());
    let barrier = Arc::new(Barrier::new(2));

    let first_task_id = fixture.task_id.clone();
    let first_barrier = barrier.clone();
    let first_handle = std::thread::spawn(move || {
        first_barrier.wait();
        first.prepare_execution(&first_task_id, "fake")
    });
    let second_task_id = fixture.second_task_id.clone();
    let second_barrier = barrier.clone();
    let second_handle = std::thread::spawn(move || {
        second_barrier.wait();
        second.prepare_execution(&second_task_id, "fake")
    });

    let outcomes = [first_handle.join().unwrap(), second_handle.join().unwrap()];
    assert_eq!(outcomes.iter().filter(|outcome| outcome.is_ok()).count(), 1);
    let error = outcomes
        .iter()
        .find_map(|outcome| outcome.as_ref().err())
        .unwrap();
    assert!(matches!(
        error,
        DbError::ActiveRunExists | DbError::ExecutingDemandExists
    ));

    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    let active_runs: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM runs
             WHERE status IN ('queued', 'preparing', 'running', 'verifying', 'reviewing')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let executing_demands: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM demands WHERE status = 'executing'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(active_runs, 1);
    assert_eq!(executing_demands, 1);
}

#[test]
fn prepare_execution_reports_a_busy_execution_slot_after_the_local_wait_window() {
    let fixture = CoordinatorFixture::new();
    let runs = RunRepository::new(
        Database::open_with_busy_timeout(
            &fixture.database_path,
            std::time::Duration::from_millis(50),
        )
        .unwrap(),
    );
    let mut lock_holder = rusqlite::Connection::open(&fixture.database_path).unwrap();
    let transaction = lock_holder
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .unwrap();

    let started_at = std::time::Instant::now();
    let error = runs
        .prepare_execution(&fixture.task_id, "fake")
        .unwrap_err();

    assert!(error.is_execution_slot_busy(), "{error}");
    assert!(started_at.elapsed() < std::time::Duration::from_secs(1));
    drop(transaction);
}

#[test]
fn repositories_reject_unknown_persisted_run_task_and_demand_statuses() {
    let fixture = CoordinatorFixture::new();
    let run = fixture
        .runs
        .prepare_execution(&fixture.task_id, "fake")
        .unwrap();
    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();

    connection
        .execute(
            "UPDATE runs SET status = 'bogus_run' WHERE id = ?1",
            [run.id.as_str()],
        )
        .unwrap();
    let run_error = fixture.runs.find(&run.id).unwrap_err();
    assert!(run_error.to_string().contains("invalid persisted state"));
    assert!(run_error.to_string().contains("run"));
    assert!(run_error.to_string().contains("bogus_run"));

    connection
        .execute(
            "UPDATE internal_tasks SET status = 'bogus_task' WHERE id = ?1",
            [fixture.task_id.as_str()],
        )
        .unwrap();
    let task_error = fixture.tasks.find(&fixture.task_id).unwrap_err();
    assert!(task_error.to_string().contains("invalid persisted state"));
    assert!(task_error.to_string().contains("task"));
    assert!(task_error.to_string().contains("bogus_task"));

    connection
        .execute(
            "UPDATE demands SET status = 'bogus_demand' WHERE id = ?1",
            [fixture.demand_id.as_str()],
        )
        .unwrap();
    let demand_error = fixture.demands.find(&fixture.demand_id).unwrap_err();
    assert!(demand_error.to_string().contains("invalid persisted state"));
    assert!(demand_error.to_string().contains("demand"));
    assert!(demand_error.to_string().contains("bogus_demand"));
}

#[test]
fn prepare_execution_rolls_back_all_state_when_event_persistence_fails() {
    let fixture = CoordinatorFixture::new();
    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER fail_run_prepared
             BEFORE INSERT ON run_events
             WHEN NEW.event_type = 'run_prepared'
             BEGIN
               SELECT RAISE(FAIL, 'injected run_prepared failure');
             END;",
        )
        .unwrap();

    let error = fixture
        .runs
        .prepare_execution(&fixture.task_id, "fake")
        .unwrap_err();

    assert!(matches!(error, DbError::Sqlite(_)));
    assert_eq!(
        fixture
            .tasks
            .find(&fixture.task_id)
            .unwrap()
            .unwrap()
            .status,
        TaskStatus::Ready
    );
    assert_eq!(
        fixture
            .demands
            .find(&fixture.demand_id)
            .unwrap()
            .unwrap()
            .status,
        DemandStatus::Planned
    );
    let run_count: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM runs WHERE task_id = ?1",
            [&fixture.task_id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(run_count, 0);
}

#[test]
fn cancellation_request_preserves_first_timestamp_and_emits_one_event() {
    let fixture = CoordinatorFixture::new();
    let run = fixture
        .runs
        .prepare_execution(&fixture.task_id, "fake")
        .unwrap();

    fixture.runs.request_cancellation(&run.id).unwrap();
    let first_timestamp = cancellation_requested_at(&fixture.database_path, &run.id);
    fixture.runs.request_cancellation(&run.id).unwrap();
    let second_timestamp = cancellation_requested_at(&fixture.database_path, &run.id);

    assert!(first_timestamp.is_some());
    assert_eq!(second_timestamp, first_timestamp);
    let events = fixture.events.list_after(&run.id, 0, usize::MAX).unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|event| event.event_type == "run_cancellation_requested")
            .count(),
        1
    );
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
            .execute_batch(&format!(
                "INSERT INTO projects (id, name, root_path, ai_dev_path, status)
                 VALUES ('project_fixture', 'Fixture', '/tmp/fixture', '/tmp/fixture/.ai-dev', 'active');
                 INSERT INTO demands (id, project_id, title, raw_text, status)
                 VALUES ('demand_fixture', 'project_fixture', 'Demand', 'Demand', 'planned');
                 INSERT INTO source_of_truth_snapshots
                   (id, demand_id, version, status, content_hash, project_sot_path, prd_path,
                    architecture_path, ui_spec_path, test_plan_path, acceptance_path)
                 VALUES ('snapshot_fixture', 'demand_fixture', 1, 'current', 'snapshot-hash',
                         'sot.md', 'prd.md', 'architecture.md', 'ui.md', 'test.md', 'acceptance.md');
                 INSERT INTO user_stories
                   (id, demand_id, source_snapshot_id, title, body, status)
                 VALUES ('story_fixture', 'demand_fixture', 'snapshot_fixture', 'Story', 'Story',
                         'planned');
                 INSERT INTO internal_tasks
                   (id, story_id, demand_id, project_id, source_snapshot_id, title, body, status,
                    task_context_hash)
                 VALUES ('task_fixture', 'story_fixture', 'demand_fixture', 'project_fixture',
                         'snapshot_fixture', 'Task', 'Task', 'running', 'task-hash');
                 INSERT INTO loop_contracts
                   (id, project_id, demand_id, task_id, source_snapshot_id, source_snapshot_hash,
                    task_context_hash, version, status, loop_type, goal)
                 VALUES ('contract_fixture', 'project_fixture', 'demand_fixture', 'task_fixture',
                         'snapshot_fixture', 'snapshot-hash', 'task-hash', 1, 'confirmed', 'task',
                         'Goal');
                 UPDATE internal_tasks SET loop_contract_id = 'contract_fixture'
                 WHERE id = 'task_fixture';
                 INSERT INTO runs
                   (id, task_id, loop_contract_id, source_snapshot_id, source_snapshot_hash,
                    task_context_hash, adapter_kind, status, attempt)
                 VALUES ('{}', 'task_fixture', 'contract_fixture', 'snapshot_fixture',
                         'snapshot-hash', 'task-hash', 'fake', 'running', 1);",
                run_id.as_str()
            ))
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
    database_path: std::path::PathBuf,
    task_id: workbench_api::domain::ids::TaskId,
    second_task_id: workbench_api::domain::ids::TaskId,
    demand_id: DemandId,
    runs: RunRepository,
    tasks: InternalTaskRepository,
    demands: DemandRepository,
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
        let database_path = temp.path().join("workbench.db");
        let db = Database::open(&database_path).unwrap();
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
        let discovery = DiscoveryService::new(db.clone());
        let session = discovery
            .create_session(&project.id, &demand.id, &policy.reference())
            .unwrap();
        complete_discovery(&discovery, &session.id);
        let plans = DeliveryPlanRepository::new(db.clone());
        let contracts = ContractService::new(db.clone());
        let plan = plans.find_for_session(&session.id).unwrap().unwrap();
        for contract_id in &plan.contract_ids {
            contracts.confirm(contract_id).unwrap();
        }
        let contract_repository = LoopContractRepository::new(db.clone());
        let task_id = contract_repository
            .find(&plan.contract_ids[0])
            .unwrap()
            .unwrap()
            .task_id;
        let second_task_id = contract_repository
            .find(&plan.contract_ids[1])
            .unwrap()
            .unwrap()
            .task_id;

        Self {
            _temp: temp,
            database_path,
            task_id,
            second_task_id,
            demand_id: demand.id,
            runs: RunRepository::new(db.clone()),
            tasks: InternalTaskRepository::new(db.clone()),
            demands: DemandRepository::new(db.clone()),
            events: RunEventRepository::new(db.clone()),
            coordinator: LoopCoordinator::new(db),
        }
    }
}

fn cancellation_requested_at(path: &std::path::Path, run_id: &RunId) -> Option<String> {
    rusqlite::Connection::open(path)
        .unwrap()
        .query_row(
            "SELECT cancellation_requested_at FROM runs WHERE id = ?1",
            [run_id.as_str()],
            |row| row.get(0),
        )
        .unwrap()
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
                        "Implement second vertical slice",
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
