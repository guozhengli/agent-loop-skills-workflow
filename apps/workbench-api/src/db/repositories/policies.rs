use rusqlite::{params, OptionalExtension};
use serde_json::Value;

use crate::db::{Database, DbError};
use crate::domain::ids::{PolicyAcknowledgementId, PolicyPresentationAcknowledgementId, ProjectId};
use crate::domain::policy::{
    PolicyAcknowledgement, PolicyPresentationAcknowledgement, PolicyPresentationReference,
    PolicyReference, SystemLoopPolicy,
};
use crate::policies::presentation::PolicyPresentation;

#[derive(Clone)]
pub struct SystemLoopPolicyRepository {
    db: Database,
}

#[derive(Clone)]
pub struct SystemPolicyPresentationRepository {
    db: Database,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RegisteredPolicyPresentation {
    pub reference: PolicyPresentationReference,
    pub sections: Value,
    pub artifact_path: String,
}

impl SystemPolicyPresentationRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn upsert(&self, presentation: &PolicyPresentation) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            connection.execute(
                "INSERT INTO system_policy_presentations
                 (policy_id, policy_version, policy_hash, locale, presentation_version,
                  presentation_hash, sections_json, artifact_path)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(
                   policy_id, policy_version, policy_hash, locale, presentation_version,
                   presentation_hash
                 ) DO UPDATE SET
                   sections_json = excluded.sections_json,
                   artifact_path = excluded.artifact_path",
                params![
                    presentation.reference.policy_id,
                    presentation.reference.policy_version,
                    presentation.reference.policy_hash,
                    presentation.reference.locale,
                    presentation.reference.presentation_version,
                    presentation.reference.presentation_hash,
                    serde_json::to_string(&presentation.sections)?,
                    presentation.artifact_path,
                ],
            )?;
            Ok(())
        })
    }

    pub fn find(
        &self,
        reference: &PolicyPresentationReference,
    ) -> Result<Option<RegisteredPolicyPresentation>, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT sections_json, artifact_path
                     FROM system_policy_presentations
                     WHERE policy_id = ?1 AND policy_version = ?2 AND policy_hash = ?3
                       AND locale = ?4 AND presentation_version = ?5
                       AND presentation_hash = ?6",
                    params![
                        reference.policy_id,
                        reference.policy_version,
                        reference.policy_hash,
                        reference.locale,
                        reference.presentation_version,
                        reference.presentation_hash,
                    ],
                    |row| {
                        let sections_json: String = row.get(0)?;
                        let sections = serde_json::from_str(&sections_json).map_err(|error| {
                            rusqlite::Error::FromSqlConversionFailure(
                                0,
                                rusqlite::types::Type::Text,
                                Box::new(error),
                            )
                        })?;
                        Ok(RegisteredPolicyPresentation {
                            reference: reference.clone(),
                            sections,
                            artifact_path: row.get(1)?,
                        })
                    },
                )
                .optional()
                .map_err(DbError::from)
        })
    }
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

#[derive(Clone)]
pub struct PolicyPresentationAcknowledgementRepository {
    db: Database,
}

impl PolicyPresentationAcknowledgementRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn acknowledge(
        &self,
        project_id: &ProjectId,
        presentation: &PolicyPresentationReference,
    ) -> Result<PolicyPresentationAcknowledgement, DbError> {
        if let Some(existing) = self.find(project_id, presentation)? {
            return Ok(existing);
        }
        let acknowledgement = PolicyPresentationAcknowledgement {
            id: PolicyPresentationAcknowledgementId::generate(),
            project_id: project_id.clone(),
            presentation: presentation.clone(),
        };
        self.db.with_connection(|connection| {
            connection.execute(
                "INSERT INTO project_policy_presentation_acknowledgements
                 (id, project_id, policy_id, policy_version, policy_hash, locale,
                  presentation_version, presentation_hash)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    acknowledgement.id.as_str(),
                    acknowledgement.project_id.as_str(),
                    acknowledgement.presentation.policy_id,
                    acknowledgement.presentation.policy_version,
                    acknowledgement.presentation.policy_hash,
                    acknowledgement.presentation.locale,
                    acknowledgement.presentation.presentation_version,
                    acknowledgement.presentation.presentation_hash,
                ],
            )?;
            Ok(())
        })?;
        Ok(acknowledgement)
    }

    pub fn find(
        &self,
        project_id: &ProjectId,
        presentation: &PolicyPresentationReference,
    ) -> Result<Option<PolicyPresentationAcknowledgement>, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT id FROM project_policy_presentation_acknowledgements
                     WHERE project_id = ?1 AND policy_id = ?2 AND policy_version = ?3
                       AND policy_hash = ?4 AND locale = ?5
                       AND presentation_version = ?6 AND presentation_hash = ?7",
                    params![
                        project_id.as_str(),
                        presentation.policy_id,
                        presentation.policy_version,
                        presentation.policy_hash,
                        presentation.locale,
                        presentation.presentation_version,
                        presentation.presentation_hash,
                    ],
                    |row| {
                        Ok(PolicyPresentationAcknowledgement {
                            id: PolicyPresentationAcknowledgementId::new(row.get::<_, String>(0)?),
                            project_id: project_id.clone(),
                            presentation: presentation.clone(),
                        })
                    },
                )
                .optional()
                .map_err(DbError::from)
        })
    }
}
