use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tempfile::NamedTempFile;

use crate::agent::task_context::VerificationContext;
use crate::db::{Database, DbError};
use crate::domain::ids::{EvidenceId, RunId};

use super::browser::{BrowserVerificationResult, BrowserVerificationStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandVerificationStatus {
    Passed,
    Failed,
    TimedOut,
    Cancelled,
    RuntimeError,
}

impl CommandVerificationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::TimedOut => "timed_out",
            Self::Cancelled => "cancelled",
            Self::RuntimeError => "runtime_error",
        }
    }

    pub fn evidence_status(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed | Self::TimedOut | Self::RuntimeError => "failed",
            Self::Cancelled => "warning",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandEvidence {
    pub command: String,
    pub status: CommandVerificationStatus,
    pub failure_class: Option<String>,
    pub resolution_class: String,
    pub exit_code: Option<i32>,
    pub duration_ms: i64,
    pub stdout_summary: String,
    pub stderr_summary: String,
    pub output_truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceArtifactPaths {
    pub evidence: String,
    pub test_output: String,
    pub browser_check: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceItemRecord {
    pub kind: String,
    pub status: String,
    pub command: Option<String>,
    pub artifact_path: Option<String>,
    pub summary: String,
    pub metadata: serde_json::Value,
}

#[derive(Clone)]
pub struct EvidenceWriter {
    db: Database,
}

impl EvidenceWriter {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn write(
        &self,
        context: &VerificationContext,
        commands: &[CommandEvidence],
        browser: &BrowserVerificationResult,
        overall_status: &str,
        summary: &str,
        failure_class: Option<&str>,
    ) -> Result<EvidenceArtifactPaths, DbError> {
        let binding = self.binding(&context.iteration.run_id)?;
        if binding.task_id != context.iteration.task_id.as_str() {
            return Err(DbError::ContextMismatch);
        }
        validate_component(&binding.task_id)?;
        validate_component(context.iteration.run_id.as_str())?;
        let root = binding.project_root.canonicalize()?;
        let evidence_dir = root
            .join(".ai-dev/evidence")
            .join(&binding.task_id)
            .join(context.iteration.run_id.as_str());
        ensure_destination_within_root(&root, &evidence_dir)?;
        fs::create_dir_all(&evidence_dir)?;
        if !evidence_dir.canonicalize()?.starts_with(&root) {
            return Err(DbError::ContextMismatch);
        }

        let paths = EvidenceArtifactPaths {
            evidence: relative_path(&root, &evidence_dir.join("evidence.md"))?,
            test_output: relative_path(&root, &evidence_dir.join("test-output.md"))?,
            browser_check: relative_path(&root, &evidence_dir.join("browser-check.md"))?,
        };
        let evidence_section =
            render_evidence_section(context, overall_status, summary, commands, browser);
        let command_section = render_command_section(context, commands);
        let browser_section = render_browser_section(context, browser);
        let snapshots = [
            FileSnapshot::capture(root.join(&paths.evidence))?,
            FileSnapshot::capture(root.join(&paths.test_output))?,
            FileSnapshot::capture(root.join(&paths.browser_check))?,
        ];
        let file_write = (|| {
            append_document(
                &snapshots[0].path,
                "Verification Evidence",
                &evidence_section,
            )?;
            append_document(
                &snapshots[1].path,
                "Verification Command Output",
                &command_section,
            )?;
            append_document(&snapshots[2].path, "Browser Verification", &browser_section)?;
            Ok::<_, DbError>(())
        })();
        if let Err(error) = file_write {
            restore_files(&snapshots)?;
            return Err(error);
        }

        let database_write = self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            transaction.execute(
                "INSERT INTO evidence_items
                 (id, project_id, demand_id, task_id, run_id, kind, title, status,
                  artifact_path, summary, metadata_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'verification_summary', ?6, ?7, ?8, ?9, ?10)",
                params![
                    EvidenceId::generate().as_str(),
                    binding.project_id,
                    binding.demand_id,
                    binding.task_id,
                    context.iteration.run_id.as_str(),
                    format!("Verification iteration {}", context.iteration.sequence),
                    overall_status,
                    paths.evidence,
                    summary,
                    serde_json::to_string(&json!({
                        "iteration": context.iteration.sequence,
                        "failure_class": failure_class,
                        "source_snapshot_id": context.iteration.source_snapshot_id,
                        "source_snapshot_hash": context.iteration.source_snapshot_hash,
                    }))?,
                ],
            )?;
            for command in commands {
                transaction.execute(
                    "INSERT INTO evidence_items
                     (id, project_id, demand_id, task_id, run_id, kind, title, status,
                      command, artifact_path, summary, metadata_json)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'verification_command', ?6, ?7, ?8, ?9, ?10, ?11)",
                    params![
                        EvidenceId::generate().as_str(),
                        binding.project_id,
                        binding.demand_id,
                        binding.task_id,
                        context.iteration.run_id.as_str(),
                        format!("Verification command: {}", command.command),
                        command.status.evidence_status(),
                        command.command,
                        paths.test_output,
                        command_summary(command),
                        serde_json::to_string(&json!({
                            "iteration": context.iteration.sequence,
                            "failure_class": command.failure_class,
                            "resolution_class": command.resolution_class,
                            "exit_code": command.exit_code,
                            "duration_ms": command.duration_ms,
                            "output_truncated": command.output_truncated,
                        }))?,
                    ],
                )?;
            }
            let (browser_status, browser_summary) = match browser.status {
                BrowserVerificationStatus::NotApplicable => ("passed", browser.summary.as_str()),
                BrowserVerificationStatus::Pending => ("pending", browser.summary.as_str()),
            };
            transaction.execute(
                "INSERT INTO evidence_items
                 (id, project_id, demand_id, task_id, run_id, kind, title, status,
                  artifact_path, summary, metadata_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'browser_verification', ?6, ?7, ?8, ?9, ?10)",
                params![
                    EvidenceId::generate().as_str(),
                    binding.project_id,
                    binding.demand_id,
                    binding.task_id,
                    context.iteration.run_id.as_str(),
                    format!(
                        "Browser verification iteration {}",
                        context.iteration.sequence
                    ),
                    browser_status,
                    paths.browser_check,
                    browser_summary,
                    serde_json::to_string(&json!({
                        "iteration": context.iteration.sequence,
                        "required": browser.required,
                        "status": browser.status,
                    }))?,
                ],
            )?;
            transaction.commit()?;
            Ok(())
        });
        if let Err(error) = database_write {
            restore_files(&snapshots)?;
            return Err(error);
        }
        Ok(paths)
    }

    pub fn existing_result(
        &self,
        run_id: &RunId,
        sequence: i64,
    ) -> Result<Option<ExistingVerificationEvidence>, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT status, summary, artifact_path, metadata_json
                     FROM evidence_items
                     WHERE run_id = ?1 AND kind = 'verification_summary'
                       AND json_extract(metadata_json, '$.iteration') = ?2
                     ORDER BY created_at, rowid LIMIT 1",
                    params![run_id.as_str(), sequence],
                    |row| {
                        let metadata: String = row.get(3)?;
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, Option<String>>(2)?,
                            metadata,
                        ))
                    },
                )
                .optional()?
                .map(|(status, summary, artifact_path, metadata)| {
                    let metadata: serde_json::Value = serde_json::from_str(&metadata)?;
                    Ok(ExistingVerificationEvidence {
                        status,
                        summary,
                        failure_class: metadata
                            .get("failure_class")
                            .and_then(serde_json::Value::as_str)
                            .map(ToString::to_string),
                        artifact_path,
                    })
                })
                .transpose()
        })
    }

    pub fn list(&self, run_id: &RunId) -> Result<Vec<EvidenceItemRecord>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT kind, status, command, artifact_path, COALESCE(summary, ''), metadata_json
                 FROM evidence_items WHERE run_id = ?1 ORDER BY created_at, rowid",
            )?;
            let rows = statement.query_map(params![run_id.as_str()], |row| {
                let metadata: String = row.get(5)?;
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, String>(4)?,
                    metadata,
                ))
            })?;
            rows.map(|row| {
                let (kind, status, command, artifact_path, summary, metadata) = row?;
                Ok(EvidenceItemRecord {
                    kind,
                    status,
                    command,
                    artifact_path,
                    summary,
                    metadata: serde_json::from_str(&metadata)?,
                })
            })
            .collect()
        })
    }

    fn binding(&self, run_id: &RunId) -> Result<EvidenceBinding, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT t.project_id, t.demand_id, t.id, p.root_path
                     FROM runs r
                     JOIN internal_tasks t ON t.id = r.task_id
                     JOIN projects p ON p.id = t.project_id
                     WHERE r.id = ?1",
                    params![run_id.as_str()],
                    |row| {
                        Ok(EvidenceBinding {
                            project_id: row.get(0)?,
                            demand_id: row.get(1)?,
                            task_id: row.get(2)?,
                            project_root: PathBuf::from(row.get::<_, String>(3)?),
                        })
                    },
                )
                .map_err(DbError::from)
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExistingVerificationEvidence {
    pub status: String,
    pub summary: String,
    pub failure_class: Option<String>,
    pub artifact_path: Option<String>,
}

struct EvidenceBinding {
    project_id: String,
    demand_id: String,
    task_id: String,
    project_root: PathBuf,
}

struct FileSnapshot {
    path: PathBuf,
    contents: Option<Vec<u8>>,
}

impl FileSnapshot {
    fn capture(path: PathBuf) -> Result<Self, DbError> {
        if path.exists() {
            let metadata = fs::symlink_metadata(&path)?;
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return Err(DbError::ContextMismatch);
            }
            return Ok(Self {
                contents: Some(fs::read(&path)?),
                path,
            });
        }
        Ok(Self {
            path,
            contents: None,
        })
    }

    fn restore(&self) -> Result<(), DbError> {
        match &self.contents {
            Some(contents) => write_atomic(&self.path, contents),
            None if self.path.exists() => {
                fs::remove_file(&self.path)?;
                Ok(())
            }
            None => Ok(()),
        }
    }
}

fn restore_files(snapshots: &[FileSnapshot]) -> Result<(), DbError> {
    for snapshot in snapshots {
        snapshot.restore()?;
    }
    Ok(())
}

fn validate_component(value: &str) -> Result<(), DbError> {
    if value.is_empty()
        || !value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
    {
        return Err(DbError::ContextMismatch);
    }
    Ok(())
}

fn ensure_destination_within_root(root: &Path, destination: &Path) -> Result<(), DbError> {
    let mut ancestor = destination;
    while !ancestor.exists() {
        ancestor = ancestor.parent().ok_or(DbError::ContextMismatch)?;
    }
    if !ancestor.canonicalize()?.starts_with(root) {
        return Err(DbError::ContextMismatch);
    }
    Ok(())
}

fn relative_path(root: &Path, path: &Path) -> Result<String, DbError> {
    Ok(path
        .strip_prefix(root)
        .map_err(|_| DbError::ContextMismatch)?
        .components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/"))
}

fn append_document(path: &Path, title: &str, section: &str) -> Result<(), DbError> {
    let existing = if path.is_file() {
        fs::read_to_string(path)?
    } else {
        String::new()
    };
    let mut content = existing;
    if content.is_empty() {
        content.push_str(&format!("# {title}\n"));
    }
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    if !content.is_empty() {
        content.push('\n');
    }
    content.push_str(section);
    if !content.ends_with('\n') {
        content.push('\n');
    }
    write_atomic(path, content.as_bytes())
}

fn write_atomic(path: &Path, content: &[u8]) -> Result<(), DbError> {
    let parent = path.parent().ok_or(DbError::ContextMismatch)?;
    let mut temporary = NamedTempFile::new_in(parent)?;
    temporary.write_all(content)?;
    temporary.flush()?;
    temporary
        .persist(path)
        .map_err(|error| DbError::FileSystem(error.error))?;
    Ok(())
}

fn render_evidence_section(
    context: &VerificationContext,
    overall_status: &str,
    summary: &str,
    commands: &[CommandEvidence],
    browser: &BrowserVerificationResult,
) -> String {
    format!(
        "## Iteration {}\n\n- Status: {}\n- Summary: {}\n- Commands: {}\n- Browser: {:?}\n",
        context.iteration.sequence,
        overall_status,
        summary,
        commands.len(),
        browser.status,
    )
}

fn render_command_section(context: &VerificationContext, commands: &[CommandEvidence]) -> String {
    let mut output = format!("## Iteration {}\n", context.iteration.sequence);
    if commands.is_empty() {
        output.push_str("\nNo authorized verification command was provided.\n");
        return output;
    }
    for command in commands {
        output.push_str(&format!(
            "\n### `{}`\n\n- Status: {}\n- Exit code: {}\n- Duration: {} ms\n- Output truncated: {}\n\nStdout:\n\n{}\n\nStderr:\n\n{}\n",
            command.command,
            command.status.as_str(),
            command
                .exit_code
                .map(|code| code.to_string())
                .unwrap_or_else(|| "none".to_string()),
            command.duration_ms,
            command.output_truncated,
            indented(&command.stdout_summary),
            indented(&command.stderr_summary),
        ));
    }
    output
}

fn render_browser_section(
    context: &VerificationContext,
    browser: &BrowserVerificationResult,
) -> String {
    format!(
        "## Iteration {}\n\n- Required: {}\n- Status: {:?}\n- Summary: {}\n",
        context.iteration.sequence, browser.required, browser.status, browser.summary
    )
}

fn indented(value: &str) -> String {
    if value.trim().is_empty() {
        return "    (no output)".to_string();
    }
    value
        .lines()
        .map(|line| format!("    {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn command_summary(command: &CommandEvidence) -> String {
    format!(
        "{} finished with status {} and exit code {}",
        command.command,
        command.status.as_str(),
        command
            .exit_code
            .map(|code| code.to_string())
            .unwrap_or_else(|| "none".to_string())
    )
}
