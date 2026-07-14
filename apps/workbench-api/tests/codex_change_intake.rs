#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};
use tempfile::TempDir;
use workbench_api::agent::change_intake_advisor::{
    ChangeIntakeAdvisor, ChangeIntakeAdvisorError, ChangeIntakeAdvisorInput,
    ChangeIntakeAdvisorTask, ChangeIntakeClarification, ChangeRequestContext,
};
use workbench_api::agent::codex_change_intake::{
    CodexCliChangeIntakeAdvisor, CodexCliChangeIntakeAdvisorConfig,
};
use workbench_api::agent::task_context::SourceOfTruthDocument;
use workbench_api::domain::loop_contract::TaskLoopContractTerms;
use workbench_api::domain::policy::PolicyReference;

static ADVISOR_TEST_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn codex_advisor_uses_only_an_ephemeral_control_directory_and_sanitized_packet() {
    let _guard = ADVISOR_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    std::env::set_var("ADVISOR_TEST_SECRET", "must-not-be-inherited");
    let fixture = CodexAdvisorFixture::new(valid_output_json(), FakeBehavior::Allowed);
    let codex_home = fixture.root.path().join("codex-home");
    fs::create_dir(&codex_home).unwrap();
    std::env::set_var("CODEX_HOME", &codex_home);
    let mut input = valid_input();
    input.source_of_truth[0]
        .content
        .push_str(" sk-advisor-input-secret");

    let output = fixture.advisor().analyze(input).unwrap();

    std::env::remove_var("ADVISOR_TEST_SECRET");
    std::env::remove_var("CODEX_HOME");
    assert_eq!(
        output.recommended_route.as_str(),
        "implementation_correction"
    );
    let prompt = fs::read_to_string(fixture.logs.path().join("prompt.txt")).unwrap();
    assert!(prompt.contains("Return all user-facing fields in Chinese"));
    assert!(prompt.contains("system.change-intake"));
    assert!(!prompt.contains("sk-advisor-input-secret"));
    assert!(prompt.contains("[REDACTED]"));
    assert!(!prompt.contains("must-not-be-inherited"));

    let args = fs::read_to_string(fixture.logs.path().join("args.txt")).unwrap();
    for expected in [
        "--strict-config",
        "--ephemeral",
        "--ignore-user-config",
        "--ignore-rules",
        "--ask-for-approval\nnever",
        "--sandbox\nread-only",
        "--disable\nplugins",
        "--disable\nremote_plugin",
        "--disable\napps",
        "--disable\nshell_tool",
        "--disable\nunified_exec",
        "--disable\ncode_mode_host",
        "--disable\nbrowser_use",
        "--disable\ncomputer_use",
        "--disable\nimage_generation",
        "--disable\nworkspace_dependencies",
        "--disable\nmulti_agent",
        "--disable\nhooks",
        "--disable\nrequest_permissions_tool",
        "--disable\nstandalone_web_search",
    ] {
        assert!(args.contains(expected), "missing args fragment: {expected}");
    }
    assert_eq!(
        fs::read_to_string(fixture.logs.path().join("isolation.txt")).unwrap(),
        "clean\n"
    );
    assert_eq!(
        logged_path(fixture.logs.path(), "codex-home.txt"),
        codex_home
    );
    let cwd = logged_path(fixture.logs.path(), "cwd.txt");
    let schema = logged_path(fixture.logs.path(), "schema-path.txt");
    let output = logged_path(fixture.logs.path(), "output-path.txt");
    assert!(normalized_temp_path(&schema).starts_with(&normalized_temp_path(&cwd)));
    assert!(normalized_temp_path(&output).starts_with(&normalized_temp_path(&cwd)));
    assert_ne!(
        normalized_temp_path(&cwd),
        normalized_temp_path(fixture.root.path())
    );
    let schema_text = fs::read_to_string(fixture.logs.path().join("schema.json")).unwrap();
    assert!(schema_text.contains("decision_boundary"));
    assert!(schema_text.contains("current_demand_change"));
    assert!(schema_text.contains("risks_assumptions"));
    assert!(schema_text.contains("additionalProperties"));
}

#[test]
fn codex_advisor_rejects_tool_network_write_and_non_json_events() {
    let _guard = ADVISOR_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    for (behavior, expected) in [
        (FakeBehavior::NetworkTool, "network tool"),
        (FakeBehavior::ExternalTool, "external tool"),
        (FakeBehavior::CommandTool, "command tool"),
        (FakeBehavior::FileWrite, "write"),
        (FakeBehavior::ComputerUse, "external tool"),
    ] {
        let fixture = CodexAdvisorFixture::new(valid_output_json(), behavior);
        let error = fixture.advisor().analyze(valid_input()).unwrap_err();
        assert!(
            matches!(error, ChangeIntakeAdvisorError::PolicyViolation(_)),
            "expected policy violation, got {error}"
        );
        assert!(
            error.to_string().contains(expected),
            "expected {expected} in {error}"
        );
    }

    let fixture = CodexAdvisorFixture::new(valid_output_json(), FakeBehavior::NonJsonEvent);
    let error = fixture.advisor().analyze(valid_input()).unwrap_err();
    assert!(matches!(error, ChangeIntakeAdvisorError::Runtime(_)));
    assert!(error.to_string().contains("non-JSON"), "{error}");
}

#[test]
fn codex_advisor_fails_closed_on_timeout_output_cap_bad_result_and_exit_status() {
    let _guard = ADVISOR_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let hanging = CodexAdvisorFixture::new(valid_output_json(), FakeBehavior::Hanging);
    let error = hanging
        .advisor_with(Duration::from_millis(100), 64 * 1024)
        .analyze(valid_input())
        .unwrap_err()
        .to_string();
    assert!(error.contains("timed out"), "{error}");

    let oversized = CodexAdvisorFixture::new(valid_output_json(), FakeBehavior::OversizedOutput);
    let error = oversized
        .advisor_with(Duration::from_secs(5), 1024)
        .analyze(valid_input())
        .unwrap_err()
        .to_string();
    assert!(error.contains("output limit"), "{error}");

    let mut oversized_result = valid_output_json();
    oversized_result["summary"] = json!("建议".repeat(10_000));
    let oversized_result = CodexAdvisorFixture::new(oversized_result, FakeBehavior::Allowed);
    let error = oversized_result
        .advisor_with(Duration::from_secs(5), 1024)
        .analyze(valid_input())
        .unwrap_err()
        .to_string();
    assert!(error.contains("output limit"), "{error}");

    let malformed = CodexAdvisorFixture::new_raw("not-json", FakeBehavior::Allowed);
    let error = malformed
        .advisor()
        .analyze(valid_input())
        .unwrap_err()
        .to_string();
    assert!(error.contains("strict advisor schema"), "{error}");

    let nonzero = CodexAdvisorFixture::new(valid_output_json(), FakeBehavior::NonZeroExit);
    let error = nonzero
        .advisor()
        .analyze(valid_input())
        .unwrap_err()
        .to_string();
    assert!(error.contains("status"), "{error}");
}

#[test]
fn cancellation_before_analysis_fails_closed_without_spawning_a_session() {
    let _guard = ADVISOR_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let fixture = CodexAdvisorFixture::new(valid_output_json(), FakeBehavior::Allowed);
    let advisor = fixture.advisor();
    advisor.cancel("change_intake_session_fixture").unwrap();

    let error = advisor.analyze(valid_input()).unwrap_err().to_string();

    assert!(error.contains("cancelled"), "{error}");
    assert!(!fixture.logs.path().join("prompt.txt").exists());

    advisor
        .clear_cancellation("change_intake_session_fixture")
        .unwrap();
    advisor.analyze(valid_input()).unwrap();
    assert!(fixture.logs.path().join("prompt.txt").exists());
}

#[test]
fn running_analysis_can_be_cancelled_and_then_retried() {
    let _guard = ADVISOR_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let fixture = CodexAdvisorFixture::new(valid_output_json(), FakeBehavior::Hanging);
    let advisor = fixture.advisor();
    let running = advisor.clone();
    let handle = thread::spawn(move || running.analyze(valid_input()));
    wait_for_file(&fixture.logs.path().join("prompt.txt"));

    advisor.cancel("change_intake_session_fixture").unwrap();
    let error = handle.join().unwrap().unwrap_err().to_string();

    assert!(error.contains("cancelled"), "{error}");
    advisor
        .clear_cancellation("change_intake_session_fixture")
        .unwrap();
}

#[derive(Debug, Clone, Copy)]
enum FakeBehavior {
    Allowed,
    NetworkTool,
    ExternalTool,
    CommandTool,
    FileWrite,
    ComputerUse,
    NonJsonEvent,
    Hanging,
    OversizedOutput,
    NonZeroExit,
}

struct CodexAdvisorFixture {
    root: TempDir,
    logs: TempDir,
    executable: PathBuf,
}

impl CodexAdvisorFixture {
    fn new(response: Value, behavior: FakeBehavior) -> Self {
        Self::new_raw(serde_json::to_string(&response).unwrap(), behavior)
    }

    fn new_raw(response: impl AsRef<[u8]>, behavior: FakeBehavior) -> Self {
        let root = tempfile::tempdir().unwrap();
        let logs = tempfile::tempdir().unwrap();
        fs::write(root.path().join("response.json"), response).unwrap();
        fs::write(root.path().join(".env"), "fixture-only\n").unwrap();
        let executable = root.path().join("fake-codex-change-advisor");
        write_executable(
            &executable,
            &fake_codex_script(logs.path(), &root.path().join("response.json"), behavior),
        );
        Self {
            root,
            logs,
            executable,
        }
    }

    fn advisor(&self) -> CodexCliChangeIntakeAdvisor {
        self.advisor_with(Duration::from_secs(5), 64 * 1024)
    }

    fn advisor_with(
        &self,
        timeout: Duration,
        max_output_bytes: usize,
    ) -> CodexCliChangeIntakeAdvisor {
        CodexCliChangeIntakeAdvisor::new(CodexCliChangeIntakeAdvisorConfig {
            executable: self.executable.clone(),
            timeout,
            max_output_bytes,
        })
    }
}

fn fake_codex_script(logs: &Path, response: &Path, behavior: FakeBehavior) -> String {
    let (event, before_copy, exit) = match behavior {
        FakeBehavior::Allowed => (r#"{"type":"turn.started"}"#, "", "0"),
        FakeBehavior::NetworkTool => (
            r#"{"type":"item.completed","item":{"type":"web_search"}}"#,
            "",
            "0",
        ),
        FakeBehavior::ExternalTool => (
            r#"{"type":"item.completed","item":{"type":"mcp_tool_call"}}"#,
            "",
            "0",
        ),
        FakeBehavior::CommandTool => (
            r#"{"type":"item.completed","item":{"type":"command_execution"}}"#,
            "",
            "0",
        ),
        FakeBehavior::FileWrite => (
            r#"{"type":"item.completed","item":{"type":"file_write"}}"#,
            "",
            "0",
        ),
        FakeBehavior::ComputerUse => (
            r#"{"type":"item.completed","item":{"type":"computer_use"}}"#,
            "",
            "0",
        ),
        FakeBehavior::NonJsonEvent => ("hidden non-json event", "", "0"),
        FakeBehavior::Hanging => (r#"{"type":"turn.started"}"#, "sleep 30", "0"),
        FakeBehavior::OversizedOutput => (
            r#"{"type":"turn.started"}"#,
            "i=0; while [ \"$i\" -lt 500 ]; do printf '%s\\n' '{\"type\":\"turn.started\",\"padding\":\"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\"}'; i=$((i + 1)); done",
            "0",
        ),
        FakeBehavior::NonZeroExit => (r#"{"type":"turn.started"}"#, "", "19"),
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
pwd > '{logs}/cwd.txt'
printf '%s\n' "${{CODEX_HOME:-}}" > '{logs}/codex-home.txt'
printf '%s\n' "$schema" > '{logs}/schema-path.txt'
printf '%s\n' "$out" > '{logs}/output-path.txt'
cp "$schema" '{logs}/schema.json'
if [ -e .env ] || [ -n "${{ADVISOR_TEST_SECRET:-}}" ]; then
  printf 'dirty\n' > '{logs}/isolation.txt'
  exit 31
fi
printf 'clean\n' > '{logs}/isolation.txt'
cat > '{logs}/prompt.txt'
{before_copy}
cp '{response}' "$out"
printf '%s\n' '{event}'
exit {exit}
"#,
        logs = logs.display(),
        response = response.display(),
    )
}

fn logged_path(logs: &Path, name: &str) -> PathBuf {
    PathBuf::from(fs::read_to_string(logs.join(name)).unwrap().trim())
}

fn normalized_temp_path(path: &Path) -> String {
    let rendered = path.to_string_lossy();
    rendered
        .strip_prefix("/private")
        .unwrap_or(&rendered)
        .to_string()
}

fn write_executable(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).unwrap();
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

fn valid_input() -> ChangeIntakeAdvisorInput {
    ChangeIntakeAdvisorInput {
        session_id: "change_intake_session_fixture".to_string(),
        context_hash: "a".repeat(64),
        policy: PolicyReference {
            policy_id: "system.change-intake".to_string(),
            version: "1.0.0".to_string(),
            content_hash: "b".repeat(64),
        },
        source_of_truth: vec![SourceOfTruthDocument {
            name: "PRD.md".to_string(),
            content: "# 当前需求\n保持本地工程工作台。".to_string(),
        }],
        task: ChangeIntakeAdvisorTask {
            task_id: "task_fixture".to_string(),
            title: "修正工作台详情交互".to_string(),
            body: "保持三栏主壳层并补齐变更处理。".to_string(),
            source_snapshot_id: "sot_fixture".to_string(),
            source_snapshot_hash: "c".repeat(64),
            task_context_hash: "d".repeat(64),
        },
        loop_contract: TaskLoopContractTerms::for_task(
            "在已确认边界内修正实现",
            &["三栏主壳层保持不变".to_string()],
        ),
        acceptance_change_request: ChangeRequestContext {
            acceptance_id: "acceptance_fixture".to_string(),
            reason: "详情页与最初原型差距较大".to_string(),
        },
        change_summary: "已完成基础三栏界面，但详情交互仍需修正。".to_string(),
        reviewer_summary: "证据完整，UI 行为与确认原型存在偏差。".to_string(),
        evidence_summaries: vec!["前端测试通过，浏览器截图显示布局偏差。".to_string()],
        clarification: ChangeIntakeClarification {
            change_reason: "恢复最初确认的三栏工程工作台。".to_string(),
            needed_timing: "本轮立即处理。".to_string(),
            expected_scope: "仅修正中心详情与右侧检查器。".to_string(),
            expected_outcome: "主壳层与最初原型一致。".to_string(),
            success_criteria: "三栏布局保留且交互可用。".to_string(),
            preserved_items: "不得替换左侧项目导航和顶栏。".to_string(),
        },
    }
}

fn valid_output_json() -> Value {
    let inherit = || json!({"mode":"inherit","source_status":"confirmed","inherit_reason":"该领域保持原确认内容","draft_delta":null});
    let reopen = || json!({"mode":"reopen","source_status":"confirmed","inherit_reason":null,"draft_delta":"重新确认该领域的详细方案"});
    json!({
        "context_hash": "a".repeat(64),
        "summary": "建议按原需求修正当前实现",
        "recommended_route": "implementation_correction",
        "rationale": "产品目标未变化，偏差来自实现层",
        "impact": {
            "requirements": {"classification":"preserved","reason":"原需求保持不变"},
            "architecture": {"classification":"preserved","reason":"现有架构无需变化"},
            "ui": {"classification":"implementation_gap","reason":"详情没有嵌入三栏主壳层"},
            "testing": {"classification":"implementation_gap","reason":"需要补充布局回归测试"},
            "permissions": {"classification":"preserved","reason":"不需要扩大权限"},
            "decision_boundary": {"classification":"preserved","reason":"继续遵守用户确认门禁"}
        },
        "preserved_items": ["保留左侧项目导航"],
        "changed_items": ["将详情嵌入中心工作区"],
        "route_blueprints": {
            "implementation_correction": {"available":true,"unavailable_reason":null,"blueprint":correction_blueprint()},
            "current_demand_change": {"available":true,"unavailable_reason":null,"domain_plan":{
                "product_intent":inherit(),"scope":inherit(),"user_flows":reopen(),
                "functional_requirements":inherit(),"architecture":inherit(),"ui_ux":reopen(),
                "testing":reopen(),"security_permissions":inherit(),"execution_boundary":inherit(),
                "delivery_plan":reopen(),"risks_assumptions":inherit()
            }},
            "backlog": {"available":true,"unavailable_reason":null,"draft_demand":{"title":"后续优化工作台详情","raw_text":"将非阻断增强放入待办。"},"requires_correction_blueprint":correction_blueprint()},
            "new_demand": {"available":true,"unavailable_reason":null,"draft_demand":{"title":"独立的变更受理体验","raw_text":"在主壳层内设计独立详情能力。"},"requires_correction_blueprint":correction_blueprint()}
        },
        "missing_questions": []
    })
}

fn correction_blueprint() -> Value {
    json!({
        "replacement_story":{"title":"恢复三栏工作台详情","body":"把详情嵌入已确认的主壳层。","acceptance_criteria":["三栏同时可见"]},
        "replacement_task":{"title":"修正详情布局","body":"复用主壳层组件。","goal":"界面与确认原型一致","verification_commands":["npm test"]},
        "contract_scope":{"allowed_actions":["修改详情组件和测试"],"forbidden_actions":["替换主壳层"],"human_decision_points":["改变原始目标时询问用户"]}
    })
}
