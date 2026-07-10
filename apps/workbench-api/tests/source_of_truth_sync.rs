use tempfile::tempdir;
use workbench_api::db::repositories::ProjectRepository;
use workbench_api::db::Database;
use workbench_api::services::project_service::ProjectService;

#[test]
fn registering_project_initializes_source_of_truth_files() {
    let temp_dir = tempdir().unwrap();
    let db = Database::open_in_memory().unwrap();
    let service = ProjectService::new(ProjectRepository::new(db));

    let project = service
        .register_project("Demo", temp_dir.path())
        .expect("project should register");

    let source_dir = temp_dir.path().join(".ai-dev/source-of-truth");
    let expected_files = [
        "PROJECT_SOURCE_OF_TRUTH.md",
        "PRD.md",
        "ARCHITECTURE.md",
        "UI_SPEC.md",
        "TEST_PLAN.md",
        "ACCEPTANCE.md",
        "DECISION_BOUNDARY.md",
    ];

    for file_name in expected_files {
        let path = source_dir.join(file_name);
        assert!(path.exists(), "{} should exist", path.display());
        let contents = std::fs::read_to_string(path).unwrap();
        assert!(contents.contains("No confirmed Loop Contract"));
    }

    assert_eq!(
        project.ai_dev_path,
        temp_dir.path().canonicalize().unwrap().join(".ai-dev")
    );
}
