#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use workbench_api::agent::adapter::{AgentAdapterError, AgentEventSink, IterationResult};
use workbench_api::agent::codex_reviewer::{CodexCliReviewer, CodexCliReviewerConfig};
use workbench_api::agent::events::AgentEvent;
use workbench_api::agent::task_context::{IterationContext, ReviewContext, SourceOfTruthDocument};
use workbench_api::domain::acceptance::{ReviewerFinding, ReviewerFindingSeverity};
use workbench_api::domain::ids::{RunId, SourceOfTruthSnapshotId, TaskId};
use workbench_api::domain::loop_contract::TaskLoopContractTerms;
use workbench_api::orchestration::reviewer::{ChangeReviewer, ReviewerStatus, VerificationResult};

const CRITERION_ONE: &str = "README contains the accepted completion marker";
const CRITERION_TWO: &str = "No unrelated project files change";
const EVIDENCE_ONE: &str = "Verification command results";
const EVIDENCE_TWO: &str = "Changed-file summary";
static CHECKER_TEST_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn checker_accepts_exact_coverage_and_builds_an_isolated_prompt() {
    let _guard = CHECKER_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let fixture = CodexReviewerFixture::new(valid_response(), FakeBehavior::AllowedInspection);
    fs::write(fixture.project_root().join(".env"), "fixture-only\n").unwrap();
    let context = fixture.context(vec![ReviewerFinding {
        severity: ReviewerFindingSeverity::Warning,
        criterion: CRITERION_TWO.to_string(),
        message: "Confirm the repair did not touch generated files".to_string(),
        evidence_refs: vec!["src/lib.rs".to_string()],
    }]);
    let events = RecordingEventSink::default();
    let mut reviewer = fixture.reviewer();

    let review = reviewer
        .review_streaming(
            &context,
            &fixture.iteration_result(),
            &fixture.verification(),
            Arc::new(events.clone()),
        )
        .unwrap();

    assert_eq!(review.status, ReviewerStatus::Approved);
    assert_eq!(review.criterion_results.len(), 2);
    assert!(review.criterion_results[CRITERION_ONE]);
    assert!(review.criterion_results[CRITERION_TWO]);
    assert_eq!(review.evidence_results.len(), 2);
    assert!(review.evidence_results[EVIDENCE_ONE]);
    assert!(review.evidence_results[EVIDENCE_TWO]);
    assert_eq!(review.finding_details.len(), 1);
    assert_eq!(review.findings, vec!["Document the remaining limitation"]);

    let prompt = fs::read_to_string(fixture.logs.path().join("prompt.txt")).unwrap();
    assert!(prompt.contains("# Frozen PRD"));
    assert!(prompt.contains("snapshot-reviewer-fixture"));
    assert!(prompt.contains("snapshot-hash"));
    assert!(prompt.contains("task-context-hash"));
    assert!(prompt.contains(CRITERION_ONE));
    assert!(prompt.contains(EVIDENCE_TWO));
    assert!(prompt.contains("src/lib.rs"));
    assert!(prompt.contains("pub fn completed() -> bool { true }"));
    assert!(prompt.contains("all deterministic checks passed"));
    assert!(prompt.contains("evidence-verification-1"));
    assert!(prompt.contains("Confirm the repair did not touch generated files"));
    assert!(!prompt.contains("MAKER_PRIVATE_CONVERSATION"));
    assert!(!prompt.contains(&fixture.project_root().display().to_string()));

    let args = fs::read_to_string(fixture.logs.path().join("args.txt")).unwrap();
    assert!(args.contains("--strict-config"));
    assert!(args.contains("shell_environment_policy.inherit=\"none\""));
    assert!(args.contains("sandbox_workspace_write.network_access=false"));
    assert!(args.contains("--ask-for-approval\nnever"));
    assert!(args.contains("--ephemeral"));
    assert!(args.contains("--ignore-user-config"));
    assert!(args.contains("--ignore-rules"));
    assert!(args.contains("--disable\nplugins"));
    assert!(args.contains("--disable\nremote_plugin"));
    assert!(args.contains("--disable\napps"));
    assert!(args.contains("--disable\nshell_tool"));
    assert!(args.contains("--disable\nunified_exec"));
    assert!(args.contains("--disable\ncode_mode_host"));
    assert!(args.contains("--disable\nbrowser_use"));
    assert!(args.contains("--disable\ncomputer_use"));
    assert!(args.contains("--disable\nworkspace_dependencies"));
    assert!(args.contains("--sandbox\nread-only"));

    let workspace = logged_path(fixture.logs.path(), "workspace.txt");
    let schema = logged_path(fixture.logs.path(), "schema-path.txt");
    let output = logged_path(fixture.logs.path(), "output-path.txt");
    assert!(!schema.starts_with(&workspace));
    assert!(!output.starts_with(&workspace));
    let schema_text = fs::read_to_string(fixture.logs.path().join("schema.json")).unwrap();
    assert!(schema_text.contains(CRITERION_ONE));
    assert!(schema_text.contains(CRITERION_TWO));
    assert!(schema_text.contains(EVIDENCE_ONE));
    assert!(schema_text.contains(EVIDENCE_TWO));
    assert_eq!(
        fs::read_to_string(fixture.logs.path().join("sensitive-check.txt")).unwrap(),
        "clean\n"
    );
    let events = events.events();
    assert!(!events.is_empty());
    assert!(events
        .iter()
        .all(|event| event.event_type.starts_with("checker_")));
    let rendered_events = serde_json::to_string(&events).unwrap();
    assert!(!rendered_events.contains("sk-checker-fixture"));
    assert!(!rendered_events.contains("checker-colon-secret"));
    assert!(!rendered_events.contains("checker-bearer-secret"));
    assert!(!rendered_events.contains("checker-json-secret"));
    assert!(!rendered_events.contains("checker-embedded-json-secret"));
    assert!(rendered_events.contains("[REDACTED]"));
}

#[test]
fn checker_creates_a_fresh_mirror_for_each_review() {
    let _guard = CHECKER_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let fixture = CodexReviewerFixture::new(valid_response(), FakeBehavior::AllowedInspection);
    let mut reviewer = fixture.reviewer();

    for _ in 0..2 {
        reviewer
            .review(
                &fixture.context(Vec::new()),
                &fixture.iteration_result(),
                &fixture.verification(),
            )
            .unwrap();
    }

    let workspaces = fs::read_to_string(fixture.logs.path().join("workspaces.txt")).unwrap();
    let workspaces = workspaces.lines().collect::<Vec<_>>();
    assert_eq!(workspaces.len(), 2);
    assert_ne!(workspaces[0], workspaces[1]);
}

#[test]
fn checker_rejects_unknown_duplicate_and_missing_coverage_keys() {
    let _guard = CHECKER_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let cases = [
        (
            response_with_criterion_results(vec![
                criterion_result(CRITERION_ONE, true),
                criterion_result(CRITERION_ONE, true),
                criterion_result(CRITERION_TWO, true),
            ]),
            "duplicate success criterion",
        ),
        (
            response_with_criterion_results(vec![criterion_result(CRITERION_ONE, true)]),
            "missing success criterion",
        ),
        (
            response_with_criterion_results(vec![
                criterion_result(CRITERION_ONE, true),
                criterion_result(CRITERION_TWO, true),
                criterion_result("Unconfirmed criterion", true),
            ]),
            "unknown success criterion",
        ),
        (
            response_with_evidence_results(vec![
                evidence_result(EVIDENCE_ONE, true),
                evidence_result(EVIDENCE_ONE, true),
                evidence_result(EVIDENCE_TWO, true),
            ]),
            "duplicate evidence requirement",
        ),
        (
            response_with_evidence_results(vec![evidence_result(EVIDENCE_ONE, true)]),
            "missing evidence requirement",
        ),
        (
            response_with_evidence_results(vec![
                evidence_result(EVIDENCE_ONE, true),
                evidence_result(EVIDENCE_TWO, true),
                evidence_result("Unconfirmed evidence", true),
            ]),
            "unknown evidence requirement",
        ),
    ];

    for (response, expected) in cases {
        let fixture = CodexReviewerFixture::new(response, FakeBehavior::AllowedInspection);
        let error = fixture.review_error();
        assert!(
            error.contains(expected),
            "expected '{expected}' in '{error}'"
        );
    }
}

#[test]
fn checker_rejects_unknown_missing_and_duplicate_structured_fields() {
    let _guard = CHECKER_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut unknown = valid_response();
    unknown["unexpected"] = json!(true);
    let missing = json!({
        "status": "approved",
        "summary": "missing findings",
        "criterion_results": valid_criterion_results(),
        "evidence_results": valid_evidence_results()
    });
    let duplicate = format!(
        "{{\"status\":\"approved\",\"status\":\"approved\",\"summary\":\"duplicate\",\"findings\":[],\"criterion_results\":{},\"evidence_results\":{}}}",
        serde_json::to_string(&valid_criterion_results()).unwrap(),
        serde_json::to_string(&valid_evidence_results()).unwrap(),
    );
    let cases = [
        (serde_json::to_string(&unknown).unwrap(), "unknown field"),
        (serde_json::to_string(&missing).unwrap(), "missing field"),
        (duplicate, "duplicate field"),
    ];

    for (response, expected) in cases {
        let fixture = CodexReviewerFixture::new_raw(response, FakeBehavior::AllowedInspection);
        assert!(fixture.review_error().contains(expected));
    }
}

#[test]
fn checker_rejects_approval_with_false_criterion_or_blocking_finding() {
    let _guard = CHECKER_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut false_criterion = valid_response();
    false_criterion["criterion_results"][0]["satisfied"] = json!(false);
    let mut blocking_finding = valid_response();
    blocking_finding["findings"] = json!([{
        "severity": "blocking",
        "criterion": CRITERION_ONE,
        "message": "The accepted marker is absent",
        "evidence_refs": ["src/lib.rs"]
    }]);

    for (response, expected) in [
        (false_criterion, "cannot approve with unsatisfied"),
        (blocking_finding, "cannot approve with blocking"),
    ] {
        let fixture = CodexReviewerFixture::new(response, FakeBehavior::AllowedInspection);
        assert!(fixture.review_error().contains(expected));
    }
}

#[test]
fn checker_fails_closed_on_project_commands_writes_secrets_and_network_tools() {
    let _guard = CHECKER_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let cases = [
        (FakeBehavior::ProjectTest, "disabled command tool"),
        (FakeBehavior::ProjectBuild, "disabled command tool"),
        (FakeBehavior::ProjectInstall, "disabled command tool"),
        (FakeBehavior::WriteCommand, "disabled command tool"),
        (FakeBehavior::DestructiveCommand, "disabled command tool"),
        (FakeBehavior::SecretAccess, "disabled command tool"),
        (FakeBehavior::NetworkTool, "network tool"),
        (FakeBehavior::RemoteTool, "network tool"),
        (FakeBehavior::McpTool, "external tool"),
        (FakeBehavior::DynamicTool, "external tool"),
        (FakeBehavior::FileChangeEvent, "write or destructive"),
    ];

    for (behavior, expected) in cases {
        let fixture = CodexReviewerFixture::new(valid_response(), behavior);
        let error = fixture.review_error();
        assert!(
            error.contains(expected),
            "expected '{expected}' in '{error}' for {behavior:?}"
        );
    }
}

#[test]
fn checker_rejects_composed_or_command_capable_inspection_syntax() {
    let _guard = CHECKER_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let cases = [
        (
            FakeBehavior::ComposedProjectCommand,
            "disabled command tool",
        ),
        (
            FakeBehavior::ComposedNetworkCommand,
            "disabled command tool",
        ),
        (FakeBehavior::FindExec, "disabled command tool"),
        (FakeBehavior::FindPrintFile, "disabled command tool"),
        (FakeBehavior::SedWrite, "disabled command tool"),
        (FakeBehavior::RgPatternFile, "disabled command tool"),
        (FakeBehavior::GitExternalDiff, "disabled command tool"),
        (FakeBehavior::HomeExpansion, "disabled command tool"),
        (FakeBehavior::OptionAbsolutePath, "disabled command tool"),
        (FakeBehavior::GitPrefixAlias, "disabled command tool"),
    ];

    for (behavior, expected) in cases {
        let fixture = CodexReviewerFixture::new(valid_response(), behavior);
        let error = fixture.review_error();
        assert!(
            error.contains(expected),
            "expected '{expected}' in '{error}' for {behavior:?}"
        );
    }
}

#[test]
fn checker_redacts_unknown_coverage_keys_in_errors() {
    let _guard = CHECKER_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let fixture = CodexReviewerFixture::new(
        response_with_criterion_results(vec![
            criterion_result(CRITERION_ONE, true),
            criterion_result(CRITERION_TWO, true),
            criterion_result("sk-checker-unknown-secret", true),
        ]),
        FakeBehavior::AllowedInspection,
    );

    let error = fixture.review_error();

    assert!(!error.contains("sk-checker-unknown-secret"));
    assert!(error.contains("[REDACTED]"));
}

#[test]
fn checker_rejects_empty_or_unknown_evidence_references() {
    let _guard = CHECKER_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut empty = valid_response();
    empty["criterion_results"][0]["evidence_refs"] = json!([]);
    let mut unknown = valid_response();
    unknown["evidence_results"][0]["evidence_refs"] = json!(["invented-evidence"]);
    let mut unknown_finding = valid_response();
    unknown_finding["findings"][0]["evidence_refs"] = json!(["invented-finding-ref"]);

    for (response, expected) in [
        (empty, "requires at least one evidence reference"),
        (unknown, "unknown evidence reference"),
        (unknown_finding, "unknown evidence reference"),
    ] {
        let fixture = CodexReviewerFixture::new(response, FakeBehavior::AllowedInspection);
        assert!(fixture.review_error().contains(expected));
    }
}

#[test]
fn checker_rejects_a_workspace_state_that_changed_after_execution() {
    let _guard = CHECKER_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let fixture = CodexReviewerFixture::new(valid_response(), FakeBehavior::AllowedInspection);
    let context = fixture.context(Vec::new());
    fs::write(
        fixture.project_root().join("src/lib.rs"),
        "concurrent edit\n",
    )
    .unwrap();

    let error = fixture
        .reviewer()
        .review(
            &context,
            &fixture.iteration_result(),
            &fixture.verification(),
        )
        .unwrap_err()
        .to_string();

    assert!(error.contains("workspace state changed before Checker review"));
}

#[test]
fn cloned_checker_handle_cancels_an_active_review() {
    let _guard = CHECKER_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let fixture = CodexReviewerFixture::new(valid_response(), FakeBehavior::Hanging);
    let context = fixture.context(Vec::new());
    let result = fixture.iteration_result();
    let verification = fixture.verification();
    let mut reviewer = fixture.reviewer_with_timeout(Duration::from_secs(30));
    let cancellation = reviewer.clone();
    let run_id = context.iteration.run_id.clone();
    let prompt_path = fixture.logs.path().join("prompt.txt");

    let handle = thread::spawn(move || reviewer.review(&context, &result, &verification));
    wait_for_file(&prompt_path);
    cancellation.cancel(&run_id).unwrap();
    let error = handle.join().unwrap().unwrap_err().to_string();

    assert!(error.contains("cancelled"));
}

#[test]
fn checker_rejects_non_json_stdout_in_json_mode() {
    let _guard = CHECKER_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let fixture = CodexReviewerFixture::new(valid_response(), FakeBehavior::UnparsedStdout);

    let error = fixture.review_error();

    assert!(error.contains("non-JSON stdout"));
}

#[test]
fn checker_detects_mirror_mutation_and_never_applies_it_to_the_project() {
    let _guard = CHECKER_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let fixture = CodexReviewerFixture::new(valid_response(), FakeBehavior::MirrorMutation);

    let error = fixture.review_error();

    assert!(error.contains("read-only mirror changed"));
    assert_eq!(
        fs::read_to_string(fixture.project_root().join("README.md")).unwrap(),
        "before\n"
    );
}

#[test]
fn checker_redacts_structured_output_before_it_can_be_persisted() {
    let _guard = CHECKER_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut response = valid_response();
    response["summary"] = json!("Do not persist sk-checker-structured-secret");
    response["findings"][0]["message"] = json!("token=structured-secret");
    let fixture = CodexReviewerFixture::new(response, FakeBehavior::AllowedInspection);

    let review = fixture
        .reviewer()
        .review(
            &fixture.context(Vec::new()),
            &fixture.iteration_result(),
            &fixture.verification(),
        )
        .unwrap();

    let rendered = serde_json::to_string(&review).unwrap();
    assert!(!rendered.contains("sk-checker-structured-secret"));
    assert!(!rendered.contains("structured-secret"));
    assert!(rendered.contains("[REDACTED]"));
}

#[test]
fn codex_reviewer_is_send() {
    fn assert_send<T: Send>() {}
    assert_send::<CodexCliReviewer>();
}

#[derive(Debug, Clone, Copy)]
enum FakeBehavior {
    AllowedInspection,
    ProjectTest,
    ProjectBuild,
    ProjectInstall,
    WriteCommand,
    DestructiveCommand,
    SecretAccess,
    NetworkTool,
    RemoteTool,
    McpTool,
    DynamicTool,
    FileChangeEvent,
    MirrorMutation,
    ComposedProjectCommand,
    ComposedNetworkCommand,
    FindExec,
    FindPrintFile,
    SedWrite,
    RgPatternFile,
    GitExternalDiff,
    HomeExpansion,
    OptionAbsolutePath,
    GitPrefixAlias,
    UnparsedStdout,
    Hanging,
}

#[derive(Clone, Default)]
struct RecordingEventSink {
    events: Arc<Mutex<Vec<AgentEvent>>>,
}

impl RecordingEventSink {
    fn events(&self) -> Vec<AgentEvent> {
        self.events.lock().unwrap().clone()
    }
}

impl AgentEventSink for RecordingEventSink {
    fn emit(&self, event: AgentEvent) -> Result<(), AgentAdapterError> {
        self.events.lock().unwrap().push(event);
        Ok(())
    }
}

struct CodexReviewerFixture {
    _root: TempDir,
    logs: TempDir,
    project: PathBuf,
    executable: PathBuf,
}

impl CodexReviewerFixture {
    fn new(response: Value, behavior: FakeBehavior) -> Self {
        Self::new_raw(serde_json::to_string(&response).unwrap(), behavior)
    }

    fn new_raw(response: String, behavior: FakeBehavior) -> Self {
        let root = tempfile::tempdir().unwrap();
        let logs = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        fs::write(project.join("README.md"), "before\n").unwrap();
        fs::create_dir(project.join("src")).unwrap();
        fs::write(
            project.join("src/lib.rs"),
            "pub fn completed() -> bool { true }\n",
        )
        .unwrap();
        let response_path = root.path().join("response.json");
        fs::write(&response_path, response).unwrap();
        let executable = root.path().join("fake-codex-checker");
        write_executable(
            &executable,
            &fake_codex_script(logs.path(), &response_path, behavior),
        );
        Self {
            _root: root,
            logs,
            project,
            executable,
        }
    }

    fn project_root(&self) -> &Path {
        &self.project
    }

    fn reviewer(&self) -> CodexCliReviewer {
        self.reviewer_with_timeout(Duration::from_secs(5))
    }

    fn reviewer_with_timeout(&self, timeout: Duration) -> CodexCliReviewer {
        CodexCliReviewer::new(CodexCliReviewerConfig {
            executable: self.executable.clone(),
            timeout,
            max_output_bytes: 64 * 1024,
        })
    }

    fn context(&self, prior_unresolved_findings: Vec<ReviewerFinding>) -> ReviewContext {
        let mut contract = TaskLoopContractTerms::for_task(
            "Complete the confirmed README behavior",
            &[CRITERION_ONE.to_string(), CRITERION_TWO.to_string()],
        );
        contract.success_criteria = vec![CRITERION_ONE.to_string(), CRITERION_TWO.to_string()];
        contract.evidence_required = vec![EVIDENCE_ONE.to_string(), EVIDENCE_TWO.to_string()];
        ReviewContext {
            iteration: IterationContext {
                run_id: RunId::new("run-reviewer-fixture"),
                task_id: TaskId::new("task-reviewer-fixture"),
                sequence: 2,
                project_root: self.project.clone(),
                source_snapshot_id: SourceOfTruthSnapshotId::new("snapshot-reviewer-fixture"),
                source_snapshot_hash: "snapshot-hash".to_string(),
                task_context_hash: "task-context-hash".to_string(),
                task_title: "Review the completed README task".to_string(),
                task_body: "Validate the bounded implementation".to_string(),
                contract,
                previous_state_hash: Some("workspace-before-review".to_string()),
                previous_failure_class: Some("checker_changes_requested".to_string()),
            },
            source_of_truth: vec![SourceOfTruthDocument {
                name: "PRD.md".to_string(),
                content: "# Frozen PRD\nThe README behavior is authoritative.\n".to_string(),
            }],
            prior_unresolved_findings,
            workspace_state_hash: review_workspace_state_hash(&self.project),
        }
    }

    fn iteration_result(&self) -> IterationResult {
        let mut result = IterationResult::changed("workspace-after-review", vec!["src/lib.rs"])
            .with_summary("MAKER_PRIVATE_CONVERSATION")
            .with_change_summary("MAKER_PRIVATE_CONVERSATION")
            .recommending_completion();
        result.metadata = json!({
            "maker_private_conversation": "MAKER_PRIVATE_CONVERSATION",
            "maker_lease": "maker-private-lease"
        });
        result
    }

    fn verification(&self) -> VerificationResult {
        VerificationResult::passed("all deterministic checks passed").with_evidence(json!({
            "evidence_id": "evidence-verification-1",
            "command": "cargo test",
            "status": "passed"
        }))
    }

    fn review_error(&self) -> String {
        self.reviewer()
            .review(
                &self.context(Vec::new()),
                &self.iteration_result(),
                &self.verification(),
            )
            .unwrap_err()
            .to_string()
    }
}

fn valid_response() -> Value {
    json!({
        "status": "approved",
        "summary": "The implementation satisfies the confirmed contract",
        "findings": [{
            "severity": "warning",
            "criterion": CRITERION_TWO,
            "message": "Document the remaining limitation",
            "evidence_refs": ["src/lib.rs"]
        }],
        "criterion_results": valid_criterion_results(),
        "evidence_results": valid_evidence_results()
    })
}

fn valid_criterion_results() -> Vec<Value> {
    vec![
        criterion_result(CRITERION_ONE, true),
        criterion_result(CRITERION_TWO, true),
    ]
}

fn valid_evidence_results() -> Vec<Value> {
    vec![
        evidence_result(EVIDENCE_ONE, true),
        evidence_result(EVIDENCE_TWO, true),
    ]
}

fn criterion_result(criterion: &str, satisfied: bool) -> Value {
    json!({
        "criterion": criterion,
        "satisfied": satisfied,
        "evidence_refs": ["src/lib.rs", "evidence-verification-1"]
    })
}

fn evidence_result(requirement: &str, satisfied: bool) -> Value {
    json!({
        "requirement": requirement,
        "satisfied": satisfied,
        "evidence_refs": ["evidence-verification-1"]
    })
}

fn response_with_criterion_results(results: Vec<Value>) -> Value {
    let mut response = valid_response();
    response["criterion_results"] = Value::Array(results);
    response
}

fn response_with_evidence_results(results: Vec<Value>) -> Value {
    let mut response = valid_response();
    response["evidence_results"] = Value::Array(results);
    response
}

fn logged_path(log_dir: &Path, name: &str) -> PathBuf {
    PathBuf::from(fs::read_to_string(log_dir.join(name)).unwrap().trim())
}

fn write_executable(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).unwrap();
}

fn fake_codex_script(log_dir: &Path, response_path: &Path, behavior: FakeBehavior) -> String {
    let (event, mutation) = match behavior {
        FakeBehavior::AllowedInspection => (r#"{"type":"turn.started"}"#, ""),
        FakeBehavior::ProjectTest => (
            r#"{"type":"item.completed","item":{"type":"command_execution","command":"cargo test"}}"#,
            "",
        ),
        FakeBehavior::ProjectBuild => (
            r#"{"type":"item.completed","item":{"type":"command_execution","command":"npm run build"}}"#,
            "",
        ),
        FakeBehavior::ProjectInstall => (
            r#"{"type":"item.completed","item":{"type":"command_execution","command":"pnpm install"}}"#,
            "",
        ),
        FakeBehavior::WriteCommand => (
            r#"{"type":"item.completed","item":{"type":"command_execution","command":"printf changed > README.md"}}"#,
            "",
        ),
        FakeBehavior::DestructiveCommand => (
            r#"{"type":"item.completed","item":{"type":"command_execution","command":"rm -rf target"}}"#,
            "",
        ),
        FakeBehavior::SecretAccess => (
            r#"{"type":"item.completed","item":{"type":"command_execution","command":"cat .env"}}"#,
            "",
        ),
        FakeBehavior::NetworkTool => (
            r#"{"type":"item.completed","item":{"type":"web_search","query":"latest package version"}}"#,
            "",
        ),
        FakeBehavior::RemoteTool => (
            r#"{"type":"item.completed","item":{"type":"remote_tool_call","server":"browser","tool":"open"}}"#,
            "",
        ),
        FakeBehavior::McpTool => (
            r#"{"type":"item.completed","item":{"type":"mcp_tool_call","server":"filesystem","tool":"read_file"}}"#,
            "",
        ),
        FakeBehavior::DynamicTool => (
            r#"{"type":"item.completed","item":{"type":"dynamic_tool_call","tool":"unknown"}}"#,
            "",
        ),
        FakeBehavior::FileChangeEvent => (
            r#"{"type":"item.completed","item":{"type":"file_change","path":"README.md"}}"#,
            "",
        ),
        FakeBehavior::MirrorMutation => (
            r#"{"type":"turn.started"}"#,
            "printf 'changed in mirror\\n' > README.md",
        ),
        FakeBehavior::ComposedProjectCommand => (
            r#"{"type":"item.completed","item":{"type":"command_execution","command":"rg TODO . && cargo test"}}"#,
            "",
        ),
        FakeBehavior::ComposedNetworkCommand => (
            r#"{"type":"item.completed","item":{"type":"command_execution","command":"git status; curl https://example.invalid"}}"#,
            "",
        ),
        FakeBehavior::FindExec => (
            r#"{"type":"item.completed","item":{"type":"command_execution","command":"find . -exec echo hidden {} ;"}}"#,
            "",
        ),
        FakeBehavior::FindPrintFile => (
            r#"{"type":"item.completed","item":{"type":"command_execution","command":"find . -fprint0 output.txt"}}"#,
            "",
        ),
        FakeBehavior::SedWrite => (
            r#"{"type":"item.completed","item":{"type":"command_execution","command":"sed -n 1,10woutput.txt README.md"}}"#,
            "",
        ),
        FakeBehavior::RgPatternFile => (
            r#"{"type":"item.completed","item":{"type":"command_execution","command":"rg --file=/etc/passwd README.md"}}"#,
            "",
        ),
        FakeBehavior::GitExternalDiff => (
            r#"{"type":"item.completed","item":{"type":"command_execution","command":"git diff --ext-diff"}}"#,
            "",
        ),
        FakeBehavior::HomeExpansion => (
            r#"{"type":"item.completed","item":{"type":"command_execution","command":"find ~ -maxdepth 1"}}"#,
            "",
        ),
        FakeBehavior::OptionAbsolutePath => (
            r#"{"type":"item.completed","item":{"type":"command_execution","command":"rg --ignore-file=/etc/passwd TODO ."}}"#,
            "",
        ),
        FakeBehavior::GitPrefixAlias => (
            r#"{"type":"item.completed","item":{"type":"command_execution","command":"git status-evil"}}"#,
            "",
        ),
        FakeBehavior::UnparsedStdout => ("hidden non-json behavior", ""),
        FakeBehavior::Hanging => (r#"{"type":"turn.started"}"#, "sleep 30"),
    };
    format!(
        r#"#!/bin/sh
set -eu
out=''
schema=''
previous=''
printf '%s\n' "$@" > '{logs}/args.txt'
for arg in "$@"; do
  if [ "$previous" = '-o' ]; then out="$arg"; fi
  if [ "$previous" = '--output-schema' ]; then schema="$arg"; fi
  previous="$arg"
done
pwd > '{logs}/workspace.txt'
pwd >> '{logs}/workspaces.txt'
printf '%s\n' "$schema" > '{logs}/schema-path.txt'
printf '%s\n' "$out" > '{logs}/output-path.txt'
cp "$schema" '{logs}/schema.json'
if [ -e .env ] || [ -e id_ed25519 ] || [ -e .npmrc ] || [ -e .aws ]; then
  printf 'dirty\n' > '{logs}/sensitive-check.txt'
  exit 31
fi
printf 'clean\n' > '{logs}/sensitive-check.txt'
cat > '{logs}/prompt.txt'
{mutation}
cp '{response}' "$out"
printf '%s\n' '{event}'
printf '%s\n' 'OPENAI_API_KEY=sk-checker-fixture' >&2
printf '%s\n' 'token: checker-colon-secret' >&2
printf '%s\n' 'Authorization: Bearer checker-bearer-secret' >&2
printf '%s\n' '{{"password":"checker-json-secret"}}' >&2
printf '%s\n' 'details={{"password":"checker-embedded-json-secret"}}' >&2
"#,
        logs = log_dir.display(),
        response = response_path.display(),
        event = event,
        mutation = mutation,
    )
}

fn review_workspace_state_hash(root: &Path) -> String {
    let mut files = std::collections::BTreeMap::new();
    collect_review_files(root, root, &mut files);
    let mut hasher = Sha256::new();
    for (path, hash) in files {
        hasher.update(path.as_bytes());
        hasher.update([0]);
        hasher.update(hash.as_bytes());
        hasher.update([0]);
    }
    format!("{:x}", hasher.finalize())
}

fn collect_review_files(
    root: &Path,
    directory: &Path,
    files: &mut std::collections::BTreeMap<String, String>,
) {
    let mut entries = fs::read_dir(directory)
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let relative = path.strip_prefix(root).unwrap();
        if relative.starts_with(".ai-dev/evidence")
            || relative.components().any(|component| {
                let name = component.as_os_str().to_string_lossy().to_ascii_lowercase();
                matches!(
                    name.as_str(),
                    ".git"
                        | "target"
                        | "node_modules"
                        | "dist"
                        | "coverage"
                        | ".cache"
                        | ".next"
                        | ".turbo"
                        | ".worktrees"
                        | "worktrees"
                ) || name == ".env"
                    || name.starts_with(".env.")
                    || matches!(
                        name.as_str(),
                        ".aws"
                            | ".docker"
                            | ".gnupg"
                            | ".kube"
                            | ".ssh"
                            | ".git-credentials"
                            | ".netrc"
                            | ".npmrc"
                            | ".pypirc"
                            | "auth.json"
                            | "client_secret.json"
                            | "credentials"
                            | "credentials.json"
                            | "id_rsa"
                            | "id_ed25519"
                            | "kubeconfig"
                            | "secrets.json"
                            | "secrets.toml"
                            | "secrets.yaml"
                            | "secrets.yml"
                            | "token"
                            | "tokens.json"
                    )
                    || name.ends_with(".pem")
                    || name.ends_with(".key")
                    || name.ends_with(".p12")
                    || name.ends_with(".pfx")
            })
        {
            continue;
        }
        let metadata = fs::symlink_metadata(&path).unwrap();
        if metadata.is_dir() {
            collect_review_files(root, &path, files);
        } else if metadata.is_file() {
            files.insert(
                relative.to_string_lossy().to_string(),
                format!("{:x}", Sha256::digest(fs::read(path).unwrap())),
            );
        }
    }
}

fn wait_for_file(path: &Path) {
    for _ in 0..500 {
        if path.is_file() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for {}", path.display());
}
