use std::path::Path;

use crate::ai_dev_fs::sync::initialize_source_of_truth;
use crate::db::repositories::ProjectRepository;
use crate::db::DbError;
use crate::domain::project::Project;

#[derive(Clone)]
pub struct ProjectService {
    projects: ProjectRepository,
}

impl ProjectService {
    pub fn new(projects: ProjectRepository) -> Self {
        Self { projects }
    }

    pub fn register_project(&self, name: &str, root_path: &Path) -> Result<Project, ServiceError> {
        if name.trim().is_empty() {
            return Err(ServiceError::InvalidProject(
                "project name cannot be empty".to_string(),
            ));
        }
        let canonical_root = root_path.canonicalize()?;
        if !canonical_root.is_dir() {
            return Err(ServiceError::InvalidProject(
                "project root must be an existing directory".to_string(),
            ));
        }
        initialize_source_of_truth(&canonical_root)?;
        Ok(self.projects.create(name.trim(), &canonical_root)?)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    #[error("database error: {0}")]
    Database(#[from] DbError),
    #[error("file system error: {0}")]
    FileSystem(#[from] std::io::Error),
    #[error("invalid project: {0}")]
    InvalidProject(String),
}
