use std::path::{Path, PathBuf};

use rusqlite::params;

use crate::db::{Database, DbError};
use crate::domain::ids::ProjectId;
use crate::domain::project::{Project, ProjectStatus};

use super::text;

#[derive(Clone)]
pub struct ProjectRepository {
    db: Database,
}

impl ProjectRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn create(&self, name: &str, root_path: &Path) -> Result<Project, DbError> {
        let project = Project {
            id: ProjectId::generate(),
            name: name.to_string(),
            root_path: root_path.to_path_buf(),
            ai_dev_path: root_path.join(".ai-dev"),
            status: ProjectStatus::Active,
        };

        self.db.with_connection(|connection| {
            connection.execute(
                "INSERT INTO projects (id, name, root_path, ai_dev_path, status)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    project.id.as_str(),
                    project.name,
                    project.root_path.to_string_lossy(),
                    project.ai_dev_path.to_string_lossy(),
                    "active"
                ],
            )?;
            Ok(())
        })?;

        Ok(project)
    }

    pub fn find(&self, id: &ProjectId) -> Result<Option<Project>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, name, root_path, ai_dev_path, status FROM projects WHERE id = ?1",
            )?;
            let mut rows = statement.query(params![id.as_str()])?;

            rows.next()?
                .map(|row| {
                    Ok(Project {
                        id: ProjectId::new(text(row, "id")?),
                        name: text(row, "name")?,
                        root_path: PathBuf::from(text(row, "root_path")?),
                        ai_dev_path: PathBuf::from(text(row, "ai_dev_path")?),
                        status: ProjectStatus::Active,
                    })
                })
                .transpose()
        })
    }

    pub fn list(&self) -> Result<Vec<Project>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, name, root_path, ai_dev_path, status
                 FROM projects ORDER BY created_at, id",
            )?;
            let rows = statement.query_map([], |row| {
                Ok(Project {
                    id: ProjectId::new(text(row, "id")?),
                    name: text(row, "name")?,
                    root_path: PathBuf::from(text(row, "root_path")?),
                    ai_dev_path: PathBuf::from(text(row, "ai_dev_path")?),
                    status: ProjectStatus::Active,
                })
            })?;
            rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
        })
    }
}
