use std::fs;
use std::path::{Path, PathBuf};

pub fn read_file_within_root(root: &Path, path: &Path) -> Result<Vec<u8>, PathAccessError> {
    let canonical_root = root.canonicalize()?;
    let canonical_path = path.canonicalize()?;
    if !canonical_path.starts_with(&canonical_root) {
        return Err(PathAccessError::OutsideRoot(canonical_path));
    }
    Ok(fs::read(canonical_path)?)
}

#[derive(Debug, thiserror::Error)]
pub enum PathAccessError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("path resolves outside the registered project: {0}")]
    OutsideRoot(PathBuf),
}
