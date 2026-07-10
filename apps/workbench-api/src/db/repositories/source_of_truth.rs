use std::path::PathBuf;

use rusqlite::{params, OptionalExtension};

use crate::db::{Database, DbError};
use crate::domain::ids::{DemandId, SourceOfTruthSnapshotId};
use crate::domain::source_of_truth::{SourceOfTruthSnapshot, SourceOfTruthStatus};

#[derive(Clone)]
pub struct SourceOfTruthRepository {
    db: Database,
}

impl SourceOfTruthRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn create_current(
        &self,
        demand_id: &DemandId,
        content_hash: &str,
    ) -> Result<SourceOfTruthSnapshot, DbError> {
        let snapshot_id = SourceOfTruthSnapshotId::generate();
        let snapshot_dir = PathBuf::from(format!(
            ".ai-dev/demands/{}/source-of-truth-snapshots/{}",
            demand_id.as_str(),
            snapshot_id.as_str()
        ));

        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let version = transaction.query_row(
                "SELECT COALESCE(MAX(version), 0) + 1
                 FROM source_of_truth_snapshots WHERE demand_id = ?1",
                params![demand_id.as_str()],
                |row| row.get::<_, i64>(0),
            )?;
            transaction.execute(
                "UPDATE source_of_truth_snapshots
                 SET status = 'superseded'
                 WHERE demand_id = ?1 AND status = 'current'",
                params![demand_id.as_str()],
            )?;
            transaction.execute(
                "INSERT INTO source_of_truth_snapshots
                 (id, demand_id, version, status, manifest_path, content_hash,
                  project_sot_path, prd_path, architecture_path, ui_spec_path,
                  test_plan_path, acceptance_path, decision_boundary_path, confirmed_at)
                 VALUES (?1, ?2, ?3, 'current', ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12,
                         CURRENT_TIMESTAMP)",
                params![
                    snapshot_id.as_str(),
                    demand_id.as_str(),
                    version,
                    path_text(snapshot_dir.join("manifest.json")),
                    content_hash,
                    path_text(snapshot_dir.join("PROJECT_SOURCE_OF_TRUTH.md")),
                    path_text(snapshot_dir.join("PRD.md")),
                    path_text(snapshot_dir.join("ARCHITECTURE.md")),
                    path_text(snapshot_dir.join("UI_SPEC.md")),
                    path_text(snapshot_dir.join("TEST_PLAN.md")),
                    path_text(snapshot_dir.join("ACCEPTANCE.md")),
                    path_text(snapshot_dir.join("DECISION_BOUNDARY.md")),
                ],
            )?;
            transaction.commit()?;
            Ok(version)
        })?;

        self.find(&snapshot_id)?.ok_or(DbError::NotFound)
    }

    pub fn find_current_for_demand(
        &self,
        demand_id: &DemandId,
    ) -> Result<Option<SourceOfTruthSnapshot>, DbError> {
        self.find_by("demand_id = ?1 AND status = 'current'", demand_id.as_str())
    }

    pub fn find(
        &self,
        snapshot_id: &SourceOfTruthSnapshotId,
    ) -> Result<Option<SourceOfTruthSnapshot>, DbError> {
        self.find_by("id = ?1", snapshot_id.as_str())
    }

    fn find_by(
        &self,
        predicate: &str,
        value: &str,
    ) -> Result<Option<SourceOfTruthSnapshot>, DbError> {
        self.db.with_connection(|connection| {
            let sql = format!(
                "SELECT id, demand_id, version, status, manifest_path, content_hash,
                        project_sot_path, prd_path, architecture_path, ui_spec_path,
                        test_plan_path, acceptance_path, decision_boundary_path
                 FROM source_of_truth_snapshots WHERE {predicate}"
            );
            connection
                .query_row(&sql, params![value], |row| {
                    Ok(SourceOfTruthSnapshot {
                        id: SourceOfTruthSnapshotId::new(row.get::<_, String>("id")?),
                        demand_id: DemandId::new(row.get::<_, String>("demand_id")?),
                        discovery_session_id: None,
                        policy: None,
                        version: row.get("version")?,
                        status: parse_status(&row.get::<_, String>("status")?),
                        content_hash: row.get("content_hash")?,
                        manifest_path: PathBuf::from(row.get::<_, String>("manifest_path")?),
                        project_source_of_truth_path: PathBuf::from(
                            row.get::<_, String>("project_sot_path")?,
                        ),
                        prd_path: PathBuf::from(row.get::<_, String>("prd_path")?),
                        architecture_path: PathBuf::from(
                            row.get::<_, String>("architecture_path")?,
                        ),
                        ui_spec_path: PathBuf::from(row.get::<_, String>("ui_spec_path")?),
                        test_plan_path: PathBuf::from(row.get::<_, String>("test_plan_path")?),
                        acceptance_path: PathBuf::from(row.get::<_, String>("acceptance_path")?),
                        decision_boundary_path: PathBuf::from(
                            row.get::<_, String>("decision_boundary_path")?,
                        ),
                    })
                })
                .optional()
                .map_err(DbError::from)
        })
    }
}

fn path_text(path: PathBuf) -> String {
    path.to_string_lossy().into_owned()
}

fn parse_status(status: &str) -> SourceOfTruthStatus {
    match status {
        "frozen" => SourceOfTruthStatus::Frozen,
        "current" => SourceOfTruthStatus::Current,
        "superseded" => SourceOfTruthStatus::Superseded,
        _ => SourceOfTruthStatus::Draft,
    }
}
