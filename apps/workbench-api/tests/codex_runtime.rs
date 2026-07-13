#![cfg(unix)]

use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use tempfile::TempDir;
use workbench_api::agent::adapter::{AgentAdapter, AgentEventSink};
use workbench_api::agent::codex_cli::{CodexCliAdapter, CodexCliConfig};
use workbench_api::agent::events::AgentEvent;
use workbench_api::agent::task_context::IterationContext;
use workbench_api::domain::ids::{RunId, SourceOfTruthSnapshotId, TaskId};
use workbench_api::domain::loop_contract::TaskLoopContractTerms;

const TEST_SECRET: &str = "sk-runtime-fixture-secret";
static RUNTIME_TEST_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn sanitized_mirror_excludes_sensitive_and_unrelated_generated_paths() {
    let _guard = RUNTIME_TEST_LOCK.lock().unwrap();
    let fixture = RuntimeFixture::new();
    fixture.add_excluded_paths();
    let mut adapter = fixture.adapter();

    let proposal = adapter.propose(&fixture.context()).unwrap();

    assert_eq!(proposal.goal, "Inspect the safe mirror");
    assert_eq!(fixture.logged("planning.mirror-check"), "clean\n");
}

#[test]
fn codex_environment_contains_only_allowlisted_names() {
    let _guard = RUNTIME_TEST_LOCK.lock().unwrap();
    let fixture = RuntimeFixture::new();
    let mut adapter = fixture.adapter();

    adapter.propose(&fixture.context()).unwrap();

    let logged_names = fixture.logged("planning.environment-names");
    let names = logged_names.lines().collect::<Vec<_>>();
    assert!(names.contains(&"NO_COLOR"));
    assert!(names.contains(&"TERM"));
    assert!(!names.contains(&"AI_LOOP_RUNTIME_TEST_FORBIDDEN"));
    assert!(names.iter().all(|name| allowed_environment_name(name)));
}

#[test]
fn parsed_and_streamed_codex_events_are_redacted() {
    let _guard = RUNTIME_TEST_LOCK.lock().unwrap();
    let fixture = RuntimeFixture::new();
    let context = fixture.context();
    let mut adapter = fixture.adapter();
    let sink = CapturingSink::default();

    let proposal = adapter
        .propose_streaming(&context, std::sync::Arc::new(sink.clone()))
        .unwrap();

    assert_events_redacted(&proposal.runtime_events);
    assert_events_redacted(&sink.events());
}

#[test]
fn maker_orphan_reconciliation_handles_legacy_leases_and_ignores_other_roles() {
    let _guard = RUNTIME_TEST_LOCK.lock().unwrap();
    let fixture = RuntimeFixture::new();
    let mut legacy_command = Command::new("/bin/sleep");
    legacy_command.arg("30");
    unsafe {
        legacy_command.pre_exec(|| {
            if libc::setpgid(0, 0) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut legacy_child = legacy_command.spawn().unwrap();
    let legacy_pid = legacy_child.id() as i32;
    let lease_root = std::env::temp_dir().join("ai-loop-workbench/codex-leases");
    fs::create_dir_all(&lease_root).unwrap();
    let legacy_run_id = format!("task4_legacy_orphan_{}", uuid::Uuid::new_v4().simple());
    let legacy_lease = lease_root.join(format!("{legacy_run_id}.json"));
    fs::write(
        &legacy_lease,
        serde_json::to_vec(&serde_json::json!({
            "run_id": legacy_run_id,
            "phase": "execution",
            "pid": legacy_pid,
            "process_group_id": legacy_pid,
            "program": "/bin/sleep"
        }))
        .unwrap(),
    )
    .unwrap();

    let mut reviewer_child = Command::new("/bin/sleep").arg("30").spawn().unwrap();
    let reviewer_pid = reviewer_child.id() as i32;
    let reviewer_lease_dir = lease_root.join("reviewer");
    fs::create_dir_all(&reviewer_lease_dir).unwrap();
    let reviewer_lease = reviewer_lease_dir.join(format!(
        "task4-role-isolation-{}.json",
        uuid::Uuid::new_v4().simple()
    ));
    fs::write(
        &reviewer_lease,
        serde_json::to_vec(&serde_json::json!({
            "run_id": "task4_reviewer_orphan",
            "phase": "review",
            "pid": reviewer_pid,
            "process_group_id": reviewer_pid,
            "program": "/bin/sleep"
        }))
        .unwrap(),
    )
    .unwrap();

    let report = fixture.adapter().reconcile_orphans().unwrap();

    assert_eq!(report.terminated, vec![legacy_run_id]);
    let _ = legacy_child.wait();
    assert!(!legacy_lease.exists());
    assert!(reviewer_lease.exists());
    assert!(reviewer_child.try_wait().unwrap().is_none());
    reviewer_child.kill().unwrap();
    reviewer_child.wait().unwrap();
    fs::remove_file(reviewer_lease).unwrap();
}

#[test]
fn maker_process_leases_use_the_maker_role_directory() {
    let _guard = RUNTIME_TEST_LOCK.lock().unwrap();
    let fixture = RuntimeFixture::new_with_planning_delay();
    let context = fixture.context();
    let run_id = context.run_id.to_string();
    let marker = fixture.logs.path().join("planning.started");
    let maker_lease_dir = std::env::temp_dir().join("ai-loop-workbench/codex-leases/maker");
    let handle = thread::spawn(move || {
        let mut adapter = fixture.adapter();
        adapter.propose(&context)
    });

    wait_for_file(&marker);
    let lease_found = (0..100).any(|_| {
        let found = fs::read_dir(&maker_lease_dir)
            .map(|entries| {
                entries.flatten().any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with(&format!("{run_id}-planning-"))
                })
            })
            .unwrap_or(false);
        if !found {
            thread::sleep(Duration::from_millis(10));
        }
        found
    });

    assert!(lease_found);
    handle.join().unwrap().unwrap();
}

fn allowed_environment_name(name: &str) -> bool {
    matches!(
        name,
        "PATH"
            | "HOME"
            | "CODEX_HOME"
            | "OPENAI_API_KEY"
            | "OPENAI_BASE_URL"
            | "OPENAI_ORG_ID"
            | "OPENAI_PROJECT_ID"
            | "SSL_CERT_FILE"
            | "SSL_CERT_DIR"
            | "HTTPS_PROXY"
            | "HTTP_PROXY"
            | "NO_PROXY"
            | "LANG"
            | "LC_ALL"
            | "LC_CTYPE"
            | "NO_COLOR"
            | "TERM"
    )
}

fn assert_events_redacted(events: &[AgentEvent]) {
    let encoded = serde_json::to_string(events).unwrap();
    assert!(!encoded.contains(TEST_SECRET));
    assert!(encoded.contains("[REDACTED]"));
}

#[derive(Clone, Default)]
struct CapturingSink {
    events: std::sync::Arc<std::sync::Mutex<Vec<AgentEvent>>>,
}

impl CapturingSink {
    fn events(&self) -> Vec<AgentEvent> {
        self.events.lock().unwrap().clone()
    }
}

impl AgentEventSink for CapturingSink {
    fn emit(
        &self,
        event: AgentEvent,
    ) -> Result<(), workbench_api::agent::adapter::AgentAdapterError> {
        self.events.lock().unwrap().push(event);
        Ok(())
    }
}

struct RuntimeFixture {
    _root: TempDir,
    logs: TempDir,
    project: PathBuf,
    executable: PathBuf,
}

impl RuntimeFixture {
    fn new() -> Self {
        Self::with_planning_delay(false)
    }

    fn new_with_planning_delay() -> Self {
        Self::with_planning_delay(true)
    }

    fn with_planning_delay(planning_delay: bool) -> Self {
        let root = tempfile::tempdir().unwrap();
        let logs = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        fs::write(project.join("README.md"), "safe\n").unwrap();
        let executable = root.path().join("fake-codex-runtime");
        write_executable(&executable, &fake_codex_script(logs.path(), planning_delay));
        Self {
            _root: root,
            logs,
            project,
            executable,
        }
    }

    fn add_excluded_paths(&self) {
        for path in [
            ".env",
            ".env.local",
            "service.key",
            "credentials",
            ".git/config",
            ".ai-dev/evidence/evidence.md",
            "target/debug/generated",
            "node_modules/package/index.js",
            "dist/bundle.js",
            ".next/cache/item",
            "coverage/report.json",
        ] {
            let path = self.project.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "fixture-only\n").unwrap();
        }
        symlink(
            ".ai-dev/evidence/evidence.md",
            self.project.join("evidence-link"),
        )
        .unwrap();
    }

    fn adapter(&self) -> CodexCliAdapter {
        CodexCliAdapter::new(CodexCliConfig {
            executable: self.executable.clone(),
            availability_timeout: Duration::from_secs(1),
            planning_timeout: Duration::from_secs(5),
            execution_timeout: Duration::from_secs(5),
            max_output_bytes: 64 * 1024,
        })
    }

    fn context(&self) -> IterationContext {
        IterationContext {
            run_id: RunId::new(format!(
                "run_codex_runtime_{}",
                uuid::Uuid::new_v4().simple()
            )),
            task_id: TaskId::new("task_codex_runtime"),
            sequence: 1,
            project_root: self.project.clone(),
            source_snapshot_id: SourceOfTruthSnapshotId::new("snapshot_codex_runtime"),
            source_snapshot_hash: "snapshot-hash".to_string(),
            task_context_hash: "context-hash".to_string(),
            task_title: "Inspect safe mirror".to_string(),
            task_body: "Return a bounded proposal".to_string(),
            contract: TaskLoopContractTerms::for_task(
                "Inspect the safe mirror",
                &["No project changes".to_string()],
            ),
            previous_state_hash: None,
            previous_failure_class: None,
        }
    }

    fn logged(&self, name: &str) -> String {
        fs::read_to_string(self.logs.path().join(name)).unwrap()
    }
}

fn write_executable(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).unwrap();
}

fn fake_codex_script(log_dir: &Path, planning_delay: bool) -> String {
    let delay = if planning_delay {
        "printf 'started\\n' > '{logs}/planning.started'\nsleep 0.5"
    } else {
        ""
    };
    format!(
        r#"#!/bin/sh
set -eu
out=''
previous=''
for arg in "$@"; do
  if [ "$previous" = '-o' ]; then out="$arg"; fi
  previous="$arg"
done
cat >/dev/null

{{
  [ "${{PATH+x}}" = x ] && printf 'PATH\n'
  [ "${{HOME+x}}" = x ] && printf 'HOME\n'
  [ "${{CODEX_HOME+x}}" = x ] && printf 'CODEX_HOME\n'
  [ "${{OPENAI_API_KEY+x}}" = x ] && printf 'OPENAI_API_KEY\n'
  [ "${{OPENAI_BASE_URL+x}}" = x ] && printf 'OPENAI_BASE_URL\n'
  [ "${{OPENAI_ORG_ID+x}}" = x ] && printf 'OPENAI_ORG_ID\n'
  [ "${{OPENAI_PROJECT_ID+x}}" = x ] && printf 'OPENAI_PROJECT_ID\n'
  [ "${{SSL_CERT_FILE+x}}" = x ] && printf 'SSL_CERT_FILE\n'
  [ "${{SSL_CERT_DIR+x}}" = x ] && printf 'SSL_CERT_DIR\n'
  [ "${{HTTPS_PROXY+x}}" = x ] && printf 'HTTPS_PROXY\n'
  [ "${{HTTP_PROXY+x}}" = x ] && printf 'HTTP_PROXY\n'
  [ "${{NO_PROXY+x}}" = x ] && printf 'NO_PROXY\n'
  [ "${{LANG+x}}" = x ] && printf 'LANG\n'
  [ "${{LC_ALL+x}}" = x ] && printf 'LC_ALL\n'
  [ "${{LC_CTYPE+x}}" = x ] && printf 'LC_CTYPE\n'
  [ "${{NO_COLOR+x}}" = x ] && printf 'NO_COLOR\n'
  [ "${{TERM+x}}" = x ] && printf 'TERM\n'
  [ "${{AI_LOOP_RUNTIME_TEST_FORBIDDEN+x}}" = x ] && printf 'AI_LOOP_RUNTIME_TEST_FORBIDDEN\n'
  true
}} > '{logs}/planning.environment-names'

{delay}

if [ -e .env ] || [ -e .env.local ] || [ -e service.key ] || [ -e credentials ] || [ -e .git ] || [ -e .ai-dev/evidence ] || [ -e evidence-link ] || [ -e target ] || [ -e node_modules ] || [ -e dist ] || [ -e .next ] || [ -e coverage ]; then
  printf 'dirty\n' > '{logs}/planning.mirror-check'
  exit 31
fi
printf 'clean\n' > '{logs}/planning.mirror-check'
cat > "$out" <<'JSON'
{{"goal":"Inspect the safe mirror","current_understanding":{{}},"planned_steps":[],"expected_files":[],"requested_actions":[],"verification_intent":{{}},"known_uncertainty":{{}},"contract_clauses":[],"material_decisions":[]}}
JSON
printf '%s\n' '{{"type":"turn.started","secret":"{secret}"}}'
printf '%s\n' '{{"type":"turn.completed","usage":{{"input_tokens":1,"output_tokens":2}},"message":"OPENAI_API_KEY={secret}"}}'
printf 'authorization=Bearer={secret}\n' >&2
"#,
        logs = log_dir.display(),
        secret = TEST_SECRET,
        delay = delay.replace("{logs}", &log_dir.display().to_string()),
    )
}

fn wait_for_file(path: &Path) {
    for _ in 0..100 {
        if path.exists() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for {}", path.display());
}
