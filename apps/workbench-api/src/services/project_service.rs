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
        initialize_source_of_truth(root_path)?;
        Ok(self.projects.create(name, root_path)?)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    #[error("database error: {0}")]
    Database(#[from] DbError),
    #[error("file system error: {0}")]
    FileSystem(#[from] std::io::Error),
}
