use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

use super::adapter::AgentAdapterError;
use super::events::AgentEvent;
use super::process::{ProcessOutput, ProcessStream};

pub(crate) struct SanitizedMirror {
    _root: TempDir,
    workspace: PathBuf,
    control: PathBuf,
    baseline: WorkspaceDigest,
    source_baseline: WorkspaceDigest,
    excluded_paths: Vec<String>,
}

impl SanitizedMirror {
    pub(crate) fn workspace(&self) -> &Path {
        &self.workspace
    }

    pub(crate) fn control(&self) -> &Path {
        &self.control
    }

    pub(crate) fn excluded_paths(&self) -> &[String] {
        &self.excluded_paths
    }

    pub(crate) fn changed_files_after(&self) -> Result<Vec<String>, AgentAdapterError> {
        let current = WorkspaceDigest::capture(&self.workspace)?;
        Ok(self.baseline.changed_files(&current))
    }

    pub(crate) fn workspace_state_hash(&self) -> Result<String, AgentAdapterError> {
        Ok(WorkspaceDigest::capture(&self.workspace)?.state_hash())
    }

    pub(crate) fn source_state_hash(&self) -> String {
        self.source_baseline.state_hash()
    }

    pub(crate) fn verify_source_unchanged(
        &self,
        project_root: &Path,
    ) -> Result<(), AgentAdapterError> {
        let current = WorkspaceDigest::capture_filtered(project_root)?;
        if current != self.source_baseline {
            return Err(AgentAdapterError::Runtime(
                "project changed after Codex planning; a fresh proposal is required".to_string(),
            ));
        }
        Ok(())
    }
}

pub(crate) fn create_sanitized_mirror(
    project_root: &Path,
) -> Result<SanitizedMirror, AgentAdapterError> {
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
    Ok(SanitizedMirror {
        _root: root,
        workspace,
        control,
        baseline,
        source_baseline,
        excluded_paths,
    })
}

pub(crate) fn sanitized_source_state_hash(
    project_root: &Path,
) -> Result<String, AgentAdapterError> {
    Ok(WorkspaceDigest::capture_filtered(project_root)?.state_hash())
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

#[derive(Debug, Default)]
struct CodexUsage {
    input_tokens: i64,
    output_tokens: i64,
    agent_turns: i64,
}

pub(crate) struct ParsedEvents {
    events: Vec<AgentEvent>,
    usage: CodexUsage,
    max_command_seconds: i64,
}

impl ParsedEvents {
    pub(crate) fn input_tokens(&self) -> i64 {
        self.usage.input_tokens
    }

    pub(crate) fn output_tokens(&self) -> i64 {
        self.usage.output_tokens
    }

    pub(crate) fn agent_turns(&self) -> i64 {
        self.usage.agent_turns
    }

    pub(crate) fn max_command_seconds(&self) -> i64 {
        self.max_command_seconds
    }

    pub(crate) fn into_events(self) -> Vec<AgentEvent> {
        self.events
    }
}

pub(crate) fn codex_environment() -> BTreeMap<String, String> {
    codex_environment_with_runtime_home(None)
}

pub(crate) fn codex_environment_with_runtime_home(
    runtime_home: Option<&Path>,
) -> BTreeMap<String, String> {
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
    if let Some(runtime_home) = runtime_home {
        let codex_home = environment.get("CODEX_HOME").cloned().or_else(|| {
            environment.get("HOME").map(|home| {
                Path::new(home)
                    .join(".codex")
                    .to_string_lossy()
                    .into_owned()
            })
        });
        let runtime_home = runtime_home.to_string_lossy().into_owned();
        environment.insert("HOME".to_string(), runtime_home.clone());
        environment.insert("TMPDIR".to_string(), runtime_home);
        if let Some(codex_home) = codex_home {
            environment.insert("CODEX_HOME".to_string(), codex_home);
        }
    }
    environment.insert("NO_COLOR".to_string(), "1".to_string());
    environment.insert("TERM".to_string(), "dumb".to_string());
    environment
}

pub(crate) fn parse_codex_events(output: &ProcessOutput) -> ParsedEvents {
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

pub(crate) fn process_line_event(stream: ProcessStream, line: &[u8]) -> Option<AgentEvent> {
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

pub(crate) fn lease_dir(role: &str) -> PathBuf {
    let role = role
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                character
            } else {
                '_'
            }
        })
        .collect::<String>();
    std::env::temp_dir()
        .join("ai-loop-workbench/codex-leases")
        .join(role)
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

fn copy_sanitized_tree(
    project_root: &Path,
    source: &Path,
    workspace: &Path,
    excluded_paths: &mut Vec<String>,
) -> Result<(), AgentAdapterError> {
    let canonical_project_root = project_root.canonicalize()?;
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
                Ok(resolved) if resolved.starts_with(&canonical_project_root) => resolved,
                _ => {
                    excluded_paths.push(relative_text);
                    continue;
                }
            };
            let resolved_relative =
                resolved
                    .strip_prefix(&canonical_project_root)
                    .map_err(|_| {
                        AgentAdapterError::Runtime(
                            "resolved mirror path escaped the root".to_string(),
                        )
                    })?;
            if excluded_from_mirror(resolved_relative)
                || sensitive_path(resolved_relative)
                || !resolved.is_file()
            {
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
    if path.starts_with(Path::new(".ai-dev/evidence")) {
        return true;
    }
    path.components().any(|component| {
        matches!(
            component.as_os_str().to_str(),
            Some(
                ".cache"
                    | ".git"
                    | ".next"
                    | ".turbo"
                    | "coverage"
                    | "dist"
                    | "node_modules"
                    | "target"
                    | ".worktrees"
                    | "worktrees"
            )
        )
    })
}

fn relative_path(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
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
