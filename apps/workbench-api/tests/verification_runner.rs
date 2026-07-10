use workbench_api::verification::browser::{
    BrowserVerificationPlaceholder, BrowserVerificationStatus,
};
use workbench_api::verification::runner::{infer_verification_commands, VerificationCommand};

#[test]
fn verification_commands_are_parsed_without_a_shell() {
    let command = VerificationCommand::parse("cargo test").unwrap();

    assert_eq!(command.program(), "cargo");
    assert_eq!(command.args(), &["test"]);
    assert!(VerificationCommand::parse("cargo   test").is_err());
    assert!(VerificationCommand::parse("cargo test; rm -rf /").is_err());
    assert!(VerificationCommand::parse("sh -c 'cargo test'").is_err());
}

#[test]
fn browser_placeholder_blocks_ui_scope_without_claiming_success() {
    let result =
        BrowserVerificationPlaceholder.verify(&["apps/workbench-web/src/App.tsx".to_string()]);

    assert_eq!(result.status, BrowserVerificationStatus::Pending);
    assert!(result.required);
    assert!(result.summary.contains("not configured"));

    let typescript_result =
        BrowserVerificationPlaceholder.verify(&["apps/workbench-web/src/api.ts".to_string()]);
    assert_eq!(typescript_result.status, BrowserVerificationStatus::Pending);
}

#[test]
fn browser_placeholder_is_not_applicable_for_backend_only_changes() {
    let result =
        BrowserVerificationPlaceholder.verify(&["apps/workbench-api/src/lib.rs".to_string()]);

    assert_eq!(result.status, BrowserVerificationStatus::NotApplicable);
    assert!(!result.required);
}

#[test]
fn verification_commands_are_inferred_from_project_manifests() {
    let rust = tempfile::tempdir().unwrap();
    std::fs::write(rust.path().join("Cargo.toml"), "[package]\nname='demo'\n").unwrap();
    assert_eq!(infer_verification_commands(rust.path()), vec!["cargo test"]);

    let frontend = tempfile::tempdir().unwrap();
    std::fs::write(
        frontend.path().join("package.json"),
        r#"{"scripts":{"test":"vitest run","build":"vite build"}}"#,
    )
    .unwrap();
    std::fs::write(
        frontend.path().join("pnpm-lock.yaml"),
        "lockfileVersion: 9\n",
    )
    .unwrap();
    assert_eq!(
        infer_verification_commands(frontend.path()),
        vec!["pnpm test", "pnpm build"]
    );

    let scriptless_frontend = tempfile::tempdir().unwrap();
    std::fs::write(scriptless_frontend.path().join("package.json"), "{}").unwrap();
    std::fs::write(
        scriptless_frontend.path().join("pnpm-lock.yaml"),
        "lockfileVersion: 9\n",
    )
    .unwrap();
    assert!(infer_verification_commands(scriptless_frontend.path()).is_empty());

    let bun = tempfile::tempdir().unwrap();
    std::fs::write(
        bun.path().join("package.json"),
        r#"{"scripts":{"test":"bun test","build":"vite build"}}"#,
    )
    .unwrap();
    std::fs::write(bun.path().join("bun.lock"), "").unwrap();
    assert_eq!(
        infer_verification_commands(bun.path()),
        vec!["bun run test", "bun run build"]
    );

    let bun_without_scripts = tempfile::tempdir().unwrap();
    std::fs::write(bun_without_scripts.path().join("bun.lock"), "").unwrap();
    assert!(infer_verification_commands(bun_without_scripts.path()).is_empty());

    let scriptless_make = tempfile::tempdir().unwrap();
    std::fs::write(scriptless_make.path().join("Makefile"), "build:\n\t@true\n").unwrap();
    assert!(infer_verification_commands(scriptless_make.path()).is_empty());

    let non_test_python = tempfile::tempdir().unwrap();
    std::fs::write(
        non_test_python.path().join("requirements.txt"),
        "requests\n",
    )
    .unwrap();
    assert!(infer_verification_commands(non_test_python.path()).is_empty());

    let unknown = tempfile::tempdir().unwrap();
    assert!(infer_verification_commands(unknown.path()).is_empty());
}
