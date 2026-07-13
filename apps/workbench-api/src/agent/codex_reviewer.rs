use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};

use super::adapter::{AgentEventSink, IterationResult, NoopAgentEventSink};
use super::codex_runtime::{codex_environment, create_sanitized_mirror, lease_dir};
use super::events::{redact_text, AgentEvent};
use super::process::{
    CancelStatus, ProcessOutput, ProcessSpec, ProcessStream, ProcessSupervisor, ProcessTermination,
};
use super::task_context::ReviewContext;
use crate::domain::acceptance::{ReviewerFinding, ReviewerFindingSeverity};
use crate::domain::ids::RunId;
use crate::orchestration::reviewer::{
    ChangeReviewer, ReviewError, ReviewerResult, ReviewerStatus, VerificationResult,
};

#[derive(Debug, Clone)]
pub struct CodexCliReviewerConfig {
    pub executable: PathBuf,
    pub timeout: Duration,
    pub max_output_bytes: usize,
}

impl Default for CodexCliReviewerConfig {
    fn default() -> Self {
        Self {
            executable: PathBuf::from("codex"),
            timeout: Duration::from_secs(300),
            max_output_bytes: 1024 * 1024,
        }
    }
}

#[derive(Clone)]
pub struct CodexCliReviewer {
    config: CodexCliReviewerConfig,
    supervisor: ProcessSupervisor,
}

impl CodexCliReviewer {
    pub fn new(config: CodexCliReviewerConfig) -> Self {
        Self::with_supervisor(config, ProcessSupervisor::new())
    }

    pub(crate) fn with_supervisor(
        config: CodexCliReviewerConfig,
        supervisor: ProcessSupervisor,
    ) -> Self {
        Self { config, supervisor }
    }

    fn review_inner(
        &self,
        context: &ReviewContext,
        result: &IterationResult,
        verification: &VerificationResult,
        event_sink: Arc<dyn AgentEventSink>,
    ) -> Result<ReviewerResult, ReviewError> {
        validate_contract_keys(
            &context.iteration.contract.success_criteria,
            "success criterion",
        )?;
        validate_contract_keys(
            &context.iteration.contract.evidence_required,
            "evidence requirement",
        )?;
        let mirror = create_sanitized_mirror(&context.iteration.project_root)
            .map_err(|error| ReviewError::Runtime(error.to_string()))?;
        if mirror.source_state_hash() != context.workspace_state_hash {
            return Err(ReviewError::Runtime(
                "workspace state changed before Checker review".to_string(),
            ));
        }
        let schema_path = mirror.control().join("checker.schema.json");
        let output_path = mirror.control().join("checker.final.json");
        fs::write(&schema_path, checker_schema(context)?)
            .map_err(|error| ReviewError::Runtime(error.to_string()))?;
        let changed_file_packet = changed_file_packet(mirror.workspace(), &result.changed_files)?;
        let prompt = checker_prompt(context, result, verification, &changed_file_packet)?;
        let spec = ProcessSpec::new(&self.config.executable, mirror.workspace())
            .with_args(codex_args(mirror.workspace(), &schema_path, &output_path))
            .with_stdin(prompt.into_bytes())
            .with_environment(codex_environment())
            .with_timeout(self.config.timeout)
            .with_max_output_bytes(self.config.max_output_bytes)
            .with_lease_dir(reviewer_lease_dir());
        let sink = event_sink.clone();
        let invocation = self.supervisor.run_streaming(
            context.iteration.run_id.as_str(),
            "checker",
            spec,
            move |stream, line| checker_line_event(stream, line, &sink),
        );

        let mirror_changes = mirror
            .changed_files_after()
            .map_err(|error| ReviewError::Runtime(error.to_string()))?;
        if !mirror_changes.is_empty() {
            return Err(ReviewError::Runtime(format!(
                "Checker read-only mirror changed during review: {}",
                mirror_changes.join(", ")
            )));
        }
        mirror
            .verify_source_unchanged(&context.iteration.project_root)
            .map_err(|error| ReviewError::Runtime(error.to_string()))?;

        let output = invocation.map_err(|error| ReviewError::Runtime(error.to_string()))?;
        ensure_successful_process(&output)?;
        let final_message = fs::read_to_string(&output_path).map_err(|error| {
            ReviewError::Runtime(format!(
                "Codex Checker did not produce a structured final message: {error}"
            ))
        })?;
        parse_reviewer_result(context, result, verification, &final_message)
    }
}

impl ChangeReviewer for CodexCliReviewer {
    fn review(
        &mut self,
        context: &ReviewContext,
        result: &IterationResult,
        verification: &VerificationResult,
    ) -> Result<ReviewerResult, ReviewError> {
        self.review_inner(context, result, verification, Arc::new(NoopAgentEventSink))
    }

    fn review_streaming(
        &mut self,
        context: &ReviewContext,
        result: &IterationResult,
        verification: &VerificationResult,
        event_sink: Arc<dyn AgentEventSink>,
    ) -> Result<ReviewerResult, ReviewError> {
        self.review_inner(context, result, verification, event_sink)
    }

    fn cancel(&self, run_id: &RunId) -> Result<(), ReviewError> {
        self.supervisor
            .cancel(run_id.as_str())
            .map(|status| match status {
                CancelStatus::CancellationRequested | CancelStatus::NotRunning => (),
            })
            .map_err(|error| ReviewError::Runtime(error.to_string()))
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawReviewerOutput {
    status: RawReviewerStatus,
    summary: String,
    findings: Vec<RawFinding>,
    criterion_results: Vec<RawCriterionResult>,
    evidence_results: Vec<RawEvidenceResult>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RawReviewerStatus {
    Approved,
    ChangesRequested,
    Blocked,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFinding {
    severity: ReviewerFindingSeverity,
    criterion: String,
    message: String,
    evidence_refs: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCriterionResult {
    criterion: String,
    satisfied: bool,
    evidence_refs: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEvidenceResult {
    requirement: String,
    satisfied: bool,
    evidence_refs: Vec<String>,
}

struct CoverageProjection {
    satisfied: BTreeMap<String, bool>,
    evidence_refs: BTreeMap<String, Vec<String>>,
}

fn parse_reviewer_result(
    context: &ReviewContext,
    result: &IterationResult,
    verification: &VerificationResult,
    final_message: &str,
) -> Result<ReviewerResult, ReviewError> {
    let raw: RawReviewerOutput = serde_json::from_str(final_message).map_err(|error| {
        ReviewError::Runtime(format!(
            "Codex Checker response did not match the strict review schema: {error}"
        ))
    })?;
    let verification_refs = verification_evidence_refs(&verification.evidence);
    let criterion_refs = result
        .changed_files
        .iter()
        .cloned()
        .chain(verification_refs.iter().cloned())
        .collect::<BTreeSet<_>>();
    let criterion_projection = validate_criterion_coverage(
        &context.iteration.contract.success_criteria,
        raw.criterion_results,
        &criterion_refs,
    )?;
    let evidence_projection = validate_evidence_coverage(
        &context.iteration.contract.evidence_required,
        raw.evidence_results,
        &verification_refs,
    )?;
    let finding_refs = result
        .changed_files
        .iter()
        .cloned()
        .chain(verification_refs.iter().cloned())
        .collect::<BTreeSet<_>>();
    let finding_details = raw
        .findings
        .into_iter()
        .map(|finding| {
            validate_evidence_refs(&finding.evidence_refs, &finding_refs)?;
            Ok(ReviewerFinding {
                severity: finding.severity,
                criterion: redact_text(&finding.criterion),
                message: redact_text(&finding.message),
                evidence_refs: finding
                    .evidence_refs
                    .into_iter()
                    .map(|reference| redact_text(&reference))
                    .collect(),
            })
        })
        .collect::<Result<Vec<_>, ReviewError>>()?;
    let status = match raw.status {
        RawReviewerStatus::Approved => ReviewerStatus::Approved,
        RawReviewerStatus::ChangesRequested => ReviewerStatus::ChangesRequested,
        RawReviewerStatus::Blocked => ReviewerStatus::Blocked,
    };
    if status == ReviewerStatus::Approved
        && (criterion_projection
            .satisfied
            .values()
            .any(|satisfied| !satisfied)
            || evidence_projection
                .satisfied
                .values()
                .any(|satisfied| !satisfied))
    {
        return Err(ReviewError::Runtime(
            "Codex Checker cannot approve with unsatisfied criteria or evidence requirements"
                .to_string(),
        ));
    }
    if status == ReviewerStatus::Approved
        && finding_details
            .iter()
            .any(|finding| finding.severity == ReviewerFindingSeverity::Blocking)
    {
        return Err(ReviewError::Runtime(
            "Codex Checker cannot approve with blocking findings".to_string(),
        ));
    }
    let findings = finding_details
        .iter()
        .map(|finding| finding.message.clone())
        .collect();
    Ok(ReviewerResult {
        status,
        findings,
        finding_details,
        summary: redact_text(&raw.summary),
        criterion_results: criterion_projection.satisfied,
        evidence_results: evidence_projection.satisfied,
        criterion_evidence_refs: criterion_projection.evidence_refs,
        evidence_evidence_refs: evidence_projection.evidence_refs,
    })
}

fn validate_criterion_coverage(
    expected: &[String],
    results: Vec<RawCriterionResult>,
    allowed_refs: &BTreeSet<String>,
) -> Result<CoverageProjection, ReviewError> {
    let expected_set = expected.iter().cloned().collect::<BTreeSet<_>>();
    let mut seen = BTreeSet::new();
    let mut projected = BTreeMap::new();
    let mut projected_refs = BTreeMap::new();
    for result in results {
        if !expected_set.contains(&result.criterion) {
            return Err(ReviewError::Runtime(format!(
                "Codex Checker returned unknown success criterion: {}",
                redact_text(&result.criterion)
            )));
        }
        if !seen.insert(result.criterion.clone()) {
            return Err(ReviewError::Runtime(format!(
                "Codex Checker returned duplicate success criterion: {}",
                redact_text(&result.criterion)
            )));
        }
        validate_evidence_refs(&result.evidence_refs, allowed_refs)?;
        projected_refs.insert(result.criterion.clone(), result.evidence_refs);
        projected.insert(result.criterion, result.satisfied);
    }
    if let Some(missing) = expected.iter().find(|criterion| !seen.contains(*criterion)) {
        return Err(ReviewError::Runtime(format!(
            "Codex Checker response is missing success criterion: {}",
            redact_text(missing)
        )));
    }
    Ok(CoverageProjection {
        satisfied: projected,
        evidence_refs: projected_refs,
    })
}

fn validate_evidence_coverage(
    expected: &[String],
    results: Vec<RawEvidenceResult>,
    allowed_refs: &BTreeSet<String>,
) -> Result<CoverageProjection, ReviewError> {
    let expected_set = expected.iter().cloned().collect::<BTreeSet<_>>();
    let mut seen = BTreeSet::new();
    let mut projected = BTreeMap::new();
    let mut projected_refs = BTreeMap::new();
    for result in results {
        if !expected_set.contains(&result.requirement) {
            return Err(ReviewError::Runtime(format!(
                "Codex Checker returned unknown evidence requirement: {}",
                redact_text(&result.requirement)
            )));
        }
        if !seen.insert(result.requirement.clone()) {
            return Err(ReviewError::Runtime(format!(
                "Codex Checker returned duplicate evidence requirement: {}",
                redact_text(&result.requirement)
            )));
        }
        validate_evidence_refs(&result.evidence_refs, allowed_refs)?;
        projected_refs.insert(result.requirement.clone(), result.evidence_refs);
        projected.insert(result.requirement, result.satisfied);
    }
    if let Some(missing) = expected
        .iter()
        .find(|requirement| !seen.contains(*requirement))
    {
        return Err(ReviewError::Runtime(format!(
            "Codex Checker response is missing evidence requirement: {}",
            redact_text(missing)
        )));
    }
    Ok(CoverageProjection {
        satisfied: projected,
        evidence_refs: projected_refs,
    })
}

fn validate_evidence_refs(
    references: &[String],
    allowed: &BTreeSet<String>,
) -> Result<(), ReviewError> {
    if references.is_empty() {
        return Err(ReviewError::Runtime(
            "Codex Checker result requires at least one evidence reference".to_string(),
        ));
    }
    if let Some(reference) = references
        .iter()
        .find(|reference| !allowed.contains(*reference))
    {
        return Err(ReviewError::Runtime(format!(
            "Codex Checker returned unknown evidence reference: {}",
            redact_text(reference)
        )));
    }
    Ok(())
}

fn validate_contract_keys(keys: &[String], kind: &str) -> Result<(), ReviewError> {
    let mut seen = BTreeSet::new();
    for key in keys {
        if !seen.insert(key) {
            return Err(ReviewError::Runtime(format!(
                "confirmed contract contains duplicate {kind}: {}",
                redact_text(key)
            )));
        }
    }
    Ok(())
}

fn checker_schema(context: &ReviewContext) -> Result<Vec<u8>, ReviewError> {
    serde_json::to_vec_pretty(&json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "type": "object",
        "additionalProperties": false,
        "required": ["status", "summary", "findings", "criterion_results", "evidence_results"],
        "properties": {
            "status": { "type": "string", "enum": ["approved", "changes_requested", "blocked"] },
            "summary": { "type": "string" },
            "findings": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["severity", "criterion", "message", "evidence_refs"],
                    "properties": {
                        "severity": { "type": "string", "enum": ["blocking", "warning"] },
                        "criterion": { "type": "string" },
                        "message": { "type": "string" },
                        "evidence_refs": { "type": "array", "items": { "type": "string" } }
                    }
                }
            },
            "criterion_results": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["criterion", "satisfied", "evidence_refs"],
                    "properties": {
                        "criterion": {
                            "type": "string",
                            "enum": context.iteration.contract.success_criteria
                        },
                        "satisfied": { "type": "boolean" },
                        "evidence_refs": { "type": "array", "items": { "type": "string" } }
                    }
                }
            },
            "evidence_results": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["requirement", "satisfied", "evidence_refs"],
                    "properties": {
                        "requirement": {
                            "type": "string",
                            "enum": context.iteration.contract.evidence_required
                        },
                        "satisfied": { "type": "boolean" },
                        "evidence_refs": { "type": "array", "items": { "type": "string" } }
                    }
                }
            }
        }
    }))
    .map_err(|error| ReviewError::Runtime(error.to_string()))
}

fn checker_prompt(
    context: &ReviewContext,
    result: &IterationResult,
    verification: &VerificationResult,
    changed_file_packet: &str,
) -> Result<String, ReviewError> {
    let source_of_truth = serde_json::to_string_pretty(&context.source_of_truth)
        .map_err(|error| ReviewError::Runtime(error.to_string()))?;
    let contract = serde_json::to_string_pretty(&context.iteration.contract)
        .map_err(|error| ReviewError::Runtime(error.to_string()))?;
    let changed_files = serde_json::to_string_pretty(&result.changed_files)
        .map_err(|error| ReviewError::Runtime(error.to_string()))?;
    let verification = serde_json::to_string_pretty(verification)
        .map_err(|error| ReviewError::Runtime(error.to_string()))?;
    let findings = serde_json::to_string_pretty(&context.prior_unresolved_findings)
        .map_err(|error| ReviewError::Runtime(error.to_string()))?;
    Ok(format!(
        "You are an independent read-only Checker for a bounded development loop.\n\
         Inspect only the sanitized mirror with mediated read-only file inspection.\n\
         Do not run project tests, builds, installs, or other project commands.\n\
         Do not write files, use destructive operations, read secrets, or use network tools.\n\
         Return exactly one structured review result. Cover every confirmed success criterion and evidence requirement exactly once using the exact strings below.\n\
         Task title: {}\nTask body: {}\nIteration: {}\n\
         Frozen Source of Truth snapshot: {} ({})\n\
         Frozen task-context hash: {}\n\
         Frozen Source of Truth documents JSON:\n{}\n\
         Confirmed Task Loop Contract JSON:\n{}\n\
         Actual changed files JSON:\n{}\n\
         Backend-mediated changed-file content packet:\n{}\n\
         Current iteration state hash: {}\n\
         Deterministic verification result and evidence JSON:\n{}\n\
         Prior unresolved Checker findings JSON:\n{}",
        context.iteration.task_title,
        context.iteration.task_body,
        context.iteration.sequence,
        context.iteration.source_snapshot_id,
        context.iteration.source_snapshot_hash,
        context.iteration.task_context_hash,
        source_of_truth,
        contract,
        changed_files,
        changed_file_packet,
        result.observed_state_hash,
        verification,
        findings,
    ))
}

fn changed_file_packet(workspace: &Path, changed_files: &[String]) -> Result<String, ReviewError> {
    const MAX_PACKET_BYTES: usize = 256 * 1024;
    let canonical_workspace = workspace
        .canonicalize()
        .map_err(|error| ReviewError::Runtime(error.to_string()))?;
    let mut packet = String::new();
    for relative in changed_files {
        let relative_path = Path::new(relative);
        if relative_path.is_absolute()
            || relative_path
                .components()
                .any(|component| !matches!(component, std::path::Component::Normal(_)))
        {
            return Err(ReviewError::Runtime(format!(
                "Checker changed-file packet rejected unsafe path: {}",
                redact_text(relative)
            )));
        }
        let path = workspace.join(relative_path);
        packet.push_str("\n--- FILE: ");
        packet.push_str(relative);
        packet.push_str(" ---\n");
        if !path.exists() {
            packet.push_str("[deleted or unavailable]\n");
            continue;
        }
        let canonical = path
            .canonicalize()
            .map_err(|error| ReviewError::Runtime(error.to_string()))?;
        if !canonical.starts_with(&canonical_workspace) || !canonical.is_file() {
            return Err(ReviewError::Runtime(format!(
                "Checker changed-file packet escaped the mirror: {}",
                redact_text(relative)
            )));
        }
        let bytes =
            fs::read(&canonical).map_err(|error| ReviewError::Runtime(error.to_string()))?;
        let text = String::from_utf8(bytes).map_err(|_| {
            ReviewError::Runtime(format!(
                "Checker cannot review non-UTF-8 changed file: {}",
                redact_text(relative)
            ))
        })?;
        packet.push_str(&text);
        if !text.ends_with('\n') {
            packet.push('\n');
        }
        if packet.len() > MAX_PACKET_BYTES {
            return Err(ReviewError::Runtime(
                "Checker changed-file review packet exceeded the configured input limit"
                    .to_string(),
            ));
        }
    }
    Ok(packet)
}

fn verification_evidence_refs(evidence: &Value) -> BTreeSet<String> {
    let mut references = BTreeSet::new();
    collect_verification_evidence_refs(evidence, None, &mut references);
    references
}

fn collect_verification_evidence_refs(
    value: &Value,
    key: Option<&str>,
    references: &mut BTreeSet<String>,
) {
    match value {
        Value::Object(values) => {
            for (key, value) in values {
                collect_verification_evidence_refs(value, Some(key), references);
            }
        }
        Value::Array(values) => {
            for value in values {
                collect_verification_evidence_refs(value, key, references);
            }
        }
        Value::String(value)
            if key.is_some_and(|key| {
                key == "id"
                    || key.ends_with("_id")
                    || key == "artifact_path"
                    || key == "evidence"
                    || key == "test_output"
                    || key == "browser_check"
            }) =>
        {
            references.insert(value.clone());
        }
        _ => {}
    }
}

fn codex_args(workspace: &Path, schema_path: &Path, output_path: &Path) -> Vec<OsString> {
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
        "--sandbox".into(),
        "read-only".into(),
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

fn reviewer_lease_dir() -> PathBuf {
    lease_dir("reviewer")
}

fn checker_line_event(
    stream: ProcessStream,
    line: &[u8],
    event_sink: &Arc<dyn AgentEventSink>,
) -> Result<(), String> {
    if line.is_empty() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(line);
    let event = match stream {
        ProcessStream::Stdout => match serde_json::from_str::<Value>(&text) {
            Ok(value) => {
                inspect_checker_event(&value)?;
                AgentEvent::new("checker_jsonl", value)
            }
            Err(_) => {
                return Err(
                    "Checker emitted non-JSON stdout while JSON mode was required".to_string(),
                )
            }
        },
        ProcessStream::Stderr => AgentEvent::new("checker_stderr", json!({ "text": text })),
    };
    event_sink.emit(event).map_err(|error| error.to_string())
}

fn inspect_checker_event(value: &Value) -> Result<(), String> {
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
        return Err("Checker event reported a model network tool".to_string());
    }
    if item_type == "tool_call" || item_type == "function_call" || item_type.ends_with("_tool_call")
    {
        return Err("Checker event reported an external tool".to_string());
    }
    if matches!(
        item_type.as_str(),
        "file_change" | "file_write" | "patch" | "apply_patch"
    ) {
        return Err("Checker event reported a write or destructive operation".to_string());
    }
    if item_type.contains("command") {
        return Err("Checker event reported a disabled command tool".to_string());
    }
    Ok(())
}

fn ensure_successful_process(output: &ProcessOutput) -> Result<(), ReviewError> {
    match output.termination {
        ProcessTermination::TimedOut => {
            return Err(ReviewError::Runtime("Codex Checker timed out".to_string()))
        }
        ProcessTermination::Cancelled => {
            return Err(ReviewError::Runtime(
                "Codex Checker was cancelled".to_string(),
            ))
        }
        ProcessTermination::Exited => {}
    }
    if output.output_truncated {
        return Err(ReviewError::Runtime(
            "Codex Checker exceeded the configured output limit".to_string(),
        ));
    }
    if output.exit_code != Some(0) {
        return Err(ReviewError::Runtime(format!(
            "Codex Checker exited with status {:?}: {}",
            output.exit_code,
            redact_text(&bounded_text(&output.stderr, 2048))
        )));
    }
    Ok(())
}

fn bounded_text(bytes: &[u8], limit: usize) -> String {
    String::from_utf8_lossy(&bytes[..bytes.len().min(limit)]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::reviewer_lease_dir;

    #[test]
    fn reviewer_process_uses_the_reviewer_role_lease_directory() {
        assert!(reviewer_lease_dir().ends_with("codex-leases/reviewer"));
    }
}
