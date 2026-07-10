use std::path::Path;
use workbench_api::ai_dev_fs::layout::AiDevLayout;
use workbench_api::ai_dev_fs::templates::source_of_truth_templates;

#[test]
fn source_of_truth_paths_use_canonical_file_names() {
    let layout = AiDevLayout::new(Path::new("/workspace/sample-project"));

    let paths = layout.source_of_truth_files();

    let file_names: Vec<_> = paths
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().to_string())
        .collect();

    assert_eq!(
        file_names,
        vec![
            "PROJECT_SOURCE_OF_TRUTH.md",
            "PRD.md",
            "ARCHITECTURE.md",
            "UI_SPEC.md",
            "TEST_PLAN.md",
            "ACCEPTANCE.md",
            "DECISION_BOUNDARY.md"
        ]
    );
}

#[test]
fn source_of_truth_templates_include_execution_gate() {
    let templates = source_of_truth_templates();

    assert_eq!(templates.len(), 7);
    assert!(templates
        .iter()
        .all(|template| template.contents.contains("No confirmed Loop Contract")));
}
