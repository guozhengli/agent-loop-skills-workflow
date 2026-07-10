use rusqlite::{params, OptionalExtension};

use crate::db::{Database, DbError};
use crate::domain::ids::{PolicyAcknowledgementId, ProjectId};
use crate::domain::policy::{PolicyAcknowledgement, PolicyReference, SystemLoopPolicy};

#[derive(Clone)]
pub struct SystemLoopPolicyRepository {
    db: Database,
}

impl SystemLoopPolicyRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn upsert(&self, policy: &SystemLoopPolicy) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            connection.execute(
                "INSERT INTO system_loop_policies
                 (policy_id, version, content_hash, definition_json, contract_path, status)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'active')
                 ON CONFLICT(policy_id, version, content_hash) DO UPDATE SET
                   definition_json = excluded.definition_json,
                   contract_path = excluded.contract_path",
                params![
                    policy.policy_id,
                    policy.version,
                    policy.content_hash,
                    policy.definition_json,
                    policy.contract_path
                ],
            )?;
            Ok(())
        })
    }
}

#[derive(Clone)]
pub struct PolicyAcknowledgementRepository {
    db: Database,
}

impl PolicyAcknowledgementRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn acknowledge(
        &self,
        project_id: &ProjectId,
        policy: &PolicyReference,
    ) -> Result<PolicyAcknowledgement, DbError> {
        let existing = self.find(project_id, policy)?;
        if let Some(acknowledgement) = existing {
            return Ok(acknowledgement);
        }

        let acknowledgement = PolicyAcknowledgement {
            id: PolicyAcknowledgementId::generate(),
            project_id: project_id.clone(),
            policy: policy.clone(),
        };

        self.db.with_connection(|connection| {
            connection.execute(
                "INSERT INTO project_policy_acknowledgements
                 (id, project_id, policy_id, policy_version, policy_hash)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    acknowledgement.id.as_str(),
                    acknowledgement.project_id.as_str(),
                    acknowledgement.policy.policy_id,
                    acknowledgement.policy.version,
                    acknowledgement.policy.content_hash
                ],
            )?;
            Ok(())
        })?;

        Ok(acknowledgement)
    }

    pub fn find(
        &self,
        project_id: &ProjectId,
        policy: &PolicyReference,
    ) -> Result<Option<PolicyAcknowledgement>, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT id FROM project_policy_acknowledgements
                     WHERE project_id = ?1 AND policy_id = ?2
                       AND policy_version = ?3 AND policy_hash = ?4",
                    params![
                        project_id.as_str(),
                        policy.policy_id,
                        policy.version,
                        policy.content_hash
                    ],
                    |row| {
                        Ok(PolicyAcknowledgement {
                            id: PolicyAcknowledgementId::new(row.get::<_, String>(0)?),
                            project_id: project_id.clone(),
                            policy: policy.clone(),
                        })
                    },
                )
                .optional()
                .map_err(DbError::from)
        })
    }
}
