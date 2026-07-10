use std::path::Path;

use workbench_api::db::repositories::{
    DemandRepository, InternalTaskRepository, LoopContractRepository, ProjectRepository,
    RunRepository, SourceOfTruthRepository, UserStoryRepository,
};
use workbench_api::db::Database;
use workbench_api::domain::loop_contract::{LoopContractStatus, NewLoopContract};
use workbench_api::domain::task::NewInternalTask;
use workbench_api::services::contract_service::ContractService;

#[test]
fn unconfirmed_contract_rejects_run_creation() {
    let fixture = Fixture::new();
    let snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &snapshot.id, "Story", "Body")
        .unwrap();
    let task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "task_context_hash_1",
            "Task",
            "Body",
        ))
        .unwrap();
    let contract = fixture
        .contracts
        .create_draft(NewLoopContract::for_task(
            &task,
            &snapshot,
            "Implement the task",
        ))
        .unwrap();
    fixture
        .tasks
        .assign_contract(&task.id, &contract.id)
        .unwrap();

    let error = fixture.runs.create(&task.id, "codex_cli").unwrap_err();

    assert!(error.is_contract_not_confirmed());
}

#[test]
fn incomplete_contract_cannot_be_confirmed() {
    let fixture = Fixture::new();
    let snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &snapshot.id, "Story", "Body")
        .unwrap();
    let task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "task_context_hash_1",
            "Task",
            "Body",
        ))
        .unwrap();
    let mut incomplete = NewLoopContract::for_task(&task, &snapshot, "Only a goal");
    incomplete.inputs.clear();
    let contract = fixture.contracts.create_draft(incomplete).unwrap();

    let error = fixture.contracts.confirm(&contract.id).unwrap_err();

    assert!(error.is_contract_not_ready());
}

#[test]
fn contract_without_verification_registry_cannot_be_confirmed() {
    let fixture = Fixture::new();
    let snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &snapshot.id, "Story", "Body")
        .unwrap();
    let task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "task_context_hash_1",
            "Task",
            "Body",
        ))
        .unwrap();
    let mut draft = NewLoopContract::for_task(&task, &snapshot, "Implement the task");
    draft.verification_commands.clear();
    let contract = fixture.contracts.create_draft(draft).unwrap();

    let error = fixture.contracts.confirm(&contract.id).unwrap_err();

    assert!(error.is_contract_not_ready());
}

#[test]
fn contract_with_unstructured_verification_command_cannot_be_confirmed() {
    let fixture = Fixture::new();
    let snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &snapshot.id, "Story", "Body")
        .unwrap();
    let task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "task_context_hash_1",
            "Task",
            "Body",
        ))
        .unwrap();
    let mut draft = NewLoopContract::for_task(&task, &snapshot, "Implement the task");
    draft.verification_commands = vec!["cargo test; rm -rf /".to_string()];
    let contract = fixture.contracts.create_draft(draft).unwrap();

    let error = fixture.contracts.confirm(&contract.id).unwrap_err();

    assert!(error.is_contract_not_ready());
}

#[test]
fn stale_snapshot_rejects_contract_confirmation() {
    let fixture = Fixture::new();
    let first_snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &first_snapshot.id, "Story", "Body")
        .unwrap();
    let task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &first_snapshot.id,
            "task_context_hash_1",
            "Task",
            "Body",
        ))
        .unwrap();
    let contract = fixture
        .contracts
        .create_draft(NewLoopContract::for_task(
            &task,
            &first_snapshot,
            "Implement the task",
        ))
        .unwrap();

    fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_2")
        .unwrap();

    let error = fixture.contracts.confirm(&contract.id).unwrap_err();
    assert!(error.is_stale_contract_binding());
}

#[test]
fn stale_task_context_rejects_run_creation() {
    let fixture = Fixture::new();
    let snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &snapshot.id, "Story", "Body")
        .unwrap();
    let task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "task_context_hash_1",
            "Task",
            "Body",
        ))
        .unwrap();
    let contract = fixture
        .contracts
        .create_draft(NewLoopContract::for_task(
            &task,
            &snapshot,
            "Implement the task",
        ))
        .unwrap();
    fixture.contracts.confirm(&contract.id).unwrap();
    fixture
        .tasks
        .assign_contract(&task.id, &contract.id)
        .unwrap();

    fixture
        .tasks
        .update_context_hash(&task.id, "task_context_hash_2")
        .unwrap();

    let error = fixture.runs.create(&task.id, "codex_cli").unwrap_err();
    assert!(error.is_stale_contract_binding());
}

#[test]
fn contract_cannot_authorize_a_different_task() {
    let fixture = Fixture::new();
    let snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &snapshot.id, "Story", "Body")
        .unwrap();
    let authorized_task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "shared_context_hash",
            "Authorized task",
            "Body",
        ))
        .unwrap();
    let other_task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "shared_context_hash",
            "Other task",
            "Body",
        ))
        .unwrap();
    let contract = fixture
        .contracts
        .create_draft(NewLoopContract::for_task(
            &authorized_task,
            &snapshot,
            "Implement only the authorized task",
        ))
        .unwrap();
    fixture.contracts.confirm(&contract.id).unwrap();
    fixture
        .tasks
        .assign_contract(&other_task.id, &contract.id)
        .unwrap();

    let error = fixture
        .runs
        .create(&other_task.id, "codex_cli")
        .unwrap_err();

    assert!(error.is_stale_contract_binding());
}

#[test]
fn current_confirmed_binding_allows_run_creation() {
    let fixture = Fixture::new();
    let snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &snapshot.id, "Story", "Body")
        .unwrap();
    let task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "task_context_hash_1",
            "Task",
            "Body",
        ))
        .unwrap();
    let contract = fixture
        .contracts
        .create_draft(NewLoopContract::for_task(
            &task,
            &snapshot,
            "Implement the task",
        ))
        .unwrap();
    fixture.contracts.confirm(&contract.id).unwrap();
    fixture
        .tasks
        .assign_contract(&task.id, &contract.id)
        .unwrap();

    let run = fixture.runs.create(&task.id, "codex_cli").unwrap();

    assert_eq!(run.source_snapshot_id, snapshot.id);
    assert_eq!(run.source_snapshot_hash, snapshot.content_hash);
    assert_eq!(run.task_context_hash, task.task_context_hash);
}

#[test]
fn verification_commands_are_immutable_after_contract_confirmation() {
    let fixture = Fixture::new();
    let snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &snapshot.id, "Story", "Body")
        .unwrap();
    let task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "task_context_hash_1",
            "Task",
            "Body",
        ))
        .unwrap();
    let contract = fixture
        .contracts
        .create_draft(NewLoopContract::for_task(
            &task,
            &snapshot,
            "Implement the task",
        ))
        .unwrap();
    fixture.contracts.confirm(&contract.id).unwrap();

    let error = fixture
        .contracts
        .set_verification_commands(&contract.id, &["make test".to_string()])
        .unwrap_err();

    assert!(error.is_contract_not_ready());
    let review = fixture.contracts.review(&contract.id).unwrap().unwrap();
    assert_eq!(review.task_id, task.id);
    assert_eq!(review.terms.verification_commands, vec!["cargo test"]);
    assert!(!review.execution_authorized);
}

#[test]
fn rejected_contract_cannot_be_reconfirmed() {
    let fixture = Fixture::new();
    let snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &snapshot.id, "Story", "Body")
        .unwrap();
    let task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "task_context_hash_1",
            "Task",
            "Body",
        ))
        .unwrap();
    let contract = fixture
        .contracts
        .create_draft(NewLoopContract::for_task(
            &task,
            &snapshot,
            "Implement task",
        ))
        .unwrap();
    fixture
        .contracts
        .set_status(&contract.id, LoopContractStatus::Rejected)
        .unwrap();

    let error = fixture.contracts.confirm(&contract.id).unwrap_err();

    assert!(error.is_contract_not_ready());
}

#[test]
fn public_contract_service_requires_completed_delivery_plan_provenance() {
    let fixture = Fixture::new();
    let snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &snapshot.id, "Story", "Body")
        .unwrap();
    let task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "task_context_hash_1",
            "Task",
            "Body",
        ))
        .unwrap();
    let contract = fixture
        .contracts
        .create_draft(NewLoopContract::for_task(
            &task,
            &snapshot,
            "Implement task",
        ))
        .unwrap();

    let error = fixture.contract_service.confirm(&contract.id).unwrap_err();

    assert!(error.is_discovery_gate_not_satisfied());
}

struct Fixture {
    project: workbench_api::domain::project::Project,
    demand: workbench_api::domain::demand::Demand,
    snapshots: SourceOfTruthRepository,
    stories: UserStoryRepository,
    tasks: InternalTaskRepository,
    contracts: LoopContractRepository,
    contract_service: ContractService,
    runs: RunRepository,
}

impl Fixture {
    fn new() -> Self {
        let db = Database::open_in_memory().unwrap();
        let projects = ProjectRepository::new(db.clone());
        let demands = DemandRepository::new(db.clone());
        let project = projects
            .create("Demo", Path::new("/workspace/demo"))
            .unwrap();
        let demand = demands
            .create(&project.id, "Demand", "Build the workbench")
            .unwrap();

        Self {
            project,
            demand,
            snapshots: SourceOfTruthRepository::new(db.clone()),
            stories: UserStoryRepository::new(db.clone()),
            tasks: InternalTaskRepository::new(db.clone()),
            contracts: LoopContractRepository::new(db.clone()),
            contract_service: ContractService::new(db.clone()),
            runs: RunRepository::new(db),
        }
    }
}
