use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::ai_dev_fs::layout::{AiDevLayout, SOURCE_OF_TRUTH_FILES};
use crate::ai_dev_fs::path_security::{read_file_within_root, PathAccessError};
use crate::domain::ids::{DemandId, DiscoverySessionId, ProjectId, SourceOfTruthSnapshotId};
use crate::domain::policy::PolicyReference;
use crate::domain::source_of_truth::{SourceOfTruthSnapshot, SourceOfTruthStatus};

#[derive(Debug, Serialize, Deserialize)]
struct SnapshotManifest {
    snapshot_id: String,
    project_id: String,
    demand_id: String,
    parent_snapshot_id: Option<String>,
    discovery_session_id: String,
    policy: PolicyReference,
    confirmation_id: String,
    confirmed_at_unix_seconds: u64,
    status: String,
    files: BTreeMap<String, String>,
    content_hash: String,
}

pub struct FreezeSnapshotRequest<'a> {
    pub project_id: &'a ProjectId,
    pub demand_id: &'a DemandId,
    pub snapshot_id: &'a SourceOfTruthSnapshotId,
    pub parent_snapshot_id: Option<&'a SourceOfTruthSnapshotId>,
    pub discovery_session_id: &'a DiscoverySessionId,
    pub policy: &'a PolicyReference,
    pub confirmation_id: &'a str,
    pub expected_content_hash: Option<&'a str>,
}

pub fn draft_content_hash(
    project_root: &Path,
    demand_id: &DemandId,
) -> Result<String, SnapshotError> {
    let layout = AiDevLayout::new(project_root);
    let draft_dir = layout.demand_source_of_truth_draft_dir(demand_id.as_str());
    Ok(combined_hash(&read_file_hashes(project_root, &draft_dir)?))
}

pub fn change_discovery_draft_content_hash(
    project_root: &Path,
    demand_id: &DemandId,
    session_id: &DiscoverySessionId,
) -> Result<String, SnapshotError> {
    let layout = AiDevLayout::new(project_root);
    let draft_dir =
        layout.change_discovery_source_of_truth_draft_dir(demand_id.as_str(), session_id.as_str());
    Ok(combined_hash(&read_file_hashes(project_root, &draft_dir)?))
}

pub fn freeze_snapshot(
    project_root: &Path,
    request: FreezeSnapshotRequest<'_>,
) -> Result<SourceOfTruthSnapshot, SnapshotError> {
    let layout = AiDevLayout::new(project_root);
    let draft_dir = layout.demand_source_of_truth_draft_dir(request.demand_id.as_str());
    freeze_snapshot_from_dir(project_root, request, draft_dir)
}

pub fn freeze_change_discovery_snapshot(
    project_root: &Path,
    request: FreezeSnapshotRequest<'_>,
) -> Result<SourceOfTruthSnapshot, SnapshotError> {
    let layout = AiDevLayout::new(project_root);
    let draft_dir = layout.change_discovery_source_of_truth_draft_dir(
        request.demand_id.as_str(),
        request.discovery_session_id.as_str(),
    );
    freeze_snapshot_from_dir(project_root, request, draft_dir)
}

fn freeze_snapshot_from_dir(
    project_root: &Path,
    request: FreezeSnapshotRequest<'_>,
    draft_dir: PathBuf,
) -> Result<SourceOfTruthSnapshot, SnapshotError> {
    let layout = AiDevLayout::new(project_root);
    let snapshot_dir =
        layout.demand_snapshot_dir(request.demand_id.as_str(), request.snapshot_id.as_str());

    if snapshot_dir.exists() {
        return Err(SnapshotError::AlreadyExists(snapshot_dir));
    }

    let mut file_hashes = BTreeMap::new();
    let mut draft_files = Vec::new();
    for file_name in SOURCE_OF_TRUTH_FILES {
        let source = draft_dir.join(file_name);
        if !source.is_file() {
            return Err(SnapshotError::MissingDraftFile(source));
        }
        let bytes = read_file_within_root(project_root, &source)?;
        let file_hash = sha256(&bytes);
        draft_files.push((file_name, bytes));
        file_hashes.insert(file_name.to_string(), file_hash);
    }

    let content_hash = combined_hash(&file_hashes);
    if request
        .expected_content_hash
        .is_some_and(|expected| expected != content_hash)
    {
        return Err(SnapshotError::ContentHashMismatch);
    }

    fs::create_dir_all(&snapshot_dir)?;
    for (file_name, bytes) in draft_files {
        fs::write(snapshot_dir.join(file_name), bytes)?;
    }

    let manifest = SnapshotManifest {
        snapshot_id: request.snapshot_id.as_str().to_string(),
        project_id: request.project_id.as_str().to_string(),
        demand_id: request.demand_id.as_str().to_string(),
        parent_snapshot_id: request.parent_snapshot_id.map(|id| id.as_str().to_string()),
        discovery_session_id: request.discovery_session_id.as_str().to_string(),
        policy: request.policy.clone(),
        confirmation_id: request.confirmation_id.to_string(),
        confirmed_at_unix_seconds: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(SnapshotError::Clock)?
            .as_secs(),
        status: "frozen".to_string(),
        files: file_hashes,
        content_hash: content_hash.clone(),
    };
    let manifest_path = snapshot_dir.join("manifest.json");
    fs::write(&manifest_path, serde_json::to_vec_pretty(&manifest)?)?;

    Ok(SourceOfTruthSnapshot {
        id: request.snapshot_id.clone(),
        demand_id: request.demand_id.clone(),
        discovery_session_id: Some(request.discovery_session_id.clone()),
        policy: Some(request.policy.clone()),
        version: 1,
        status: SourceOfTruthStatus::Frozen,
        content_hash,
        manifest_path,
        project_source_of_truth_path: snapshot_dir.join("PROJECT_SOURCE_OF_TRUTH.md"),
        prd_path: snapshot_dir.join("PRD.md"),
        architecture_path: snapshot_dir.join("ARCHITECTURE.md"),
        ui_spec_path: snapshot_dir.join("UI_SPEC.md"),
        test_plan_path: snapshot_dir.join("TEST_PLAN.md"),
        acceptance_path: snapshot_dir.join("ACCEPTANCE.md"),
        decision_boundary_path: snapshot_dir.join("DECISION_BOUNDARY.md"),
    })
}

pub fn verify_snapshot(
    project_root: &Path,
    snapshot: &SourceOfTruthSnapshot,
) -> Result<bool, SnapshotError> {
    let manifest_bytes = read_file_within_root(project_root, &snapshot.manifest_path)?;
    let manifest: SnapshotManifest = serde_json::from_slice(&manifest_bytes)?;
    let snapshot_dir = snapshot
        .manifest_path
        .parent()
        .ok_or_else(|| SnapshotError::InvalidManifestPath(snapshot.manifest_path.clone()))?;

    let mut actual_hashes = BTreeMap::new();
    for (file_name, expected_hash) in &manifest.files {
        let actual_hash = sha256(&read_file_within_root(
            project_root,
            &snapshot_dir.join(file_name),
        )?);
        if &actual_hash != expected_hash {
            return Ok(false);
        }
        actual_hashes.insert(file_name.clone(), actual_hash);
    }

    let identity_matches = manifest.status == "frozen"
        && manifest.snapshot_id == snapshot.id.as_str()
        && manifest.demand_id == snapshot.demand_id.as_str()
        && snapshot
            .discovery_session_id
            .as_ref()
            .is_none_or(|id| manifest.discovery_session_id == id.as_str())
        && snapshot.policy.as_ref().is_none_or(|policy| {
            manifest.policy.policy_id == policy.policy_id
                && manifest.policy.version == policy.version
                && manifest.policy.content_hash == policy.content_hash
        });

    Ok(identity_matches
        && combined_hash(&actual_hashes) == manifest.content_hash
        && manifest.content_hash == snapshot.content_hash)
}

pub fn project_current_snapshot(
    project_root: &Path,
    snapshot: &SourceOfTruthSnapshot,
) -> Result<(), SnapshotError> {
    let layout = AiDevLayout::new(project_root);
    let target = layout.source_of_truth_dir();
    let staging = layout.ai_dev_dir().join("source-of-truth.next");
    if staging.exists() {
        fs::remove_dir_all(&staging)?;
    }
    fs::create_dir_all(&staging)?;
    let snapshot_dir = snapshot
        .manifest_path
        .parent()
        .ok_or_else(|| SnapshotError::InvalidManifestPath(snapshot.manifest_path.clone()))?;
    for file_name in SOURCE_OF_TRUTH_FILES {
        fs::write(
            staging.join(file_name),
            read_file_within_root(project_root, &snapshot_dir.join(file_name))?,
        )?;
    }
    if target.exists() {
        fs::remove_dir_all(&target)?;
    }
    fs::rename(staging, target)?;
    Ok(())
}

pub fn current_projection_matches(
    project_root: &Path,
    snapshot: &SourceOfTruthSnapshot,
) -> Result<bool, SnapshotError> {
    let layout = AiDevLayout::new(project_root);
    let current_dir = layout.source_of_truth_dir();
    let snapshot_dir = snapshot
        .manifest_path
        .parent()
        .ok_or_else(|| SnapshotError::InvalidManifestPath(snapshot.manifest_path.clone()))?;
    for file_name in SOURCE_OF_TRUTH_FILES {
        let current = current_dir.join(file_name);
        let frozen = snapshot_dir.join(file_name);
        if !current.is_file()
            || sha256(&read_file_within_root(project_root, &current)?)
                != sha256(&read_file_within_root(project_root, &frozen)?)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(crate) fn content_hash_from_file_bytes<'a>(
    files: impl IntoIterator<Item = (&'a str, &'a [u8])>,
) -> String {
    let file_hashes = files
        .into_iter()
        .map(|(name, bytes)| (name.to_string(), sha256(bytes)))
        .collect();
    combined_hash(&file_hashes)
}

fn read_file_hashes(
    project_root: &Path,
    draft_dir: &Path,
) -> Result<BTreeMap<String, String>, SnapshotError> {
    let mut file_hashes = BTreeMap::new();
    for file_name in SOURCE_OF_TRUTH_FILES {
        let source = draft_dir.join(file_name);
        if !source.is_file() {
            return Err(SnapshotError::MissingDraftFile(source));
        }
        file_hashes.insert(
            file_name.to_string(),
            sha256(&read_file_within_root(project_root, &source)?),
        );
    }
    Ok(file_hashes)
}

fn combined_hash(file_hashes: &BTreeMap<String, String>) -> String {
    let mut hasher = Sha256::new();
    for (name, hash) in file_hashes {
        hasher.update(name.as_bytes());
        hasher.update([0]);
        hasher.update(hash.as_bytes());
        hasher.update([0]);
    }
    format!("{:x}", hasher.finalize())
}

#[derive(Debug, thiserror::Error)]
pub enum SnapshotError {
    #[error("file system error: {0}")]
    Io(#[from] std::io::Error),
    #[error("snapshot JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("system clock error: {0}")]
    Clock(#[from] std::time::SystemTimeError),
    #[error("snapshot already exists: {0}")]
    AlreadyExists(PathBuf),
    #[error("required draft file is missing: {0}")]
    MissingDraftFile(PathBuf),
    #[error("invalid manifest path: {0}")]
    InvalidManifestPath(PathBuf),
    #[error("the Source of Truth draft changed after user confirmation")]
    ContentHashMismatch,
    #[error(transparent)]
    PathAccess(#[from] PathAccessError),
}
