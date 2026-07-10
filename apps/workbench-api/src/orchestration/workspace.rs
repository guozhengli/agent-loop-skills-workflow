use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceSnapshot {
    files: BTreeMap<String, String>,
}

impl WorkspaceSnapshot {
    pub fn capture(project_root: &Path) -> Result<Self, WorkspaceSnapshotError> {
        let mut files = BTreeMap::new();
        collect_files(project_root, project_root, &mut files)?;
        Ok(Self { files })
    }

    pub fn state_hash(&self) -> String {
        let mut hasher = Sha256::new();
        for (path, fingerprint) in &self.files {
            hasher.update(path.as_bytes());
            hasher.update([0]);
            hasher.update(fingerprint.as_bytes());
            hasher.update([0]);
        }
        format!("{:x}", hasher.finalize())
    }

    pub fn changed_files(&self, after: &Self) -> Vec<String> {
        self.files
            .keys()
            .chain(after.files.keys())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|path| self.files.get(*path) != after.files.get(*path))
            .cloned()
            .collect()
    }
}

fn collect_files(
    project_root: &Path,
    directory: &Path,
    files: &mut BTreeMap<String, String>,
) -> Result<(), WorkspaceSnapshotError> {
    let mut entries = fs::read_dir(directory)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let relative = path
            .strip_prefix(project_root)
            .map_err(|_| WorkspaceSnapshotError::OutsideProject(path.clone()))?;
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_type().is_dir() {
            if !excluded_directory(relative) {
                collect_files(project_root, &path, files)?;
            }
        } else if metadata.file_type().is_symlink() {
            files.insert(
                relative_text(relative),
                format!("symlink:{}", fs::read_link(&path)?.to_string_lossy()),
            );
        } else if metadata.file_type().is_file() {
            let fingerprint = if sensitive_path(relative) {
                let modified = metadata
                    .modified()?
                    .duration_since(UNIX_EPOCH)
                    .map_err(WorkspaceSnapshotError::Clock)?;
                format!(
                    "sensitive-metadata:{}:{}",
                    metadata.len(),
                    modified.as_nanos()
                )
            } else {
                format!("file:{:x}", Sha256::digest(fs::read(&path)?))
            };
            files.insert(relative_text(relative), fingerprint);
        }
    }
    Ok(())
}

fn excluded_directory(path: &Path) -> bool {
    path.components().any(|component| {
        matches!(
            component.as_os_str().to_str(),
            Some(".git" | "target" | "node_modules" | "dist" | ".worktrees" | "worktrees")
        )
    })
}

fn sensitive_path(path: &Path) -> bool {
    path.components().any(|component| {
        let name = component.as_os_str().to_string_lossy();
        name == ".env"
            || name.starts_with(".env.")
            || matches!(
                name.as_ref(),
                "id_rsa" | "id_ed25519" | "credentials" | "kubeconfig"
            )
            || name.ends_with(".pem")
            || name.ends_with(".key")
    })
}

fn relative_text(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

#[derive(Debug, thiserror::Error)]
pub enum WorkspaceSnapshotError {
    #[error("workspace snapshot file system error: {0}")]
    FileSystem(#[from] std::io::Error),
    #[error("workspace path is outside the project: {0}")]
    OutsideProject(PathBuf),
    #[error("workspace metadata clock error: {0}")]
    Clock(#[from] std::time::SystemTimeError),
}
