use std::path::Path;
use workbench_api::db::repositories::{
    DemandRepository, InternalTaskRepository, LoopContractRepository, ProjectRepository,
    RunRepository, UserStoryRepository,
};
use workbench_api::db::Database;
use workbench_api::domain::loop_contract::LoopContractStatus;

#[test]
fn creating_active_demand_deactivates_previous_project_demand() {
    let db = Database::open_in_memory().unwrap();
    let projects = ProjectRepository::new(db.clone());
    let demands = DemandRepository::new(db.clone());

    let project = projects
        .create("Demo", Path::new("/workspace/demo"))
        .unwrap();
    let first = demands
        .create_active(&project.id, "First demand", "Build the first thing")
        .unwrap();
    let second = demands
        .create_active(&project.id, "Second demand", "Build the second thing")
        .unwrap();

    let active = demands.active_for_project(&project.id).unwrap().unwrap();
    let first_after = demands.find(&first.id).unwrap().unwrap();

    assert_eq!(active.id, second.id);
    assert!(!first_after.active);
}

#[test]
fn run_creation_requires_a_confirmed_loop_contract() {
    let db = Database::open_in_memory().unwrap();
    let projects = ProjectRepository::new(db.clone());
    let demands = DemandRepository::new(db.clone());
    let stories = UserStoryRepository::new(db.clone());
    let tasks = InternalTaskRepository::new(db.clone());
    let contracts = LoopContractRepository::new(db.clone());
    let runs = RunRepository::new(db.clone());

    let project = projects
        .create("Demo", Path::new("/workspace/demo"))
        .unwrap();
    let demand = demands
        .create_active(&project.id, "Demand", "Build a local workbench")
        .unwrap();
    let story = stories
        .create(&demand.id, "Story", "User can run one bounded loop")
        .unwrap();
    let task = tasks
        .create(
            &project.id,
            &demand.id,
            &story.id,
            "Task",
            "Create the task shell",
        )
        .unwrap();

    let missing_contract_error = runs.create(&task.id, "codex_cli").unwrap_err();
    assert!(missing_contract_error.is_contract_not_confirmed());

    let draft_contract = contracts
        .create_draft(&project.id, &demand.id, &task.id, "Create task shell")
        .unwrap();
    tasks.assign_contract(&task.id, &draft_contract.id).unwrap();

    let draft_contract_error = runs.create(&task.id, "codex_cli").unwrap_err();
    assert!(draft_contract_error.is_contract_not_confirmed());

    contracts
        .set_status(&draft_contract.id, LoopContractStatus::Confirmed)
        .unwrap();

    let run = runs.create(&task.id, "codex_cli").unwrap();

    assert_eq!(run.task_id, task.id);
    assert_eq!(run.loop_contract_id, draft_contract.id);
}
