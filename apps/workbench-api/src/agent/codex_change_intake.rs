use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{json, Value};

use super::change_intake_advisor::{
    ChangeIntakeAdvisor, ChangeIntakeAdvisorError, ChangeIntakeAdvisorInput,
    ChangeIntakeAdvisorOutput,
};
use super::codex_runtime::{codex_environment_with_runtime_home, lease_dir};
use super::events::redact_text;
use super::process::{
    CancelStatus, ProcessError, ProcessOutput, ProcessSpec, ProcessStream, ProcessSupervisor,
    ProcessTermination,
};

#[derive(Debug, Clone)]
pub struct CodexCliChangeIntakeAdvisorConfig {
    pub executable: PathBuf,
    pub timeout: Duration,
    pub max_output_bytes: usize,
}

impl Default for CodexCliChangeIntakeAdvisorConfig {
    fn default() -> Self {
        Self {
            executable: PathBuf::from("codex"),
            timeout: Duration::from_secs(300),
            max_output_bytes: 1024 * 1024,
        }
    }
}

#[derive(Clone)]
pub struct CodexCliChangeIntakeAdvisor {
    config: CodexCliChangeIntakeAdvisorConfig,
    supervisor: ProcessSupervisor,
}

impl CodexCliChangeIntakeAdvisor {
    pub fn new(config: CodexCliChangeIntakeAdvisorConfig) -> Self {
        Self {
            config,
            supervisor: ProcessSupervisor::new(),
        }
    }

    pub fn cancel(&self, session_id: &str) -> Result<(), ChangeIntakeAdvisorError> {
        self.supervisor
            .cancel(session_id)
            .map(|status| match status {
                CancelStatus::CancellationRequested | CancelStatus::NotRunning => (),
            })
            .map_err(|error| ChangeIntakeAdvisorError::Runtime(error.to_string()))
    }

    pub fn clear_cancellation(&self, session_id: &str) -> Result<(), ChangeIntakeAdvisorError> {
        self.supervisor
            .clear_cancellation(session_id)
            .map_err(|error| ChangeIntakeAdvisorError::Runtime(error.to_string()))
    }
}

impl ChangeIntakeAdvisor for CodexCliChangeIntakeAdvisor {
    fn analyze(
        &self,
        input: ChangeIntakeAdvisorInput,
    ) -> Result<ChangeIntakeAdvisorOutput, ChangeIntakeAdvisorError> {
        let control_packet = input.sanitized_control_packet()?;
        let control = tempfile::Builder::new()
            .prefix("ai-loop-change-intake-advisor-")
            .tempdir()?;
        let schema_path = control.path().join("advisor.schema.json");
        let output_path = control.path().join("advisor.final.json");
        fs::write(&schema_path, advisor_schema())?;
        let prompt = advisor_prompt(&control_packet);
        let spec = ProcessSpec::new(&self.config.executable, control.path())
            .with_args(codex_args(&schema_path, &output_path))
            .with_stdin(prompt.into_bytes())
            .with_environment(codex_environment_with_runtime_home(Some(control.path())))
            .with_timeout(self.config.timeout)
            .with_max_output_bytes(self.config.max_output_bytes)
            .with_lease_dir(lease_dir("change-intake-advisor"));
        let output = self
            .supervisor
            .run_streaming(
                &input.session_id,
                "change-intake-advisor",
                spec,
                advisor_line_event,
            )
            .map_err(map_process_error)?;
        ensure_successful_process(&output)?;
        let output_metadata = fs::symlink_metadata(&output_path).map_err(|error| {
            ChangeIntakeAdvisorError::Runtime(format!(
                "Codex Change Intake advisor did not produce a structured final message: {error}"
            ))
        })?;
        if !output_metadata.file_type().is_file() || output_metadata.file_type().is_symlink() {
            return Err(ChangeIntakeAdvisorError::Runtime(
                "Codex Change Intake advisor final message was not a regular control file"
                    .to_string(),
            ));
        }
        if output_metadata.len() > self.config.max_output_bytes as u64 {
            return Err(ChangeIntakeAdvisorError::Runtime(
                "Codex Change Intake advisor exceeded the configured output limit".to_string(),
            ));
        }
        let final_bytes = fs::read(&output_path).map_err(|error| {
            ChangeIntakeAdvisorError::Runtime(format!(
                "Codex Change Intake advisor did not produce a structured final message: {error}"
            ))
        })?;
        if final_bytes.len() > self.config.max_output_bytes {
            return Err(ChangeIntakeAdvisorError::Runtime(
                "Codex Change Intake advisor exceeded the configured output limit".to_string(),
            ));
        }
        let final_message = String::from_utf8(final_bytes).map_err(|_| {
            ChangeIntakeAdvisorError::InvalidOutput(
                "Codex response was not valid UTF-8 JSON".to_string(),
            )
        })?;
        let result: ChangeIntakeAdvisorOutput =
            serde_json::from_str(&final_message).map_err(|error| {
                ChangeIntakeAdvisorError::InvalidOutput(format!(
                    "Codex response did not match the strict advisor schema: {error}"
                ))
            })?;
        result.validate_for(&input)?;
        Ok(result)
    }
}

fn map_process_error(error: ProcessError) -> ChangeIntakeAdvisorError {
    match error {
        ProcessError::OutputCallback(message)
            if message.contains("network tool")
                || message.contains("external tool")
                || message.contains("command tool")
                || message.contains("write operation") =>
        {
            ChangeIntakeAdvisorError::PolicyViolation(message)
        }
        error => ChangeIntakeAdvisorError::Runtime(error.to_string()),
    }
}

fn advisor_prompt(control_packet: &[u8]) -> String {
    format!(
        "You are a read-only Change Intake advisor for a bounded local development workbench.\n\
         Analyze only the supplied sanitized control packet. Do not inspect a project workspace.\n\
         Do not run commands, call tools, use web or network tools, write files, read secrets, or make user decisions.\n\
         Return exactly one JSON object matching the provided schema.\n\
         Return all user-facing fields in Chinese. Machine identifiers, hashes and enum values remain unchanged.\n\
         Cover all six impact domains and all four route blueprints. Never use references or shorthand in place of expanded blueprints.\n\
         Sanitized control packet JSON:\n{}",
        String::from_utf8_lossy(control_packet)
    )
}

fn advisor_schema() -> Vec<u8> {
    serde_json::to_vec_pretty(&json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "type": "object",
        "additionalProperties": false,
        "required": ["context_hash", "summary", "recommended_route", "rationale", "impact", "preserved_items", "changed_items", "route_blueprints", "missing_questions"],
        "properties": {
            "context_hash": {"type": "string", "pattern": "^[0-9a-fA-F]{64}$"},
            "summary": {"type": "string", "minLength": 1},
            "recommended_route": {"type": "string", "enum": ["implementation_correction", "current_demand_change", "backlog", "new_demand"]},
            "rationale": {"type": "string", "minLength": 1},
            "impact": impact_schema(),
            "preserved_items": chinese_string_array_schema(),
            "changed_items": chinese_string_array_schema(),
            "route_blueprints": route_blueprints_schema(),
            "missing_questions": {"type": "array", "items": {"type": "string", "minLength": 1}}
        }
    }))
    .expect("static Change Intake advisor schema should serialize")
}

fn impact_schema() -> Value {
    let assessment = || {
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["classification", "reason"],
            "properties": {
                "classification": {"type": "string", "enum": ["preserved", "implementation_gap", "material_change", "not_applicable_with_reason"]},
                "reason": {"type": "string", "minLength": 1}
            }
        })
    };
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["requirements", "architecture", "ui", "testing", "permissions", "decision_boundary"],
        "properties": {
            "requirements": assessment(),
            "architecture": assessment(),
            "ui": assessment(),
            "testing": assessment(),
            "permissions": assessment(),
            "decision_boundary": assessment()
        }
    })
}

fn route_blueprints_schema() -> Value {
    let route_envelope = |properties: Value, required: Vec<&str>| {
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": required,
            "properties": properties
        })
    };
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["implementation_correction", "current_demand_change", "backlog", "new_demand"],
        "properties": {
            "implementation_correction": route_envelope(json!({
                "available": {"type": "boolean"},
                "unavailable_reason": nullable_string_schema(),
                "blueprint": nullable_schema(correction_blueprint_schema())
            }), vec!["available", "unavailable_reason", "blueprint"]),
            "current_demand_change": route_envelope(json!({
                "available": {"type": "boolean"},
                "unavailable_reason": nullable_string_schema(),
                "domain_plan": nullable_schema(domain_plan_schema())
            }), vec!["available", "unavailable_reason", "domain_plan"]),
            "backlog": deferred_route_schema(),
            "new_demand": deferred_route_schema()
        }
    })
}

fn deferred_route_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["available", "unavailable_reason", "draft_demand", "requires_correction_blueprint"],
        "properties": {
            "available": {"type": "boolean"},
            "unavailable_reason": nullable_string_schema(),
            "draft_demand": nullable_schema(json!({
                "type": "object",
                "additionalProperties": false,
                "required": ["title", "raw_text"],
                "properties": {
                    "title": {"type": "string", "minLength": 1},
                    "raw_text": {"type": "string", "minLength": 1}
                }
            })),
            "requires_correction_blueprint": nullable_schema(correction_blueprint_schema())
        }
    })
}

fn correction_blueprint_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["replacement_story", "replacement_task", "contract_scope"],
        "properties": {
            "replacement_story": {
                "type": "object", "additionalProperties": false,
                "required": ["title", "body", "acceptance_criteria"],
                "properties": {"title": string_schema(), "body": string_schema(), "acceptance_criteria": chinese_string_array_schema()}
            },
            "replacement_task": {
                "type": "object", "additionalProperties": false,
                "required": ["title", "body", "goal", "verification_commands"],
                "properties": {"title": string_schema(), "body": string_schema(), "goal": string_schema(), "verification_commands": chinese_string_array_schema()}
            },
            "contract_scope": {
                "type": "object", "additionalProperties": false,
                "required": ["allowed_actions", "forbidden_actions", "human_decision_points"],
                "properties": {"allowed_actions": chinese_string_array_schema(), "forbidden_actions": chinese_string_array_schema(), "human_decision_points": chinese_string_array_schema()}
            }
        }
    })
}

fn domain_plan_schema() -> Value {
    let entry = || {
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["mode", "source_status", "inherit_reason", "draft_delta"],
            "properties": {
                "mode": {"type": "string", "enum": ["inherit", "reopen"]},
                "source_status": {"type": "string", "enum": ["confirmed", "not_applicable_with_reason"]},
                "inherit_reason": nullable_string_schema(),
                "draft_delta": nullable_string_schema()
            }
        })
    };
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["product_intent", "scope", "user_flows", "functional_requirements", "architecture", "ui_ux", "testing", "security_permissions", "execution_boundary", "delivery_plan", "risks_assumptions"],
        "properties": {
            "product_intent": entry(), "scope": entry(), "user_flows": entry(),
            "functional_requirements": entry(), "architecture": entry(), "ui_ux": entry(),
            "testing": entry(), "security_permissions": entry(), "execution_boundary": entry(),
            "delivery_plan": entry(), "risks_assumptions": entry()
        }
    })
}

fn nullable_schema(value: Value) -> Value {
    json!({"anyOf": [value, {"type": "null"}]})
}

fn nullable_string_schema() -> Value {
    json!({"type": ["string", "null"]})
}

fn string_schema() -> Value {
    json!({"type": "string", "minLength": 1})
}

fn chinese_string_array_schema() -> Value {
    json!({"type": "array", "minItems": 1, "items": string_schema()})
}

fn codex_args(schema_path: &std::path::Path, output_path: &std::path::Path) -> Vec<OsString> {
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
        "--disable".into(),
        "shell_tool".into(),
        "--disable".into(),
        "unified_exec".into(),
        "--disable".into(),
        "code_mode_host".into(),
        "--disable".into(),
        "browser_use".into(),
        "--disable".into(),
        "browser_use_external".into(),
        "--disable".into(),
        "computer_use".into(),
        "--disable".into(),
        "image_generation".into(),
        "--disable".into(),
        "workspace_dependencies".into(),
        "--disable".into(),
        "multi_agent".into(),
        "--disable".into(),
        "enable_fanout".into(),
        "--disable".into(),
        "tool_suggest".into(),
        "--disable".into(),
        "hooks".into(),
        "--disable".into(),
        "request_permissions_tool".into(),
        "--disable".into(),
        "in_app_browser".into(),
        "--disable".into(),
        "standalone_web_search".into(),
        "--sandbox".into(),
        "read-only".into(),
        "--skip-git-repo-check".into(),
        "--json".into(),
        "--output-schema".into(),
        schema_path.as_os_str().to_owned(),
        "-o".into(),
        output_path.as_os_str().to_owned(),
        "-C".into(),
        schema_path
            .parent()
            .expect("schema parent")
            .as_os_str()
            .to_owned(),
        "-".into(),
    ]
}

fn advisor_line_event(stream: ProcessStream, line: &[u8]) -> Result<(), String> {
    if line.is_empty() {
        return Ok(());
    }
    match stream {
        ProcessStream::Stderr => Ok(()),
        ProcessStream::Stdout => {
            let value: Value = serde_json::from_slice(line).map_err(|_| {
                "Change Intake advisor emitted non-JSON stdout while JSON mode was required"
                    .to_string()
            })?;
            inspect_advisor_event(&value)
        }
    }
}

fn inspect_advisor_event(value: &Value) -> Result<(), String> {
    let item_type = value
        .pointer("/item/type")
        .and_then(Value::as_str)
        .or_else(|| value.get("type").and_then(Value::as_str))
        .unwrap_or_default()
        .to_ascii_lowercase();
    if matches!(
        item_type.as_str(),
        "web_search"
            | "web_fetch"
            | "http_request"
            | "browser"
            | "network_request"
            | "remote_tool_call"
    ) {
        return Err("Change Intake advisor event reported a model network tool".to_string());
    }
    if item_type == "tool_call"
        || item_type == "function_call"
        || item_type.ends_with("_tool_call")
        || item_type.contains("tool")
        || item_type.contains("computer")
        || item_type.contains("browser")
        || item_type.contains("image_generation")
        || item_type.contains("shell")
    {
        return Err("Change Intake advisor event reported an external tool".to_string());
    }
    if matches!(
        item_type.as_str(),
        "file_change" | "file_write" | "patch" | "apply_patch"
    ) {
        return Err("Change Intake advisor event reported a write operation".to_string());
    }
    if item_type.contains("command") {
        return Err("Change Intake advisor event reported a disabled command tool".to_string());
    }
    Ok(())
}

fn ensure_successful_process(output: &ProcessOutput) -> Result<(), ChangeIntakeAdvisorError> {
    match output.termination {
        ProcessTermination::TimedOut => {
            return Err(ChangeIntakeAdvisorError::Runtime(
                "Codex Change Intake advisor timed out".to_string(),
            ))
        }
        ProcessTermination::Cancelled => {
            return Err(ChangeIntakeAdvisorError::Runtime(
                "Codex Change Intake advisor was cancelled".to_string(),
            ))
        }
        ProcessTermination::Exited => {}
    }
    if output.output_truncated {
        return Err(ChangeIntakeAdvisorError::Runtime(
            "Codex Change Intake advisor exceeded the configured output limit".to_string(),
        ));
    }
    if output.exit_code != Some(0) {
        return Err(ChangeIntakeAdvisorError::Runtime(format!(
            "Codex Change Intake advisor exited with status {:?}: {}",
            output.exit_code,
            redact_text(&bounded_text(&output.stderr, 2048))
        )));
    }
    Ok(())
}

fn bounded_text(bytes: &[u8], limit: usize) -> String {
    String::from_utf8_lossy(&bytes[..bytes.len().min(limit)]).into_owned()
}
