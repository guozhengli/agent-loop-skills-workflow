use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::json;

use crate::agent::adapter::IterationResult;
use crate::agent::events::redact_text;
use crate::agent::process::{ProcessOutput, ProcessSpec, ProcessSupervisor, ProcessTermination};
use crate::agent::task_context::VerificationContext;
use crate::db::{Database, DbError};
use crate::domain::ids::RunId;
use crate::orchestration::reviewer::{
    ReviewError, VerificationResult, VerificationRunner, VerificationStatus,
};

use super::browser::{
    BrowserVerificationPlaceholder, BrowserVerificationResult, BrowserVerificationStatus,
};
use super::evidence_writer::{
    CommandEvidence, CommandVerificationStatus, EvidenceItemRecord, EvidenceWriter,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationCommand {
    program: String,
    args: Vec<String>,
}

impl VerificationCommand {
    pub fn parse(command: &str) -> Result<Self, ReviewError> {
        let parts = command.split_whitespace().collect::<Vec<_>>();
        if !is_registered_parts(&parts) {
            return Err(ReviewError::Runtime(format!(
                "verification command is not in the structured registry: {command}"
            )));
        }
        let parsed = Self {
            program: parts[0].to_string(),
            args: parts[1..].iter().map(|part| (*part).to_string()).collect(),
        };
        if parsed.display() != command {
            return Err(ReviewError::Runtime(format!(
                "verification command must use its canonical structured form: {command}"
            )));
        }
        Ok(parsed)
    }

    pub fn is_registered(command: &str) -> bool {
        Self::parse(command).is_ok()
    }

    pub fn program(&self) -> &str {
        &self.program
    }

    pub fn args(&self) -> &[String] {
        &self.args
    }

    pub fn display(&self) -> String {
        std::iter::once(self.program.as_str())
            .chain(self.args.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn is_registered_parts(parts: &[&str]) -> bool {
    matches!(
        parts,
        ["cargo", "test"]
            | ["cargo", "check"]
            | ["cargo", "clippy"]
            | ["npm", "test"]
            | ["npm", "run", "build"]
            | ["pnpm", "test"]
            | ["pnpm", "build"]
            | ["yarn", "test"]
            | ["yarn", "build"]
            | ["bun", "test"]
            | ["bun", "run", "test"]
            | ["bun", "run", "build"]
            | ["pytest"]
            | ["go", "test", "./..."]
            | ["swift", "test"]
            | ["./gradlew", "test"]
            | ["mvn", "test"]
            | ["make", "test"]
    )
}

pub fn infer_verification_commands(project_root: &std::path::Path) -> Vec<String> {
    if project_root.join("Cargo.toml").is_file() {
        return vec!["cargo test".to_string()];
    }
    if let Some(scripts) = package_scripts(project_root) {
        let manager = if project_root.join("pnpm-lock.yaml").is_file() {
            "pnpm"
        } else if project_root.join("yarn.lock").is_file() {
            "yarn"
        } else if project_root.join("bun.lock").is_file()
            || project_root.join("bun.lockb").is_file()
        {
            "bun"
        } else {
            "npm"
        };
        let mut commands = Vec::new();
        if scripts.contains("test") {
            commands.push(if manager == "bun" {
                "bun run test".to_string()
            } else {
                format!("{manager} test")
            });
        }
        if scripts.contains("build") {
            commands.push(if manager == "npm" {
                "npm run build".to_string()
            } else if manager == "bun" {
                "bun run build".to_string()
            } else {
                format!("{manager} build")
            });
        }
        return commands;
    }
    if project_root.join("pytest.ini").is_file()
        || project_root.join("conftest.py").is_file()
        || directory_has_test_entry(project_root)
    {
        return vec!["pytest".to_string()];
    }
    if project_root.join("go.mod").is_file() {
        return vec!["go test ./...".to_string()];
    }
    if project_root.join("Package.swift").is_file() {
        return vec!["swift test".to_string()];
    }
    if project_root.join("gradlew").is_file() {
        return vec!["./gradlew test".to_string()];
    }
    if project_root.join("pom.xml").is_file() {
        return vec!["mvn test".to_string()];
    }
    if makefile_has_test_target(project_root) {
        return vec!["make test".to_string()];
    }
    Vec::new()
}

fn directory_has_test_entry(project_root: &std::path::Path) -> bool {
    ["tests", "test"].iter().any(|name| {
        let path = project_root.join(name);
        path.is_dir() || path.with_extension("py").is_file()
    })
}

fn makefile_has_test_target(project_root: &std::path::Path) -> bool {
    ["Makefile", "makefile"].iter().any(|name| {
        fs::read_to_string(project_root.join(name))
            .ok()
            .is_some_and(|contents| {
                contents.lines().any(|line| {
                    line.split_once(':').is_some_and(|(target, _)| {
                        target.split_whitespace().any(|name| name == "test")
                    })
                })
            })
    })
}

fn package_scripts(project_root: &std::path::Path) -> Option<std::collections::BTreeSet<String>> {
    let package_json = project_root.join("package.json");
    let value: serde_json::Value = serde_json::from_slice(&fs::read(package_json).ok()?).ok()?;
    Some(
        value
            .get("scripts")
            .and_then(serde_json::Value::as_object)
            .into_iter()
            .flat_map(|scripts| scripts.keys().cloned())
            .collect(),
    )
}

pub struct LocalVerificationRunner {
    evidence: EvidenceWriter,
    supervisor: ProcessSupervisor,
    browser: BrowserVerificationPlaceholder,
}

impl LocalVerificationRunner {
    pub fn new(db: Database) -> Self {
        Self::with_supervisor(db, ProcessSupervisor::new())
    }

    pub(crate) fn with_supervisor(db: Database, supervisor: ProcessSupervisor) -> Self {
        Self {
            evidence: EvidenceWriter::new(db),
            supervisor,
            browser: BrowserVerificationPlaceholder,
        }
    }

    pub fn evidence_items(&self, run_id: &RunId) -> Result<Vec<EvidenceItemRecord>, DbError> {
        self.evidence.list(run_id)
    }

    fn run_command(
        &self,
        context: &VerificationContext,
        command: &VerificationCommand,
        _index: usize,
    ) -> CommandEvidence {
        let command_text = command.display();
        let timeout = Duration::from_secs(
            context
                .iteration
                .contract
                .budgets
                .command_timeout_seconds
                .max(1) as u64,
        );
        let max_output = context
            .iteration
            .contract
            .budgets
            .max_output_bytes
            .clamp(1024, 256 * 1024) as usize;
        let run_key = context.iteration.run_id.as_str();
        let runtime_home = match tempfile::tempdir() {
            Ok(directory) => directory,
            Err(error) => {
                return CommandEvidence {
                    command: command_text,
                    status: CommandVerificationStatus::RuntimeError,
                    failure_class: Some("verification_runtime_error".to_string()),
                    resolution_class: "blocking".to_string(),
                    exit_code: None,
                    duration_ms: 0,
                    stdout_summary: String::new(),
                    stderr_summary: redact_text(&error.to_string()),
                    output_truncated: false,
                };
            }
        };
        let output = self.supervisor.run(
            run_key,
            "verification",
            ProcessSpec::new(command.program(), &context.iteration.project_root)
                .with_args(command.args().iter().cloned())
                .with_environment(verification_environment(runtime_home.path()))
                .with_timeout(timeout)
                .with_max_output_bytes(max_output)
                .with_lease_dir(verification_lease_dir()),
        );
        match output {
            Ok(output) => command_evidence(command_text, output),
            Err(error) => CommandEvidence {
                command: command_text,
                status: CommandVerificationStatus::RuntimeError,
                failure_class: Some("verification_runtime_error".to_string()),
                resolution_class: "blocking".to_string(),
                exit_code: None,
                duration_ms: 0,
                stdout_summary: String::new(),
                stderr_summary: redact_text(&error.to_string()),
                output_truncated: false,
            },
        }
    }
}

impl VerificationRunner for LocalVerificationRunner {
    fn verify(
        &mut self,
        context: &VerificationContext,
        result: &IterationResult,
    ) -> Result<VerificationResult, ReviewError> {
        if let Some(existing) = self
            .evidence
            .existing_result(&context.iteration.run_id, context.iteration.sequence)
            .map_err(|error| ReviewError::Runtime(error.to_string()))?
        {
            return Ok(VerificationResult {
                status: if existing.status == "passed" {
                    VerificationStatus::Passed
                } else {
                    VerificationStatus::Failed
                },
                failure_class: existing.failure_class,
                summary: existing.summary,
                evidence: json!({
                    "reused": true,
                    "artifact_path": existing.artifact_path,
                }),
            });
        }
        let commands = context
            .authorized_commands
            .iter()
            .map(|command| VerificationCommand::parse(command))
            .collect::<Result<Vec<_>, _>>()?;
        let command_results = commands
            .iter()
            .enumerate()
            .map(|(index, command)| self.run_command(context, command, index))
            .collect::<Vec<_>>();
        let browser = self.browser.verify(&result.changed_files);
        let outcome = verification_outcome(&command_results, &browser);
        let artifacts = self
            .evidence
            .write(
                context,
                &command_results,
                &browser,
                outcome.evidence_status,
                &outcome.summary,
                outcome.failure_class.as_deref(),
            )
            .map_err(|error| ReviewError::Runtime(error.to_string()))?;
        let evidence = json!({
            "commands": command_results,
            "browser": browser,
            "artifacts": artifacts,
        });
        Ok(VerificationResult {
            status: outcome.status,
            failure_class: outcome.failure_class,
            summary: outcome.summary,
            evidence,
        })
    }

    fn cancel(&self, run_id: &RunId) -> Result<(), ReviewError> {
        self.supervisor
            .cancel(run_id.as_str())
            .map(|_| ())
            .map_err(|error| ReviewError::Runtime(error.to_string()))
    }
}

struct VerificationOutcome {
    status: VerificationStatus,
    failure_class: Option<String>,
    evidence_status: &'static str,
    summary: String,
}

fn verification_outcome(
    commands: &[CommandEvidence],
    browser: &BrowserVerificationResult,
) -> VerificationOutcome {
    if commands.is_empty() {
        return VerificationOutcome {
            status: VerificationStatus::Failed,
            failure_class: Some("verification_not_configured".to_string()),
            evidence_status: "failed",
            summary: "No Task Guard-authorized verification command was provided".to_string(),
        };
    }
    if let Some(failed) = commands
        .iter()
        .find(|command| command.status != CommandVerificationStatus::Passed)
    {
        return VerificationOutcome {
            status: VerificationStatus::Failed,
            failure_class: failed.failure_class.clone(),
            evidence_status: "failed",
            summary: format!(
                "Verification command '{}' finished with status {}",
                failed.command,
                failed.status.as_str()
            ),
        };
    }
    if browser.status == BrowserVerificationStatus::Pending {
        return VerificationOutcome {
            status: VerificationStatus::Failed,
            failure_class: Some("browser_verification_pending".to_string()),
            evidence_status: "failed",
            summary: browser.summary.clone(),
        };
    }
    VerificationOutcome {
        status: VerificationStatus::Passed,
        failure_class: None,
        evidence_status: "passed",
        summary: format!(
            "{} authorized verification command(s) passed; browser verification was not applicable",
            commands.len()
        ),
    }
}

fn command_evidence(command: String, output: ProcessOutput) -> CommandEvidence {
    let (status, failure_class, resolution_class) = match output.termination {
        ProcessTermination::TimedOut => (
            CommandVerificationStatus::TimedOut,
            Some("verification_timeout".to_string()),
            "retryable",
        ),
        ProcessTermination::Cancelled => (
            CommandVerificationStatus::Cancelled,
            Some("verification_cancelled".to_string()),
            "needs_human",
        ),
        ProcessTermination::Exited if output.exit_code == Some(0) => {
            (CommandVerificationStatus::Passed, None, "none")
        }
        ProcessTermination::Exited => (
            CommandVerificationStatus::Failed,
            Some("verification_command_failed".to_string()),
            "retryable",
        ),
    };
    CommandEvidence {
        command,
        status,
        failure_class,
        resolution_class: resolution_class.to_string(),
        exit_code: output.exit_code,
        duration_ms: output.duration.as_millis().min(i64::MAX as u128) as i64,
        stdout_summary: output_summary(&output.stdout),
        stderr_summary: output_summary(&output.stderr),
        output_truncated: output.output_truncated,
    }
}

fn output_summary(bytes: &[u8]) -> String {
    redact_text(
        &String::from_utf8_lossy(bytes)
            .chars()
            .take(8192)
            .collect::<String>(),
    )
}

fn verification_environment(runtime_home: &std::path::Path) -> BTreeMap<String, String> {
    const ALLOWED: &[&str] = &[
        "PATH",
        "CARGO_HOME",
        "RUSTUP_HOME",
        "NVM_DIR",
        "PNPM_HOME",
        "BUN_INSTALL",
        "JAVA_HOME",
        "M2_HOME",
        "GRADLE_USER_HOME",
        "GOPATH",
        "GOROOT",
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
    let runtime_home = runtime_home.to_string_lossy().into_owned();
    environment.insert("HOME".to_string(), runtime_home.clone());
    environment.insert("TMPDIR".to_string(), runtime_home);
    environment.insert("CI".to_string(), "1".to_string());
    environment.insert("NO_COLOR".to_string(), "1".to_string());
    environment.insert("TERM".to_string(), "dumb".to_string());
    environment
}

pub(crate) fn verification_lease_dir() -> PathBuf {
    std::env::temp_dir().join("ai-loop-workbench/verification-leases")
}
