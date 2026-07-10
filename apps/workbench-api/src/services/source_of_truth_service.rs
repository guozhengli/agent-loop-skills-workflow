use serde::Serialize;

use crate::ai_dev_fs::layout::{AiDevLayout, SOURCE_OF_TRUTH_FILES};
use crate::ai_dev_fs::path_security::{read_file_within_root, PathAccessError};
use crate::ai_dev_fs::snapshot::{
    content_hash_from_file_bytes, current_projection_matches, verify_snapshot,
};
use crate::db::repositories::{DemandRepository, SourceOfTruthRepository};
use crate::db::{Database, DbError};
use crate::domain::ids::DemandId;
use crate::domain::source_of_truth::{SourceOfTruthSnapshot, SourceOfTruthStatus};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceOfTruthFileView {
    pub name: String,
    pub path: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceOfTruthSnapshotView {
    pub id: String,
    pub version: i64,
    pub status: SourceOfTruthStatus,
    pub content_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceOfTruthView {
    pub demand_id: String,
    pub mode: &'static str,
    pub content_hash: String,
    pub snapshot: Option<SourceOfTruthSnapshotView>,
    pub files: Vec<SourceOfTruthFileView>,
}

#[derive(Clone)]
pub struct SourceOfTruthService {
    demands: DemandRepository,
    snapshots: SourceOfTruthRepository,
}

impl SourceOfTruthService {
    pub fn new(db: Database) -> Self {
        Self {
            demands: DemandRepository::new(db.clone()),
            snapshots: SourceOfTruthRepository::new(db),
        }
    }

    pub fn view(&self, demand_id: &DemandId) -> Result<SourceOfTruthView, SourceOfTruthError> {
        let project = self
            .demands
            .project_for_demand(demand_id)?
            .ok_or(SourceOfTruthError::Database(DbError::NotFound))?;
        let snapshot = self.snapshots.find_current_for_demand(demand_id)?;
        if let Some(snapshot) = &snapshot {
            if !verify_snapshot(&project.root_path, snapshot)?
                || !current_projection_matches(&project.root_path, snapshot)?
            {
                return Err(SourceOfTruthError::StaleSnapshotBinding);
            }
        }
        let (mode, root) = match &snapshot {
            Some(snapshot) => (
                "frozen",
                snapshot
                    .manifest_path
                    .parent()
                    .ok_or_else(|| {
                        SourceOfTruthError::InvalidSnapshot(snapshot.id.as_str().to_string())
                    })?
                    .to_path_buf(),
            ),
            None => (
                "draft",
                AiDevLayout::new(&project.root_path)
                    .demand_source_of_truth_draft_dir(demand_id.as_str()),
            ),
        };
        let raw_files = SOURCE_OF_TRUTH_FILES
            .iter()
            .map(|name| {
                let path = root.join(name);
                let relative = path
                    .strip_prefix(&project.root_path)
                    .map_err(|_| SourceOfTruthError::PathOutsideProject)?;
                let bytes = read_file_within_root(&project.root_path, &path)?;
                Ok((
                    (*name).to_string(),
                    relative.to_string_lossy().to_string(),
                    path,
                    bytes,
                ))
            })
            .collect::<Result<Vec<_>, SourceOfTruthError>>()?;
        let content_hash = content_hash_from_file_bytes(
            raw_files
                .iter()
                .map(|(name, _, _, bytes)| (name.as_str(), bytes.as_slice())),
        );
        if snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.content_hash != content_hash)
        {
            return Err(SourceOfTruthError::StaleSnapshotBinding);
        }
        let files = raw_files
            .into_iter()
            .map(|(name, path, absolute_path, bytes)| {
                Ok(SourceOfTruthFileView {
                    name,
                    path,
                    content: String::from_utf8(bytes)
                        .map_err(|_| SourceOfTruthError::InvalidUtf8(absolute_path))?,
                })
            })
            .collect::<Result<Vec<_>, SourceOfTruthError>>()?;

        Ok(SourceOfTruthView {
            demand_id: demand_id.as_str().to_string(),
            mode,
            content_hash,
            snapshot: snapshot.as_ref().map(snapshot_view),
            files,
        })
    }
}

pub fn snapshot_view(snapshot: &SourceOfTruthSnapshot) -> SourceOfTruthSnapshotView {
    SourceOfTruthSnapshotView {
        id: snapshot.id.as_str().to_string(),
        version: snapshot.version,
        status: snapshot.status.clone(),
        content_hash: snapshot.content_hash.clone(),
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SourceOfTruthError {
    #[error(transparent)]
    Database(#[from] DbError),
    #[error(transparent)]
    FileSystem(#[from] std::io::Error),
    #[error("Source of Truth path is outside the registered project")]
    PathOutsideProject,
    #[error("invalid Source of Truth snapshot: {0}")]
    InvalidSnapshot(String),
    #[error("Source of Truth snapshot or current projection is stale")]
    StaleSnapshotBinding,
    #[error("Source of Truth file is not valid UTF-8: {0}")]
    InvalidUtf8(std::path::PathBuf),
    #[error(transparent)]
    PathAccess(#[from] PathAccessError),
    #[error(transparent)]
    Snapshot(#[from] crate::ai_dev_fs::snapshot::SnapshotError),
}
