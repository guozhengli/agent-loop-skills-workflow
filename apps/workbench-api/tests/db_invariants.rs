use std::path::Path;

use workbench_api::db::repositories::{
    DemandRepository, InternalTaskRepository, LoopContractRepository, ProjectRepository,
    RunRepository, SourceOfTruthRepository, UserStoryRepository,
};
use workbench_api::db::Database;
use workbench_api::domain::ids::{LoopContractId, TaskId};
use workbench_api::domain::task::{NewInternalTask, TaskStatus};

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
fn task_repository_round_trips_verification_review_statuses() {
    let db = Database::open_in_memory().unwrap();
    let project = ProjectRepository::new(db.clone())
        .create("Demo", Path::new("/workspace/demo"))
        .unwrap();
    let demand = DemandRepository::new(db.clone())
        .create(&project.id, "Demand", "Build the workbench")
        .unwrap();
    let snapshot = SourceOfTruthRepository::new(db.clone())
        .create_current(&demand.id, "snapshot_hash")
        .unwrap();
    let story = UserStoryRepository::new(db.clone())
        .create(&demand.id, &snapshot.id, "Story", "Body")
        .unwrap();
    let tasks = InternalTaskRepository::new(db);
    let task = tasks
        .create(NewInternalTask::new(
            &project.id,
            &demand.id,
            &story.id,
            &snapshot.id,
            "task_context_hash",
            "Task",
            "Body",
        ))
        .unwrap();

    for status in [TaskStatus::Verifying, TaskStatus::ChangeRequested] {
        tasks.set_status(&task.id, status.clone()).unwrap();

        assert_eq!(tasks.find(&task.id).unwrap().unwrap().status, status);
    }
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
    drop(projects);
    let reopened_again = Database::open(&database_path).unwrap();
    drop(reopened_again);
    let connection = rusqlite::Connection::open(&database_path).unwrap();
    let verification_registry_columns: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info('loop_contracts')
             WHERE name = 'verification_commands_json'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(verification_registry_columns, 1);
}

#[test]
fn legacy_database_is_upgraded_with_agentic_loop_tables() {
    let root = tempfile::tempdir().unwrap();
    let database_path = root.path().join("state/workbench.db");
    std::fs::create_dir_all(database_path.parent().unwrap()).unwrap();
    let connection = rusqlite::Connection::open(&database_path).unwrap();
    connection
        .execute_batch(include_str!("../migrations/0001_initial.sql"))
        .unwrap();
    connection
        .execute(
            "INSERT INTO projects (id, name, root_path, ai_dev_path, status)
             VALUES ('project_legacy', 'Legacy', '/tmp/legacy', '/tmp/legacy/.ai-dev', 'active')",
            [],
        )
        .unwrap();
    drop(connection);

    let database = Database::open(&database_path).unwrap();
    drop(database);
    let connection = rusqlite::Connection::open(&database_path).unwrap();
    let project_count: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM projects WHERE id = 'project_legacy'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let new_table_count: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type = 'table' AND name IN (
               'run_iterations', 'agent_proposals', 'guard_decisions',
               'material_agent_decisions', 'iteration_results',
               'verification_results', 'reviewer_results',
               'progress_evaluations', 'coordinator_dispositions'
             )",
            [],
            |row| row.get(0),
        )
        .unwrap();

    assert_eq!(project_count, 1);
    assert_eq!(new_table_count, 9);
    let verification_registry_columns: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info('loop_contracts')
             WHERE name = 'verification_commands_json'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(verification_registry_columns, 1);
}

#[test]
fn legacy_duplicate_active_runs_are_preserved_but_only_the_latest_remains_active() {
    let root = tempfile::tempdir().unwrap();
    let database_path = root.path().join("state/workbench.db");
    std::fs::create_dir_all(database_path.parent().unwrap()).unwrap();
    let connection = rusqlite::Connection::open(&database_path).unwrap();
    connection
        .execute_batch(include_str!("../migrations/0001_initial.sql"))
        .unwrap();
    seed_legacy_task_with_two_queued_runs(&connection);
    drop(connection);

    let database = Database::open(&database_path).unwrap();
    drop(database);
    let connection = rusqlite::Connection::open(&database_path).unwrap();
    let total: i64 = connection
        .query_row("SELECT COUNT(*) FROM runs", [], |row| row.get(0))
        .unwrap();
    let active: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM runs WHERE status IN ('queued', 'preparing', 'running', 'verifying', 'reviewing')",
            [],
            |row| row.get(0),
        )
        .unwrap();

    assert_eq!(total, 2);
    assert_eq!(active, 1);
    let verification_commands: String = connection
        .query_row(
            "SELECT verification_commands_json FROM loop_contracts
             WHERE id = 'contract_legacy_runs'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(verification_commands, "[]");
}

#[test]
fn legacy_confirmed_contract_without_verification_registry_cannot_start_a_new_run() {
    let root = tempfile::tempdir().unwrap();
    let database_path = root.path().join("state/workbench.db");
    std::fs::create_dir_all(database_path.parent().unwrap()).unwrap();
    let connection = rusqlite::Connection::open(&database_path).unwrap();
    connection
        .execute_batch(include_str!("../migrations/0001_initial.sql"))
        .unwrap();
    seed_legacy_task_with_two_queued_runs(&connection);
    connection.execute("DELETE FROM runs", []).unwrap();
    drop(connection);

    let database = Database::open(&database_path).unwrap();
    let review = LoopContractRepository::new(database.clone())
        .review(&LoopContractId::new("contract_legacy_runs"))
        .unwrap()
        .unwrap();
    assert!(!review.execution_authorized);
    let error = RunRepository::new(database)
        .create(&TaskId::new("task_legacy_runs"), "fake")
        .unwrap_err();

    assert!(error.is_contract_not_ready());
}

fn seed_legacy_task_with_two_queued_runs(connection: &rusqlite::Connection) {
    connection
        .execute_batch(
            r#"INSERT INTO projects (id, name, root_path, ai_dev_path, status)
             VALUES ('project_legacy_runs', 'Legacy Runs', '/tmp/legacy-runs', '/tmp/legacy-runs/.ai-dev', 'active');
             INSERT INTO demands (id, project_id, title, raw_text, status)
             VALUES ('demand_legacy_runs', 'project_legacy_runs', 'Demand', 'Description', 'planned');
             INSERT INTO source_of_truth_snapshots
               (id, demand_id, version, status, content_hash, manifest_path,
                project_sot_path, prd_path, architecture_path, ui_spec_path,
                test_plan_path, acceptance_path)
             VALUES ('snapshot_legacy_runs', 'demand_legacy_runs', 1, 'current', 'hash',
                     '/tmp/manifest.json', '/tmp/project.md', '/tmp/prd.md',
                     '/tmp/architecture.md', '/tmp/ui.md', '/tmp/test.md', '/tmp/acceptance.md');
             INSERT INTO user_stories
               (id, demand_id, source_snapshot_id, title, body, status)
             VALUES ('story_legacy_runs', 'demand_legacy_runs', 'snapshot_legacy_runs', 'Story', 'Body', 'ready');
             INSERT INTO internal_tasks
               (id, story_id, project_id, demand_id, source_snapshot_id, title, body, status, task_context_hash)
             VALUES ('task_legacy_runs', 'story_legacy_runs', 'project_legacy_runs', 'demand_legacy_runs', 'snapshot_legacy_runs', 'Task', 'Body', 'ready', 'context-hash');
             INSERT INTO loop_contracts
               (id, project_id, demand_id, task_id, source_snapshot_id, source_snapshot_hash,
                task_context_hash, version, status, loop_type, goal, inputs_json,
                allowed_actions_json, forbidden_actions_json, success_criteria_json,
                stop_conditions_json, violation_conditions_json, retry_policy_json,
                human_decision_points_json, evidence_required_json, downstream_effects_json,
                decision_boundary_json)
             VALUES ('contract_legacy_runs', 'project_legacy_runs', 'demand_legacy_runs', 'task_legacy_runs',
                     'snapshot_legacy_runs', 'hash', 'context-hash', 1, 'confirmed', 'task_development', 'Goal',
                     '["input"]', '["Run contract-defined verification commands"]', '["forbidden"]',
                     '["success"]', '["stop"]', '["violation"]', '{"mode":"bounded"}',
                     '["human"]', '["evidence"]', '["downstream"]',
                     '{"allows_execution":true,"autonomous_decisions":["routine"],"requires_human":["scope"],"forbidden_actions":["bypass"]}');
             UPDATE internal_tasks SET loop_contract_id = 'contract_legacy_runs' WHERE id = 'task_legacy_runs';
             INSERT INTO runs
               (id, task_id, loop_contract_id, source_snapshot_id, source_snapshot_hash,
                task_context_hash, adapter_kind, status, attempt)
             VALUES
               ('run_legacy_1', 'task_legacy_runs', 'contract_legacy_runs', 'snapshot_legacy_runs', 'hash', 'context-hash', 'fake', 'queued', 1),
               ('run_legacy_2', 'task_legacy_runs', 'contract_legacy_runs', 'snapshot_legacy_runs', 'hash', 'context-hash', 'fake', 'queued', 2);"#,
        )
        .unwrap();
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
