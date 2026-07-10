use rusqlite::params;

use crate::db::repositories::PolicyAcknowledgementRepository;
use crate::db::{Database, DbError};
use crate::domain::discovery::{DiscoverySession, DiscoverySessionStatus};
use crate::domain::ids::{DemandId, DiscoverySessionId, ProjectId};
use crate::domain::policy::PolicyReference;

#[derive(Clone)]
pub struct DiscoverySessionRepository {
    db: Database,
}

impl DiscoverySessionRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn create(
        &self,
        project_id: &ProjectId,
        demand_id: &DemandId,
        policy: &PolicyReference,
    ) -> Result<DiscoverySession, DbError> {
        let demand_belongs_to_project = self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT EXISTS(
                       SELECT 1 FROM demands WHERE id = ?1 AND project_id = ?2
                     )",
                    params![demand_id.as_str(), project_id.as_str()],
                    |row| row.get::<_, bool>(0),
                )
                .map_err(DbError::from)
        })?;
        if !demand_belongs_to_project {
            return Err(DbError::ContextMismatch);
        }

        let acknowledgements = PolicyAcknowledgementRepository::new(self.db.clone());
        let acknowledgement = acknowledgements
            .find(project_id, policy)?
            .ok_or(DbError::PolicyNotAcknowledged)?;

        let session = DiscoverySession {
            id: DiscoverySessionId::generate(),
            project_id: project_id.clone(),
            demand_id: demand_id.clone(),
            policy_id: policy.policy_id.clone(),
            policy_version: policy.version.clone(),
            policy_hash: policy.content_hash.clone(),
            acknowledgement_id: acknowledgement.id,
            status: DiscoverySessionStatus::Created,
            no_progress_count: 0,
        };

        self.db.with_connection(|connection| {
            connection.execute(
                "INSERT INTO discovery_sessions
                 (id, project_id, demand_id, policy_id, policy_version, policy_hash,
                  acknowledgement_id, status, no_progress_count)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'created', 0)",
                params![
                    session.id.as_str(),
                    session.project_id.as_str(),
                    session.demand_id.as_str(),
                    session.policy_id,
                    session.policy_version,
                    session.policy_hash,
                    session.acknowledgement_id.as_str()
                ],
            )?;
            Ok(())
        })?;

        Ok(session)
    }
}
