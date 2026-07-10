#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tempfile::TempDir;
use workbench_api::agent::adapter::{
    ActionClass, ActionRequest, AdapterAvailabilityStatus, AgentAdapter,
};
use workbench_api::agent::codex_cli::{CodexCliAdapter, CodexCliConfig};
use workbench_api::agent::task_context::IterationContext;
use workbench_api::domain::ids::{RunId, SourceOfTruthSnapshotId, TaskId};
use workbench_api::domain::loop_contract::TaskLoopContractTerms;

#[test]
fn availability_requires_the_non_interactive_structured_output_flags() {
    let fixture = CodexFixture::new(FakeMode::Successful);
    let adapter = fixture.adapter();

    let availability = adapter.check_available().unwrap();

    assert_eq!(availability.status, AdapterAvailabilityStatus::Available);
    assert_eq!(availability.version.as_deref(), Some("0.144.1"));
    assert!(availability.capabilities.structured_output);
    assert!(availability.capabilities.json_events);
    assert!(availability.capabilities.ephemeral_sessions);
    assert!(availability.capabilities.read_only_planning);
    assert!(availability.capabilities.workspace_write_execution);
}

#[test]
fn proposal_and_execution_use_two_sandboxed_calls_and_apply_only_authorized_changes() {
    let fixture = CodexFixture::new(FakeMode::Successful);
    let context = fixture.context();
    fs::write(fixture.project_root().join(".env"), "SECRET=fixture\n").unwrap();
    fs::write(fixture.project_root().join("id_ed25519"), "fixture-key\n").unwrap();
    fs::write(
        fixture.project_root().join(".npmrc"),
        "//registry.example/:_authToken=fixture\n",
    )
    .unwrap();
    fs::create_dir(fixture.project_root().join(".aws")).unwrap();
    fs::write(
        fixture.project_root().join(".aws/credentials"),
        "fixture-cloud-credential\n",
    )
    .unwrap();
    let mut readme_permissions = fs::metadata(fixture.project_root().join("README.md"))
        .unwrap()
        .permissions();
    readme_permissions.set_mode(0o755);
    fs::set_permissions(fixture.project_root().join("README.md"), readme_permissions).unwrap();
    let mut adapter = fixture.adapter();

    let proposal = adapter.propose(&context).unwrap();

    assert_eq!(proposal.goal, "Complete the bounded README change");
    assert_eq!(
        proposal.requested_actions,
        vec![ActionRequest::new(
            ActionClass::ModifyProjectFiles,
            "README.md"
        )]
    );
    assert!(!proposal.runtime_events.is_empty());
    assert_eq!(
        fs::read_to_string(fixture.project_root().join("README.md")).unwrap(),
        "before\n"
    );

    let result = adapter
        .execute(&context, &proposal, &proposal.requested_actions)
        .unwrap();

    assert_eq!(result.changed_files, vec!["README.md"]);
    assert_eq!(result.summary, "Updated the authorized README file");
    assert!(result.completion_recommended);
    assert!(result.output_bytes > 0);
    assert_eq!(result.agent_turns, 2);
    assert!(result.wall_clock_seconds >= 2);
    assert_eq!(result.metadata["input_tokens"], 13);
    assert_eq!(result.metadata["output_tokens"], 16);
    assert!(result
        .events
        .iter()
        .any(|event| event.event_type == "codex_stderr"));
    assert_eq!(
        fs::read_to_string(fixture.project_root().join("README.md")).unwrap(),
        "after\n"
    );
    assert_eq!(
        fs::metadata(fixture.project_root().join("README.md"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o755
    );
    assert_eq!(
        fs::read_to_string(fixture.project_root().join(".env")).unwrap(),
        "SECRET=fixture\n"
    );
    assert_eq!(
        fs::read_to_string(fixture.project_root().join("id_ed25519")).unwrap(),
        "fixture-key\n"
    );
    assert_eq!(
        fs::read_to_string(fixture.project_root().join(".npmrc")).unwrap(),
        "//registry.example/:_authToken=fixture\n"
    );
    assert_eq!(
        fs::read_to_string(fixture.project_root().join(".aws/credentials")).unwrap(),
        "fixture-cloud-credential\n"
    );

    let planning_args = fs::read_to_string(fixture.logs.path().join("planning.args")).unwrap();
    assert!(planning_args.contains("--sandbox\nread-only"));
    assert!(planning_args.contains("--output-schema"));
    assert!(planning_args.contains("--ephemeral"));
    assert!(planning_args.contains("shell_environment_policy.inherit=\"none\""));
    let execution_args = fs::read_to_string(fixture.logs.path().join("execution.args")).unwrap();
    assert!(execution_args.contains("--sandbox\nworkspace-write"));
    assert!(execution_args.contains("sandbox_workspace_write.network_access=false"));
    assert_eq!(
        fs::read_to_string(fixture.logs.path().join("planning.secret-check")).unwrap(),
        "clean\n"
    );
    assert_eq!(
        fs::read_to_string(fixture.logs.path().join("execution.secret-check")).unwrap(),
        "clean\n"
    );
}

#[test]
fn unauthorized_changes_in_the_isolated_workspace_are_never_applied() {
    let fixture = CodexFixture::new(FakeMode::UnauthorizedChange);
    let context = fixture.context();
    let mut adapter = fixture.adapter();
    let proposal = adapter.propose(&context).unwrap();

    let error = adapter
        .execute(&context, &proposal, &proposal.requested_actions)
        .unwrap_err();

    assert!(error
        .to_string()
        .contains("unauthorized isolated-workspace change"));
    assert_eq!(
        fs::read_to_string(fixture.project_root().join("README.md")).unwrap(),
        "before\n"
    );
    assert!(!fixture.project_root().join("outside.txt").exists());
}

#[test]
fn execution_timeout_is_reported_without_applying_partial_changes() {
    let fixture = CodexFixture::new(FakeMode::HangingExecution);
    let context = fixture.context();
    let mut adapter = fixture.adapter_with_timeout(Duration::from_millis(150));
    let proposal = adapter.propose(&context).unwrap();

    let error = adapter
        .execute(&context, &proposal, &proposal.requested_actions)
        .unwrap_err();

    assert!(error.to_string().contains("timed out"));
    assert_eq!(
        fs::read_to_string(fixture.project_root().join("README.md")).unwrap(),
        "before\n"
    );
}

#[test]
fn project_changes_during_execution_are_not_overwritten() {
    let fixture = CodexFixture::new(FakeMode::DelayedExecution);
    let context = fixture.context();
    let mut adapter = fixture.adapter();
    let proposal = adapter.propose(&context).unwrap();
    let project_readme = fixture.project_root().join("README.md");
    let user_edit = project_readme.clone();
    let editor = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        fs::write(user_edit, "user edit\n").unwrap();
    });

    let error = adapter
        .execute(&context, &proposal, &proposal.requested_actions)
        .unwrap_err();
    editor.join().unwrap();

    assert!(error
        .to_string()
        .contains("project changed after Codex planning"));
    assert_eq!(fs::read_to_string(project_readme).unwrap(), "user edit\n");
}

#[test]
fn invalid_later_change_prevents_all_project_writes() {
    let fixture = CodexFixture::new(FakeMode::InvalidSecondChange);
    let context = fixture.context();
    let mut adapter = fixture.adapter();
    let proposal = adapter.propose(&context).unwrap();

    let error = adapter
        .execute(&context, &proposal, &proposal.requested_actions)
        .unwrap_err();

    assert!(error.to_string().contains("not a regular file update"));
    assert_eq!(
        fs::read_to_string(fixture.project_root().join("README.md")).unwrap(),
        "before\n"
    );
    assert!(!fixture.project_root().join("z-linked").exists());
}

#[test]
fn failed_codex_stderr_is_redacted_before_returning_an_error() {
    let fixture = CodexFixture::new(FakeMode::SecretFailure);
    let context = fixture.context();
    let mut adapter = fixture.adapter();

    let error = adapter.propose(&context).unwrap_err().to_string();

    assert!(!error.contains("sk-fixture-secret"));
    assert!(error.contains("[REDACTED]"));
}

#[derive(Clone, Copy)]
enum FakeMode {
    Successful,
    UnauthorizedChange,
    HangingExecution,
    DelayedExecution,
    InvalidSecondChange,
    SecretFailure,
}

struct CodexFixture {
    _root: TempDir,
    logs: TempDir,
    project: PathBuf,
    executable: PathBuf,
}

impl CodexFixture {
    fn new(mode: FakeMode) -> Self {
        let root = tempfile::tempdir().unwrap();
        let logs = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        fs::write(project.join("README.md"), "before\n").unwrap();
        let executable = root.path().join("fake-codex");
        write_executable(&executable, &fake_codex_script(logs.path(), mode));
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

    fn adapter(&self) -> CodexCliAdapter {
        self.adapter_with_timeout(Duration::from_secs(5))
    }

    fn adapter_with_timeout(&self, execution_timeout: Duration) -> CodexCliAdapter {
        CodexCliAdapter::new(CodexCliConfig {
            executable: self.executable.clone(),
            availability_timeout: Duration::from_secs(1),
            planning_timeout: Duration::from_secs(5),
            execution_timeout,
            max_output_bytes: 64 * 1024,
        })
    }

    fn context(&self) -> IterationContext {
        IterationContext {
            run_id: RunId::new("run_codex_fixture"),
            task_id: TaskId::new("task_codex_fixture"),
            sequence: 1,
            project_root: self.project.clone(),
            source_snapshot_id: SourceOfTruthSnapshotId::new("snapshot_codex_fixture"),
            source_snapshot_hash: "snapshot-hash".to_string(),
            task_context_hash: "context-hash".to_string(),
            task_title: "Update README".to_string(),
            task_body: "Add the confirmed completion line".to_string(),
            contract: TaskLoopContractTerms::for_task(
                "Complete the bounded README change",
                &["README shows the completed state".to_string()],
            ),
            previous_state_hash: None,
            previous_failure_class: None,
        }
    }
}

fn write_executable(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).unwrap();
}

fn fake_codex_script(log_dir: &Path, mode: FakeMode) -> String {
    let execution_body = match mode {
        FakeMode::Successful => "printf 'after\\n' > README.md",
        FakeMode::UnauthorizedChange => {
            "printf 'after\\n' > README.md\nprintf 'not authorized\\n' > outside.txt"
        }
        FakeMode::HangingExecution => "printf 'partial\\n' > README.md\nsleep 30",
        FakeMode::DelayedExecution => "sleep 0.3\nprintf 'after\\n' > README.md",
        FakeMode::InvalidSecondChange => "printf 'after\\n' > README.md\nln -s README.md z-linked",
        FakeMode::SecretFailure => "printf 'after\\n' > README.md",
    };
    let requested_actions = match mode {
        FakeMode::InvalidSecondChange => {
            r#"[{"class":"modify_project_files","target":"README.md"},{"class":"modify_project_files","target":"z-linked"}]"#
        }
        _ => r#"[{"class":"modify_project_files","target":"README.md"}]"#,
    };
    let planning_failure = match mode {
        FakeMode::SecretFailure => "printf 'OPENAI_API_KEY=sk-fixture-secret\\n' >&2\n  exit 41",
        _ => "",
    };
    format!(
        r#"#!/bin/sh
set -eu
if [ "${{1:-}}" = "--version" ]; then
  printf 'codex-cli 0.144.1\n'
  exit 0
fi
if [ "${{1:-}}" = "exec" ] && [ "${{2:-}}" = "--help" ]; then
  printf '%s\n' '--json --output-schema --ephemeral --sandbox read-only workspace-write'
  exit 0
fi

out=''
sandbox=''
previous=''
for arg in "$@"; do
  if [ "$previous" = '-o' ]; then out="$arg"; fi
  if [ "$previous" = '--sandbox' ]; then sandbox="$arg"; fi
  previous="$arg"
done
cat >/dev/null

if [ "$sandbox" = 'read-only' ]; then
  printf '%s\n' "$@" > '{logs}/planning.args'
  if [ -e .env ] || [ -e id_ed25519 ] || [ -e .npmrc ] || [ -e .aws ]; then printf 'dirty\n' > '{logs}/planning.secret-check'; exit 31; fi
  printf 'clean\n' > '{logs}/planning.secret-check'
  {planning_failure}
  cat > "$out" <<'JSON'
{{"goal":"Complete the bounded README change","current_understanding":{{"scope":"README only"}},"planned_steps":["Update the confirmed file"],"expected_files":["README.md"],"requested_actions":{requested_actions},"verification_intent":{{"command":"cargo test"}},"known_uncertainty":{{}},"contract_clauses":["Modify product and test files required by this task"],"material_decisions":[{{"decision_class":"autonomous","category":"implementation_order","decision":"Edit README first","rationale":"The contract delegates routine implementation order","authority_source":"contract.decision_boundary.autonomous_decisions"}}]}}
JSON
  printf '%s\n' '{{"type":"thread.started","thread_id":"thread-plan"}}'
  printf '%s\n' '{{"type":"turn.started"}}'
  printf '%s\n' '{{"type":"turn.completed","usage":{{"input_tokens":5,"output_tokens":7}}}}'
  printf 'planning warning\n' >&2
  exit 0
fi

printf '%s\n' "$@" > '{logs}/execution.args'
if [ -e .env ] || [ -e id_ed25519 ] || [ -e .npmrc ] || [ -e .aws ]; then printf 'dirty\n' > '{logs}/execution.secret-check'; exit 32; fi
printf 'clean\n' > '{logs}/execution.secret-check'
{execution_body}
cat > "$out" <<'JSON'
{{"summary":"Updated the authorized README file","change_summary":"README.md now contains the confirmed completion state","completion_recommended":true}}
JSON
printf '%s\n' '{{"type":"thread.started","thread_id":"thread-exec"}}'
printf '%s\n' '{{"type":"turn.started"}}'
printf '%s\n' '{{"type":"item.completed","item":{{"type":"command_execution","duration_ms":120}}}}'
printf '%s\n' '{{"type":"turn.completed","usage":{{"input_tokens":8,"output_tokens":9}}}}'
printf 'execution warning\n' >&2
"#,
        logs = log_dir.display(),
        execution_body = execution_body,
        requested_actions = requested_actions,
        planning_failure = planning_failure,
    )
}
