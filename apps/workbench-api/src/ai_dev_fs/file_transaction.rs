use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

use tempfile::NamedTempFile;

use crate::db::DbError;

#[derive(Debug, Clone)]
pub struct FileSnapshot {
    path: PathBuf,
    contents: Option<Vec<u8>>,
}

impl FileSnapshot {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn contents(&self) -> Option<&[u8]> {
        self.contents.as_deref()
    }
}

pub fn capture(project_root: &Path, path: &Path) -> Result<FileSnapshot, DbError> {
    validate_destination(project_root, path)?;
    if path.exists() {
        let metadata = fs::symlink_metadata(path)?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(DbError::ContextMismatch);
        }
        return Ok(FileSnapshot {
            path: path.to_path_buf(),
            contents: Some(fs::read(path)?),
        });
    }
    Ok(FileSnapshot {
        path: path.to_path_buf(),
        contents: None,
    })
}

pub fn read(project_root: &Path, path: &Path) -> Result<Vec<u8>, DbError> {
    validate_destination(project_root, path)?;
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(DbError::ContextMismatch);
    }
    Ok(fs::read(path)?)
}

pub fn install_temp(project_root: &Path, path: &Path, content: &[u8]) -> Result<(), DbError> {
    validate_destination(project_root, path)?;
    let parent = path.parent().ok_or(DbError::ContextMismatch)?;
    fs::create_dir_all(parent)?;
    validate_destination(project_root, path)?;
    let mut temporary = NamedTempFile::new_in(parent)?;
    temporary.write_all(content)?;
    temporary.flush()?;
    temporary.as_file().sync_all()?;
    temporary
        .persist(path)
        .map_err(|error| DbError::FileSystem(error.error))?;
    sync_directory(parent)?;
    Ok(())
}

pub fn restore(project_root: &Path, snapshot: &FileSnapshot) -> Result<(), DbError> {
    match &snapshot.contents {
        Some(contents) => install_temp(project_root, &snapshot.path, contents),
        None if fs::symlink_metadata(&snapshot.path).is_ok() => {
            validate_destination(project_root, &snapshot.path)?;
            let metadata = fs::symlink_metadata(&snapshot.path)?;
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return Err(DbError::ContextMismatch);
            }
            fs::remove_file(&snapshot.path)?;
            sync_directory(snapshot.path.parent().ok_or(DbError::ContextMismatch)?)?;
            Ok(())
        }
        None => Ok(()),
    }
}

pub fn remove(project_root: &Path, path: &Path) -> Result<(), DbError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    validate_destination(project_root, path)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(DbError::ContextMismatch);
    }
    fs::remove_file(path)?;
    sync_directory(path.parent().ok_or(DbError::ContextMismatch)?)?;
    Ok(())
}

fn sync_directory(path: &Path) -> Result<(), DbError> {
    fs::File::open(path)?.sync_all()?;
    Ok(())
}

pub fn restore_all(project_root: &Path, snapshots: &[FileSnapshot]) -> Result<(), DbError> {
    for snapshot in snapshots.iter().rev() {
        restore(project_root, snapshot)?;
    }
    Ok(())
}

fn validate_destination(project_root: &Path, destination: &Path) -> Result<(), DbError> {
    let root = project_root.canonicalize()?;
    let relative = destination
        .strip_prefix(project_root)
        .map_err(|_| DbError::ContextMismatch)?;
    let mut current = project_root.to_path_buf();
    for component in relative.components() {
        let Component::Normal(component) = component else {
            return Err(DbError::ContextMismatch);
        };
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(DbError::ContextMismatch);
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
            Err(error) => return Err(error.into()),
        }
    }
    let mut ancestor = destination;
    while !ancestor.exists() {
        ancestor = ancestor.parent().ok_or(DbError::ContextMismatch)?;
    }
    let metadata = fs::symlink_metadata(ancestor)?;
    if metadata.file_type().is_symlink() || !ancestor.canonicalize()?.starts_with(root) {
        return Err(DbError::ContextMismatch);
    }
    Ok(())
}
