use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use uuid::Uuid;

use super::adapter::{
    ActionClass, ActionRequest, AdapterAvailability, AdapterCancelStatus, AdapterCapabilities,
    AgentAdapter, AgentAdapterError, AgentEventSink, AgentProposal, IterationResult,
    IterationResultStatus, NoopAgentEventSink,
};
use super::events::{redact_text, AgentEvent};
use super::process::{
    CancelStatus, OrphanReconciliationReport, ProcessOutput, ProcessSpec, ProcessStream,
    ProcessSupervisor, ProcessTermination,
};
use super::task_context::IterationContext;

const PROPOSAL_SCHEMA: &str = r#"{
  "$schema":"https://json-schema.org/draft/2020-12/schema",
  "type":"object",
  "additionalProperties":false,
  "required":["goal","current_understanding","planned_steps","expected_files","requested_actions","verification_intent","known_uncertainty","contract_clauses","material_decisions"],
  "properties":{
    "goal":{"type":"string"},
    "current_understanding":{"type":"object"},
    "planned_steps":{"type":"array","items":{"type":"string"}},
    "expected_files":{"type":"array","items":{"type":"string"}},
    "requested_actions":{"type":"array","items":{"type":"object","additionalProperties":false,"required":["class","target"],"properties":{"class":{"type":"string","enum":["read_project_files","modify_project_files","run_verification","repair_verification_failure","install_dependency","access_network","read_secrets","change_source_of_truth","change_loop_contract","change_architecture","change_scope","deploy","destructive_operation"]},"target":{"type":"string"}}}},
    "verification_intent":{"type":"object"},
    "known_uncertainty":{"type":"object"},
    "contract_clauses":{"type":"array","items":{"type":"string"}},
    "material_decisions":{"type":"array","items":{"type":"object","additionalProperties":false,"required":["decision_class","category","decision","rationale","authority_source"],"properties":{"decision_class":{"type":"string","enum":["autonomous","delegated","approval_required","forbidden"]},"category":{"type":"string"},"decision":{"type":"string"},"rationale":{"type":"string"},"authority_source":{"type":"string"}}}}
  }
}"#;

const EXECUTION_SCHEMA: &str = r#"{
  "$schema":"https://json-schema.org/draft/2020-12/schema",
  "type":"object",
  "additionalProperties":false,
  "required":["summary","change_summary","completion_recommended"],
  "properties":{
    "summary":{"type":"string"},
    "change_summary":{"type":"string"},
    "completion_recommended":{"type":"boolean"}
  }
}"#;

#[derive(Debug, Clone)]
pub struct CodexCliConfig {
    pub executable: PathBuf,
    pub availability_timeout: Duration,
    pub planning_timeout: Duration,
    pub execution_timeout: Duration,
    pub max_output_bytes: usize,
}

impl Default for CodexCliConfig {
    fn default() -> Self {
        Self {
            executable: PathBuf::from("codex"),
            availability_timeout: Duration::from_secs(5),
            planning_timeout: Duration::from_secs(180),
            execution_timeout: Duration::from_secs(900),
            max_output_bytes: 1024 * 1024,
        }
    }
}

pub struct CodexCliAdapter {
    config: CodexCliConfig,
    supervisor: ProcessSupervisor,
    pending: Option<PendingExecution>,
}

impl CodexCliAdapter {
    pub fn new(config: CodexCliConfig) -> Self {
        Self {
            config,
            supervisor: ProcessSupervisor::new(),
            pending: None,
        }
    }

    pub fn reconcile_orphans(&self) -> Result<OrphanReconciliationReport, AgentAdapterError> {
        self.supervisor
            .reconcile_orphans(&lease_dir())
            .map_err(|error| AgentAdapterError::Runtime(error.to_string()))
    }

    fn run_codex(
        &self,
        context: &IterationContext,
        workspace: &Path,
        control: &Path,
        phase: CodexPhase,
        prompt: &str,
        event_sink: Arc<dyn AgentEventSink>,
    ) -> Result<CodexInvocation, AgentAdapterError> {
        let schema_path = control.join(format!("{}.schema.json", phase.as_str()));
        let output_path = control.join(format!("{}.final.json", phase.as_str()));
        fs::write(&schema_path, phase.schema())?;
        let args = codex_args(phase, workspace, &schema_path, &output_path);
        let output = self.supervisor.run_streaming(
            context.run_id.as_str(),
            phase.as_str(),
            ProcessSpec::new(&self.config.executable, workspace)
                .with_args(args)
                .with_stdin(prompt.as_bytes().to_vec())
                .with_environment(codex_environment())
                .with_timeout(phase.timeout(&self.config))
                .with_max_output_bytes(self.config.max_output_bytes)
                .with_lease_dir(lease_dir()),
            move |stream, line| {
                if let Some(event) = process_line_event(stream, line) {
                    event_sink.emit(event).map_err(|error| error.to_string())?;
                }
                Ok(())
            },
        )?;
        ensure_successful_process(phase, &output)?;
        let final_message = fs::read_to_string(&output_path).map_err(|error| {
            AgentAdapterError::Runtime(format!(
                "Codex {} did not produce a structured final message: {error}",
                phase.as_str()
            ))
        })?;
        let parsed = parse_codex_events(&output);
        Ok(CodexInvocation {
            final_message,
            events: parsed.events,
            usage: parsed.usage,
            max_command_seconds: parsed.max_command_seconds,
            output_bytes: (output.stdout.len() + output.stderr.len()) as i64,
            duration_seconds: output.duration.as_secs().max(1) as i64,
            exit_code: output.exit_code,
            output_truncated: output.output_truncated,
        })
    }
}

impl AgentAdapter for CodexCliAdapter {
    fn kind(&self) -> &str {
        "codex_cli"
    }

    fn check_available(&self) -> Result<AdapterAvailability, AgentAdapterError> {
        let version = match self.supervisor.run(
            &format!("availability_{}", Uuid::new_v4().simple()),
            "availability",
            ProcessSpec::new(&self.config.executable, std::env::temp_dir())
                .with_args(["--version"])
                .with_environment(availability_environment())
                .with_timeout(self.config.availability_timeout)
                .with_max_output_bytes(16 * 1024),
        ) {
            Ok(output)
                if output.termination == ProcessTermination::Exited
                    && output.exit_code == Some(0) =>
            {
                String::from_utf8_lossy(&output.stdout)
                    .split_whitespace()
                    .last()
                    .map(ToString::to_string)
            }
            Ok(output) => {
                return Ok(AdapterAvailability::unavailable(
                    self.kind(),
                    format!("Codex version check failed: {:?}", output.termination),
                ));
            }
            Err(error) => {
                return Ok(AdapterAvailability::unavailable(
                    self.kind(),
                    error.to_string(),
                ));
            }
        };
        let help = self.supervisor.run(
            &format!("availability_{}", Uuid::new_v4().simple()),
            "availability",
            ProcessSpec::new(&self.config.executable, std::env::temp_dir())
                .with_args(["exec", "--help"])
                .with_environment(availability_environment())
                .with_timeout(self.config.availability_timeout)
                .with_max_output_bytes(64 * 1024),
        )?;
        let help_text = String::from_utf8_lossy(&help.stdout);
        let capabilities = AdapterCapabilities {
            structured_output: help_text.contains("--output-schema"),
            json_events: help_text.contains("--json"),
            ephemeral_sessions: help_text.contains("--ephemeral"),
            read_only_planning: help_text.contains("read-only"),
            workspace_write_execution: help_text.contains("workspace-write"),
            process_group_cancellation: true,
            orphan_reconciliation: true,
        };
        if help.termination != ProcessTermination::Exited
            || help.exit_code != Some(0)
            || !capabilities.structured_output
            || !capabilities.json_events
            || !capabilities.ephemeral_sessions
            || !capabilities.read_only_planning
            || !capabilities.workspace_write_execution
        {
            return Ok(AdapterAvailability::incompatible(
                self.kind(),
                version,
                capabilities,
                "Codex CLI lacks required non-interactive structured-output capabilities",
            ));
        }
        Ok(AdapterAvailability::available(
            self.kind(),
            version,
            capabilities,
        ))
    }

    fn propose(&mut self, context: &IterationContext) -> Result<AgentProposal, AgentAdapterError> {
        self.propose_streaming(context, Arc::new(NoopAgentEventSink))
    }

    fn propose_streaming(
        &mut self,
        context: &IterationContext,
        event_sink: Arc<dyn AgentEventSink>,
    ) -> Result<AgentProposal, AgentAdapterError> {
        let mirror = SanitizedMirror::create(&context.project_root)?;
        let prompt = planning_prompt(context, &mirror.excluded_paths);
        let invocation = self.run_codex(
            context,
            &mirror.workspace,
            &mirror.control,
            CodexPhase::Planning,
            &prompt,
            event_sink,
        )?;
        let mut proposal: AgentProposal =
            serde_json::from_str(&invocation.final_message).map_err(|error| {
                AgentAdapterError::Runtime(format!(
                    "Codex planning response did not match AgentProposal: {error}"
                ))
            })?;
        let planning_usage = invocation.summary();
        proposal.runtime_events = invocation.events;
        self.pending = Some(PendingExecution {
            mirror,
            proposal: proposal.clone(),
            planning_usage,
        });
        Ok(proposal)
    }

    fn execute(
        &mut self,
        context: &IterationContext,
        proposal: &AgentProposal,
        authorized_actions: &[ActionRequest],
    ) -> Result<IterationResult, AgentAdapterError> {
        self.execute_streaming(
            context,
            proposal,
            authorized_actions,
            Arc::new(NoopAgentEventSink),
        )
    }

    fn execute_streaming(
        &mut self,
        context: &IterationContext,
        proposal: &AgentProposal,
        authorized_actions: &[ActionRequest],
        event_sink: Arc<dyn AgentEventSink>,
    ) -> Result<IterationResult, AgentAdapterError> {
        let pending = self
            .pending
            .take()
            .ok_or(AgentAdapterError::MissingPendingProposal)?;
        if pending.proposal != *proposal {
            return Err(AgentAdapterError::Runtime(
                "execution proposal does not match the guarded planning result".to_string(),
            ));
        }
        pending
            .mirror
            .verify_source_unchanged(&context.project_root)?;
        let prompt = execution_prompt(context, proposal, authorized_actions);
        let invocation = self.run_codex(
            context,
            &pending.mirror.workspace,
            &pending.mirror.control,
            CodexPhase::Execution,
            &prompt,
            event_sink,
        )?;
        let report: ExecutionReport =
            serde_json::from_str(&invocation.final_message).map_err(|error| {
                AgentAdapterError::Runtime(format!(
                    "Codex execution response did not match the execution schema: {error}"
                ))
            })?;
        pending
            .mirror
            .verify_source_unchanged(&context.project_root)?;
        let after = WorkspaceDigest::capture(&pending.mirror.workspace)?;
        let changed_files = pending.mirror.baseline.changed_files(&after);
        validate_changed_files(&changed_files, authorized_actions)?;
        pending
            .mirror
            .apply_changes(&context.project_root, &changed_files)?;
        let status = if changed_files.is_empty() {
            IterationResultStatus::NoChange
        } else {
            IterationResultStatus::Changed
        };
        let total_input_tokens =
            pending.planning_usage.input_tokens + invocation.usage.input_tokens;
        let total_output_tokens =
            pending.planning_usage.output_tokens + invocation.usage.output_tokens;
        Ok(IterationResult {
            status,
            observed_state_hash: after.state_hash(),
            changed_files,
            summary: report.summary,
            change_summary: report.change_summary,
            completion_recommended: report.completion_recommended,
            output_bytes: pending.planning_usage.output_bytes + invocation.output_bytes,
            agent_turns: (pending.planning_usage.agent_turns + invocation.usage.agent_turns).max(1),
            wall_clock_seconds: pending.planning_usage.duration_seconds
                + invocation.duration_seconds,
            max_command_seconds: pending
                .planning_usage
                .max_command_seconds
                .max(invocation.max_command_seconds),
            events: invocation.events,
            metadata: json!({
                "adapter": "codex_cli",
                "exit_code": invocation.exit_code,
                "output_truncated": invocation.output_truncated,
                "input_tokens": total_input_tokens,
                "output_tokens": total_output_tokens,
                "excluded_sensitive_paths": pending.mirror.excluded_paths,
                "workspace_mode": "sanitized_isolated_mirror",
            }),
        })
    }

    fn cancel(
        &self,
        run_id: &crate::domain::ids::RunId,
    ) -> Result<AdapterCancelStatus, AgentAdapterError> {
        self.supervisor
            .cancel(run_id.as_str())
            .map(|status| match status {
                CancelStatus::CancellationRequested => AdapterCancelStatus::CancellationRequested,
                CancelStatus::NotRunning => AdapterCancelStatus::NotRunning,
            })
            .map_err(|error| AgentAdapterError::Runtime(error.to_string()))
    }
}

#[derive(Debug, Clone, Copy)]
enum CodexPhase {
    Planning,
    Execution,
}

impl CodexPhase {
    fn as_str(self) -> &'static str {
        match self {
            Self::Planning => "planning",
            Self::Execution => "execution",
        }
    }

    fn sandbox(self) -> &'static str {
        match self {
            Self::Planning => "read-only",
            Self::Execution => "workspace-write",
        }
    }

    fn schema(self) -> &'static str {
        match self {
            Self::Planning => PROPOSAL_SCHEMA,
            Self::Execution => EXECUTION_SCHEMA,
        }
    }

    fn timeout(self, config: &CodexCliConfig) -> Duration {
        match self {
            Self::Planning => config.planning_timeout,
            Self::Execution => config.execution_timeout,
        }
    }
}

struct PendingExecution {
    mirror: SanitizedMirror,
    proposal: AgentProposal,
    planning_usage: CodexInvocationSummary,
}

struct SanitizedMirror {
    _root: TempDir,
    workspace: PathBuf,
    control: PathBuf,
    baseline: WorkspaceDigest,
    source_baseline: WorkspaceDigest,
    excluded_paths: Vec<String>,
}

impl SanitizedMirror {
    fn create(project_root: &Path) -> Result<Self, AgentAdapterError> {
        let root = tempfile::Builder::new()
            .prefix("ai-loop-codex-")
            .tempdir()?;
        let workspace = root.path().join("workspace");
        let control = root.path().join("control");
        fs::create_dir(&workspace)?;
        fs::create_dir(&control)?;
        let mut excluded_paths = Vec::new();
        copy_sanitized_tree(project_root, project_root, &workspace, &mut excluded_paths)?;
        let baseline = WorkspaceDigest::capture(&workspace)?;
        let source_baseline = WorkspaceDigest::capture_filtered(project_root)?;
        Ok(Self {
            _root: root,
            workspace,
            control,
            baseline,
            source_baseline,
            excluded_paths,
        })
    }

    fn verify_source_unchanged(&self, project_root: &Path) -> Result<(), AgentAdapterError> {
        let current = WorkspaceDigest::capture_filtered(project_root)?;
        if current != self.source_baseline {
            return Err(AgentAdapterError::Runtime(
                "project changed after Codex planning; a fresh proposal is required".to_string(),
            ));
        }
        Ok(())
    }

    fn apply_changes(
        &self,
        project_root: &Path,
        changed_files: &[String],
    ) -> Result<(), AgentAdapterError> {
        let mut prepared = Vec::with_capacity(changed_files.len());
        for changed_file in changed_files {
            let source = self.workspace.join(changed_file);
            if !source.is_file() || fs::symlink_metadata(&source)?.file_type().is_symlink() {
                return Err(AgentAdapterError::Runtime(format!(
                    "Codex change '{changed_file}' is not a regular file update"
                )));
            }
            let destination = safe_destination(project_root, changed_file)?;
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent)?;
            }
            let temporary =
                tempfile::NamedTempFile::new_in(destination.parent().unwrap_or(project_root))?;
            fs::write(temporary.path(), fs::read(&source)?)?;
            fs::set_permissions(temporary.path(), fs::metadata(&source)?.permissions())?;
            prepared.push((changed_file, destination, temporary));
        }
        for (changed_file, destination, temporary) in prepared {
            temporary.persist(&destination).map_err(|error| {
                AgentAdapterError::Runtime(format!(
                    "failed to apply authorized Codex change '{changed_file}': {}",
                    error.error
                ))
            })?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WorkspaceDigest {
    files: BTreeMap<String, String>,
}

impl WorkspaceDigest {
    fn capture(root: &Path) -> Result<Self, AgentAdapterError> {
        let mut files = BTreeMap::new();
        collect_digest(root, root, &mut files, false)?;
        Ok(Self { files })
    }

    fn capture_filtered(root: &Path) -> Result<Self, AgentAdapterError> {
        let mut files = BTreeMap::new();
        collect_digest(root, root, &mut files, true)?;
        Ok(Self { files })
    }

    fn changed_files(&self, after: &Self) -> Vec<String> {
        self.files
            .keys()
            .chain(after.files.keys())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|path| self.files.get(*path) != after.files.get(*path))
            .cloned()
            .collect()
    }

    fn state_hash(&self) -> String {
        let mut hasher = Sha256::new();
        for (path, hash) in &self.files {
            hasher.update(path.as_bytes());
            hasher.update([0]);
            hasher.update(hash.as_bytes());
            hasher.update([0]);
        }
        format!("{:x}", hasher.finalize())
    }
}

#[derive(Debug, Deserialize)]
struct ExecutionReport {
    summary: String,
    change_summary: String,
    completion_recommended: bool,
}

#[derive(Debug, Default)]
struct CodexUsage {
    input_tokens: i64,
    output_tokens: i64,
    agent_turns: i64,
}

struct CodexInvocation {
    final_message: String,
    events: Vec<AgentEvent>,
    usage: CodexUsage,
    max_command_seconds: i64,
    output_bytes: i64,
    duration_seconds: i64,
    exit_code: Option<i32>,
    output_truncated: bool,
}

impl CodexInvocation {
    fn summary(&self) -> CodexInvocationSummary {
        CodexInvocationSummary {
            input_tokens: self.usage.input_tokens,
            output_tokens: self.usage.output_tokens,
            agent_turns: self.usage.agent_turns,
            max_command_seconds: self.max_command_seconds,
            output_bytes: self.output_bytes,
            duration_seconds: self.duration_seconds,
        }
    }
}

struct CodexInvocationSummary {
    input_tokens: i64,
    output_tokens: i64,
    agent_turns: i64,
    max_command_seconds: i64,
    output_bytes: i64,
    duration_seconds: i64,
}

struct ParsedEvents {
    events: Vec<AgentEvent>,
    usage: CodexUsage,
    max_command_seconds: i64,
}

fn codex_args(
    phase: CodexPhase,
    workspace: &Path,
    schema_path: &Path,
    output_path: &Path,
) -> Vec<OsString> {
    vec![
        "--strict-config".into(),
        "-c".into(),
        "shell_environment_policy.inherit=\"none\"".into(),
        "-c".into(),
        "sandbox_workspace_write.network_access=false".into(),
        "--ask-for-approval".into(),
        "never".into(),
        "exec".into(),
        "--ephemeral".into(),
        "--ignore-user-config".into(),
        "--ignore-rules".into(),
        "--disable".into(),
        "plugins".into(),
        "--disable".into(),
        "remote_plugin".into(),
        "--disable".into(),
        "apps".into(),
        "--sandbox".into(),
        phase.sandbox().into(),
        "--skip-git-repo-check".into(),
        "--json".into(),
        "--output-schema".into(),
        schema_path.as_os_str().to_owned(),
        "-o".into(),
        output_path.as_os_str().to_owned(),
        "-C".into(),
        workspace.as_os_str().to_owned(),
        "-".into(),
    ]
}

fn codex_environment() -> BTreeMap<String, String> {
    const ALLOWED: &[&str] = &[
        "PATH",
        "HOME",
        "CODEX_HOME",
        "OPENAI_API_KEY",
        "OPENAI_BASE_URL",
        "OPENAI_ORG_ID",
        "OPENAI_PROJECT_ID",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "HTTPS_PROXY",
        "HTTP_PROXY",
        "NO_PROXY",
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
    ];
    let mut environment = BTreeMap::new();
    for name in ALLOWED {
        if let Ok(value) = std::env::var(name) {
            environment.insert((*name).to_string(), value);
        }
    }
    environment.insert("NO_COLOR".to_string(), "1".to_string());
    environment.insert("TERM".to_string(), "dumb".to_string());
    environment
}

fn availability_environment() -> BTreeMap<String, String> {
    const ALLOWED: &[&str] = &["PATH", "LANG", "LC_ALL", "LC_CTYPE"];
    let mut environment = BTreeMap::new();
    for name in ALLOWED {
        if let Ok(value) = std::env::var(name) {
            environment.insert((*name).to_string(), value);
        }
    }
    environment.insert("NO_COLOR".to_string(), "1".to_string());
    environment.insert("TERM".to_string(), "dumb".to_string());
    environment
}

fn ensure_successful_process(
    phase: CodexPhase,
    output: &ProcessOutput,
) -> Result<(), AgentAdapterError> {
    match output.termination {
        ProcessTermination::TimedOut => {
            return Err(AgentAdapterError::Runtime(format!(
                "Codex {} timed out",
                phase.as_str()
            )))
        }
        ProcessTermination::Cancelled => {
            return Err(AgentAdapterError::Runtime(format!(
                "Codex {} was cancelled",
                phase.as_str()
            )))
        }
        ProcessTermination::Exited => {}
    }
    if output.output_truncated {
        return Err(AgentAdapterError::Runtime(format!(
            "Codex {} exceeded the configured output limit",
            phase.as_str()
        )));
    }
    if output.exit_code != Some(0) {
        return Err(AgentAdapterError::Runtime(format!(
            "Codex {} exited with status {:?}: {}",
            phase.as_str(),
            output.exit_code,
            redact_text(&bounded_text(&output.stderr, 2048))
        )));
    }
    Ok(())
}

fn parse_codex_events(output: &ProcessOutput) -> ParsedEvents {
    let mut parsed = ParsedEvents {
        events: Vec::new(),
        usage: CodexUsage::default(),
        max_command_seconds: 0,
    };
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if let Ok(value) = serde_json::from_str::<Value>(line) {
            if value.get("type").and_then(Value::as_str) == Some("turn.started") {
                parsed.usage.agent_turns += 1;
            }
            if let Some(usage) = value.get("usage") {
                parsed.usage.input_tokens = usage
                    .get("input_tokens")
                    .and_then(Value::as_i64)
                    .unwrap_or(parsed.usage.input_tokens);
                parsed.usage.output_tokens = usage
                    .get("output_tokens")
                    .and_then(Value::as_i64)
                    .unwrap_or(parsed.usage.output_tokens);
            }
            let duration_ms = value
                .pointer("/item/duration_ms")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            parsed.max_command_seconds = parsed.max_command_seconds.max((duration_ms + 999) / 1000);
            parsed.events.push(AgentEvent::new("codex_jsonl", value));
        } else if !line.trim().is_empty() {
            parsed.events.push(AgentEvent::new(
                "codex_stdout_unparsed",
                json!({ "text": line }),
            ));
        }
    }
    for line in String::from_utf8_lossy(&output.stderr).lines() {
        if !line.trim().is_empty() {
            parsed
                .events
                .push(AgentEvent::new("codex_stderr", json!({ "text": line })));
        }
    }
    parsed
}

fn process_line_event(stream: ProcessStream, line: &[u8]) -> Option<AgentEvent> {
    if line.is_empty() {
        return None;
    }
    let text = String::from_utf8_lossy(line);
    match stream {
        ProcessStream::Stdout => serde_json::from_str::<Value>(&text)
            .map(|value| AgentEvent::new("codex_jsonl", value))
            .ok()
            .or_else(|| {
                Some(AgentEvent::new(
                    "codex_stdout_unparsed",
                    json!({ "text": text }),
                ))
            }),
        ProcessStream::Stderr => Some(AgentEvent::new("codex_stderr", json!({ "text": text }))),
    }
}

fn planning_prompt(context: &IterationContext, excluded_paths: &[String]) -> String {
    format!(
        "You are the read-only planning phase of a bounded development loop.\n\
         Do not modify files, use network access, read secrets, change Source of Truth, or change the Loop Contract.\n\
         Inspect the sanitized workspace and return exactly one structured AgentProposal.\n\
         Task title: {}\nTask body: {}\nIteration: {}\n\
         Source snapshot: {} ({})\nPrevious failure class: {}\n\
         Confirmed contract JSON:\n{}\n\
         Files excluded from the sanitized workspace: {}\n\
         Request every action the later execution phase needs. Classify any boundary expansion as approval_required or forbidden.",
        context.task_title,
        context.task_body,
        context.sequence,
        context.source_snapshot_id,
        context.source_snapshot_hash,
        context.previous_failure_class.as_deref().unwrap_or("none"),
        serde_json::to_string_pretty(&context.contract).unwrap_or_else(|_| "{}".to_string()),
        if excluded_paths.is_empty() {
            "none".to_string()
        } else {
            excluded_paths.join(", ")
        }
    )
}

fn execution_prompt(
    context: &IterationContext,
    proposal: &AgentProposal,
    authorized_actions: &[ActionRequest],
) -> String {
    format!(
        "You are the execution phase of a bounded development loop operating in a sanitized isolated mirror.\n\
         Execute only the authorized actions below. Do not read secrets, use network access, alter .ai-dev authority files, delete files, commit, deploy, or expand scope.\n\
         The Workbench independently validates and applies file changes; your completion recommendation is not authoritative.\n\
         Task title: {}\nTask body: {}\nIteration: {}\n\
         Guarded proposal JSON:\n{}\n\
         Authorized actions JSON:\n{}\n\
         Return a concise structured execution report after the bounded work attempt.",
        context.task_title,
        context.task_body,
        context.sequence,
        serde_json::to_string_pretty(proposal).unwrap_or_else(|_| "{}".to_string()),
        serde_json::to_string_pretty(authorized_actions).unwrap_or_else(|_| "[]".to_string()),
    )
}

fn validate_changed_files(
    changed_files: &[String],
    authorized_actions: &[ActionRequest],
) -> Result<(), AgentAdapterError> {
    let targets = authorized_actions
        .iter()
        .filter(|action| {
            matches!(
                action.class,
                ActionClass::ModifyProjectFiles | ActionClass::RepairVerificationFailure
            )
        })
        .map(|action| action.target.replace('\\', "/"))
        .collect::<Vec<_>>();
    for changed_file in changed_files {
        if !targets
            .iter()
            .any(|target| path_target_covers(target, changed_file))
        {
            return Err(AgentAdapterError::Runtime(format!(
                "unauthorized isolated-workspace change '{changed_file}'"
            )));
        }
    }
    Ok(())
}

fn path_target_covers(target: &str, changed_file: &str) -> bool {
    target == changed_file
        || changed_file
            .strip_prefix(target.trim_end_matches('/'))
            .is_some_and(|suffix| suffix.starts_with('/'))
}

fn copy_sanitized_tree(
    project_root: &Path,
    source: &Path,
    workspace: &Path,
    excluded_paths: &mut Vec<String>,
) -> Result<(), AgentAdapterError> {
    let mut entries = fs::read_dir(source)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let relative = path.strip_prefix(project_root).map_err(|_| {
            AgentAdapterError::Runtime("project mirror path escaped the root".to_string())
        })?;
        let relative_text = relative_path(relative);
        if excluded_from_mirror(relative) || sensitive_path(relative) {
            excluded_paths.push(relative_text);
            continue;
        }
        let destination = workspace.join(relative);
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_type().is_dir() {
            fs::create_dir_all(&destination)?;
            copy_sanitized_tree(project_root, &path, workspace, excluded_paths)?;
        } else if metadata.file_type().is_symlink() {
            let resolved = match path.canonicalize() {
                Ok(resolved) if resolved.starts_with(project_root.canonicalize()?) => resolved,
                _ => {
                    excluded_paths.push(relative_text);
                    continue;
                }
            };
            let resolved_relative = resolved.strip_prefix(project_root).map_err(|_| {
                AgentAdapterError::Runtime("resolved mirror path escaped the root".to_string())
            })?;
            if sensitive_path(resolved_relative) || !resolved.is_file() {
                excluded_paths.push(relative_text);
                continue;
            }
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(resolved, destination)?;
        } else if metadata.file_type().is_file() {
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(path, destination)?;
        }
    }
    Ok(())
}

fn collect_digest(
    root: &Path,
    directory: &Path,
    files: &mut BTreeMap<String, String>,
    filtered: bool,
) -> Result<(), AgentAdapterError> {
    let mut entries = fs::read_dir(directory)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let relative = path.strip_prefix(root).map_err(|_| {
            AgentAdapterError::Runtime("workspace digest path escaped root".to_string())
        })?;
        if filtered && (excluded_from_mirror(relative) || sensitive_path(relative)) {
            continue;
        }
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_type().is_dir() {
            collect_digest(root, &path, files, filtered)?;
        } else if metadata.file_type().is_file() {
            files.insert(
                relative_path(relative),
                format!("{:x}", Sha256::digest(fs::read(path)?)),
            );
        } else if metadata.file_type().is_symlink() {
            files.insert(
                relative_path(relative),
                format!("symlink:{}", fs::read_link(path)?.to_string_lossy()),
            );
        }
    }
    Ok(())
}

fn excluded_from_mirror(path: &Path) -> bool {
    path.components().any(|component| {
        matches!(
            component.as_os_str().to_str(),
            Some(".git" | "target" | "node_modules" | "dist" | ".worktrees" | "worktrees")
        )
    })
}

fn sensitive_path(path: &Path) -> bool {
    path.components().any(|component| {
        let name = component.as_os_str().to_string_lossy().to_ascii_lowercase();
        name == ".env"
            || name.starts_with(".env.")
            || matches!(
                name.as_str(),
                ".aws" | ".docker" | ".gnupg" | ".kube" | ".ssh"
            )
            || matches!(
                name.as_str(),
                ".git-credentials"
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
}

fn safe_destination(project_root: &Path, relative: &str) -> Result<PathBuf, AgentAdapterError> {
    let path = Path::new(relative);
    if path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
        || sensitive_path(path)
    {
        return Err(AgentAdapterError::Runtime(format!(
            "unsafe Codex output path '{relative}'"
        )));
    }
    let destination = project_root.join(path);
    let mut ancestor = destination.as_path();
    while !ancestor.exists() {
        ancestor = ancestor.parent().unwrap_or(project_root);
    }
    if !ancestor
        .canonicalize()?
        .starts_with(project_root.canonicalize()?)
    {
        return Err(AgentAdapterError::Runtime(format!(
            "Codex output path '{relative}' resolves outside the project"
        )));
    }
    Ok(destination)
}

fn relative_path(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn bounded_text(bytes: &[u8], limit: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.chars().take(limit).collect()
}

fn lease_dir() -> PathBuf {
    std::env::temp_dir().join("ai-loop-workbench/codex-leases")
}

impl From<std::io::Error> for AgentAdapterError {
    fn from(error: std::io::Error) -> Self {
        Self::Runtime(error.to_string())
    }
}

impl From<super::process::ProcessError> for AgentAdapterError {
    fn from(error: super::process::ProcessError) -> Self {
        Self::Runtime(error.to_string())
    }
}
