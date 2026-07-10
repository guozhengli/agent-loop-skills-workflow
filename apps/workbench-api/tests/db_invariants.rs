use std::path::Path;

use workbench_api::db::repositories::{DemandRepository, ProjectRepository};
use workbench_api::db::Database;

#[test]
fn multiple_draft_demands_can_coexist() {
    let db = Database::open_in_memory().unwrap();
    let projects = ProjectRepository::new(db.clone());
    let demands = DemandRepository::new(db);
    let project = projects
        .create("Demo", Path::new("/workspace/demo"))
        .unwrap();

    let first = demands
        .create(&project.id, "First demand", "Build the first thing")
        .unwrap();
    let second = demands
        .create(&project.id, "Second demand", "Build the second thing")
        .unwrap();

    let all = demands.list_for_project(&project.id).unwrap();

    assert_eq!(all.len(), 2);
    assert!(all.iter().any(|demand| demand.id == first.id));
    assert!(all.iter().any(|demand| demand.id == second.id));
}

#[test]
fn file_database_reopens_with_migrations_and_preserves_projects() {
    let root = tempfile::tempdir().unwrap();
    let database_path = root.path().join("state/workbench.db");
    let project_root = root.path().join("project");
    std::fs::create_dir(&project_root).unwrap();

    let database = Database::open(&database_path).unwrap();
    let project = ProjectRepository::new(database.clone())
        .create("Persistent", &project_root)
        .unwrap();
    drop(database);

    let reopened = Database::open(&database_path).unwrap();
    let projects = ProjectRepository::new(reopened).list().unwrap();

    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].id, project.id);
    assert_eq!(projects[0].root_path, project_root);
}

#[test]
fn only_one_demand_per_project_can_execute() {
    let db = Database::open_in_memory().unwrap();
    let projects = ProjectRepository::new(db.clone());
    let demands = DemandRepository::new(db);
    let project = projects
        .create("Demo", Path::new("/workspace/demo"))
        .unwrap();
    let first = demands
        .create(&project.id, "First demand", "Build the first thing")
        .unwrap();
    let second = demands
        .create(&project.id, "Second demand", "Build the second thing")
        .unwrap();

    demands.start_execution(&first.id).unwrap();
    let error = demands.start_execution(&second.id).unwrap_err();

    assert!(error.is_executing_demand_exists());
    assert_eq!(
        demands
            .executing_for_project(&project.id)
            .unwrap()
            .unwrap()
            .id,
        first.id
    );
}

#[test]
fn ui_selection_does_not_change_execution_ownership() {
    let db = Database::open_in_memory().unwrap();
    let projects = ProjectRepository::new(db.clone());
    let demands = DemandRepository::new(db);
    let project = projects
        .create("Demo", Path::new("/workspace/demo"))
        .unwrap();
    let executing = demands
        .create(&project.id, "Executing", "Build the active thing")
        .unwrap();
    let selected = demands
        .create(&project.id, "Selected", "Clarify a later thing")
        .unwrap();

    demands.start_execution(&executing.id).unwrap();
    demands.set_current(&project.id, &selected.id).unwrap();

    assert_eq!(
        demands
            .current_for_project(&project.id)
            .unwrap()
            .unwrap()
            .id,
        selected.id
    );
    assert_eq!(
        demands
            .executing_for_project(&project.id)
            .unwrap()
            .unwrap()
            .id,
        executing.id
    );
}
