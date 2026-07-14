use rusqlite::{params, OptionalExtension};

use crate::db::{Database, DbError};
use crate::domain::discovery::{
    ConfirmationRecord, ConfirmationSubject, DiscoveryCheckpoint, DiscoveryDecisionRecord,
    DiscoveryDomain, DiscoveryDomainResolution, DiscoveryDomainState, DiscoveryDomainStatus,
    DiscoveryInteraction, DiscoveryInteractionInput, DiscoveryReadinessGate,
    DiscoveryReadinessGateState, DiscoverySession, DiscoverySessionStatus,
    REQUIRED_DISCOVERY_DOMAINS, REQUIRED_READINESS_GATES,
};
use crate::domain::ids::{
    ConfirmationRecordId, DecisionId, DemandId, DiscoveryEvidenceId, DiscoveryInteractionId,
    DiscoverySessionId, PolicyAcknowledgementId, PolicyPresentationAcknowledgementId, ProjectId,
};
use crate::domain::policy::{PolicyPresentationReference, PolicyReference};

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
        presentation: &PolicyPresentationReference,
    ) -> Result<DiscoverySession, DbError> {
        let session = DiscoverySession {
            id: DiscoverySessionId::generate(),
            project_id: project_id.clone(),
            demand_id: demand_id.clone(),
            policy_id: policy.policy_id.clone(),
            policy_version: policy.version.clone(),
            policy_hash: policy.content_hash.clone(),
            acknowledgement_id: PolicyAcknowledgementId::new(""),
            presentation: Some(presentation.clone()),
            presentation_acknowledgement_id: None,
            status: DiscoverySessionStatus::Created,
            resume_status: None,
            no_progress_count: 0,
        };

        let acknowledgement_id = self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let demand_belongs_to_project = transaction.query_row(
                "SELECT EXISTS(
                   SELECT 1 FROM demands WHERE id = ?1 AND project_id = ?2
                 )",
                params![demand_id.as_str(), project_id.as_str()],
                |row| row.get::<_, bool>(0),
            )?;
            if !demand_belongs_to_project {
                return Err(DbError::ContextMismatch);
            }

            let active_session_exists = transaction.query_row(
                "SELECT EXISTS(
                   SELECT 1 FROM discovery_sessions
                   WHERE demand_id = ?1
                     AND status NOT IN ('completed', 'cancelled', 'policy_violation')
                 )",
                params![demand_id.as_str()],
                |row| row.get::<_, bool>(0),
            )?;
            if active_session_exists {
                return Err(DbError::ActiveDiscoveryExists);
            }

            let acknowledgement_id = transaction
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
                    |row| row.get::<_, String>(0),
                )
                .optional()?
                .ok_or(DbError::PolicyNotAcknowledged)?;
            let presentation_acknowledgement_id = transaction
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
                    |row| row.get::<_, String>(0),
                )
                .optional()?
                .ok_or(DbError::PolicyPresentationNotAcknowledged)?;

            transaction.execute(
                "INSERT INTO discovery_sessions
                 (id, project_id, demand_id, policy_id, policy_version, policy_hash,
                  acknowledgement_id, presentation_locale, presentation_version,
                  presentation_hash, presentation_acknowledgement_id, status, no_progress_count)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'created', 0)",
                params![
                    session.id.as_str(),
                    session.project_id.as_str(),
                    session.demand_id.as_str(),
                    session.policy_id,
                    session.policy_version,
                    session.policy_hash,
                    acknowledgement_id,
                    presentation.locale,
                    presentation.presentation_version,
                    presentation.presentation_hash,
                    presentation_acknowledgement_id,
                ],
            )?;

            for domain in REQUIRED_DISCOVERY_DOMAINS {
                transaction.execute(
                    "INSERT INTO discovery_domain_statuses
                     (session_id, domain, status, focused_attempts)
                     VALUES (?1, ?2, 'unresolved', 0)",
                    params![session.id.as_str(), domain.as_str()],
                )?;
            }

            for gate in REQUIRED_READINESS_GATES {
                transaction.execute(
                    "INSERT INTO discovery_readiness_gates
                     (session_id, gate, passed) VALUES (?1, ?2, 0)",
                    params![session.id.as_str(), gate.as_str()],
                )?;
            }

            transaction.execute(
                "INSERT INTO confirmation_records
                 (id, project_id, demand_id, session_id, checkpoint, subject_type,
                  subject_id, subject_hash, confirmed_by)
                 VALUES (?1, ?2, ?3, ?4, 'policy_acknowledgement',
                         'system_loop_policy', ?5, ?6, 'user')",
                params![
                    ConfirmationRecordId::generate().as_str(),
                    project_id.as_str(),
                    demand_id.as_str(),
                    session.id.as_str(),
                    format!("{}@{}", policy.policy_id, policy.version),
                    policy.content_hash
                ],
            )?;
            transaction.execute(
                "UPDATE demands
                 SET status = 'discovering', updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?1",
                params![demand_id.as_str()],
            )?;
            transaction.commit()?;
            Ok((acknowledgement_id, presentation_acknowledgement_id))
        })?;

        Ok(DiscoverySession {
            acknowledgement_id: PolicyAcknowledgementId::new(acknowledgement_id.0),
            presentation_acknowledgement_id: Some(PolicyPresentationAcknowledgementId::new(
                acknowledgement_id.1,
            )),
            ..session
        })
    }

    pub fn find(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<Option<DiscoverySession>, DbError> {
        self.find_by("id = ?1", session_id.as_str())
    }

    pub fn find_latest_for_demand(
        &self,
        demand_id: &DemandId,
    ) -> Result<Option<DiscoverySession>, DbError> {
        self.find_by(
            "demand_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT 1",
            demand_id.as_str(),
        )
    }

    pub fn is_change_intake_origin(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<bool, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT origin_change_intake_id IS NOT NULL
                     FROM discovery_sessions WHERE id = ?1",
                    [session_id.as_str()],
                    |row| row.get::<_, bool>(0),
                )
                .optional()
                .map(|value| value.unwrap_or(false))
                .map_err(DbError::from)
        })
    }

    pub fn origin_change_intake_id(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<Option<crate::domain::ids::ChangeIntakeSessionId>, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT origin_change_intake_id FROM discovery_sessions WHERE id = ?1",
                    [session_id.as_str()],
                    |row| row.get::<_, Option<String>>(0),
                )
                .optional()
                .map(|value| {
                    value
                        .flatten()
                        .map(crate::domain::ids::ChangeIntakeSessionId::new)
                })
                .map_err(DbError::from)
        })
    }

    fn find_by(&self, predicate: &str, value: &str) -> Result<Option<DiscoverySession>, DbError> {
        self.db.with_connection(|connection| {
            let sql = format!(
                "SELECT id, project_id, demand_id, policy_id, policy_version,
                        policy_hash, acknowledgement_id, status, resume_status,
                        no_progress_count, presentation_locale, presentation_version,
                        presentation_hash, presentation_acknowledgement_id
                 FROM discovery_sessions WHERE {predicate}"
            );
            connection
                .query_row(&sql, params![value], |row| {
                    let resume_status: Option<String> = row.get("resume_status")?;
                    Ok(DiscoverySession {
                        id: DiscoverySessionId::new(row.get::<_, String>("id")?),
                        project_id: ProjectId::new(row.get::<_, String>("project_id")?),
                        demand_id: DemandId::new(row.get::<_, String>("demand_id")?),
                        policy_id: row.get("policy_id")?,
                        policy_version: row.get("policy_version")?,
                        policy_hash: row.get("policy_hash")?,
                        acknowledgement_id: PolicyAcknowledgementId::new(
                            row.get::<_, String>("acknowledgement_id")?,
                        ),
                        presentation: match (
                            row.get::<_, Option<String>>("presentation_locale")?,
                            row.get::<_, Option<String>>("presentation_version")?,
                            row.get::<_, Option<String>>("presentation_hash")?,
                        ) {
                            (Some(locale), Some(presentation_version), Some(presentation_hash)) => {
                                Some(PolicyPresentationReference {
                                    policy_id: row.get("policy_id")?,
                                    policy_version: row.get("policy_version")?,
                                    policy_hash: row.get("policy_hash")?,
                                    locale,
                                    presentation_version,
                                    presentation_hash,
                                })
                            }
                            _ => None,
                        },
                        presentation_acknowledgement_id: row
                            .get::<_, Option<String>>("presentation_acknowledgement_id")?
                            .map(PolicyPresentationAcknowledgementId::new),
                        status: DiscoverySessionStatus::parse(&row.get::<_, String>("status")?),
                        resume_status: resume_status
                            .map(|status| DiscoverySessionStatus::parse(&status)),
                        no_progress_count: row.get("no_progress_count")?,
                    })
                })
                .optional()
                .map_err(DbError::from)
        })
    }

    pub fn rollback_creation(
        &self,
        session_id: &DiscoverySessionId,
        demand_id: &DemandId,
        previous_demand_status: &str,
    ) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            transaction.execute(
                "DELETE FROM discovery_sessions WHERE id = ?1",
                params![session_id.as_str()],
            )?;
            transaction.execute(
                "UPDATE demands
                 SET status = ?1, updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?2",
                params![previous_demand_status, demand_id.as_str()],
            )?;
            transaction.commit()?;
            Ok(())
        })
    }

    pub fn set_status(
        &self,
        session_id: &DiscoverySessionId,
        status: DiscoverySessionStatus,
        resume_status: Option<DiscoverySessionStatus>,
    ) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            let changed = connection.execute(
                "UPDATE discovery_sessions
                 SET status = ?1, resume_status = ?2,
                     completed_at = CASE WHEN ?1 = 'completed' THEN CURRENT_TIMESTAMP ELSE completed_at END
                 WHERE id = ?3",
                params![
                    status.as_str(),
                    resume_status.map(DiscoverySessionStatus::as_str),
                    session_id.as_str()
                ],
            )?;
            if changed == 0 {
                return Err(DbError::NotFound);
            }
            Ok(())
        })
    }

    pub fn domain_states(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<Vec<DiscoveryDomainState>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT domain, status, reason, focused_attempts
                 FROM discovery_domain_statuses
                 WHERE session_id = ?1 ORDER BY rowid",
            )?;
            let rows = statement.query_map(params![session_id.as_str()], |row| {
                let domain_text: String = row.get("domain")?;
                Ok(DiscoveryDomainState {
                    session_id: session_id.clone(),
                    domain: DiscoveryDomain::parse(&domain_text).ok_or_else(|| {
                        rusqlite::Error::InvalidColumnType(
                            0,
                            "domain".to_string(),
                            rusqlite::types::Type::Text,
                        )
                    })?,
                    status: DiscoveryDomainStatus::parse(&row.get::<_, String>("status")?),
                    reason: row.get("reason")?,
                    focused_attempts: row.get("focused_attempts")?,
                })
            })?;
            rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
        })
    }

    pub fn resolve_domain(
        &self,
        session: &DiscoverySession,
        domain: DiscoveryDomain,
        resolution: &DiscoveryDomainResolution,
    ) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let changed = transaction.execute(
                "UPDATE discovery_domain_statuses
                 SET status = ?1, reason = ?2, focused_attempts = 0,
                     updated_at = CURRENT_TIMESTAMP
                 WHERE session_id = ?3 AND domain = ?4",
                params![
                    resolution.status.as_str(),
                    resolution.reason,
                    session.id.as_str(),
                    domain.as_str()
                ],
            )?;
            if changed == 0 {
                return Err(DbError::NotFound);
            }
            if resolution.status == DiscoveryDomainStatus::BlockedForUserDecision {
                transaction.execute(
                    "UPDATE discovery_sessions
                     SET status = 'blocked', resume_status = ?1 WHERE id = ?2",
                    params![session.status.as_str(), session.id.as_str()],
                )?;
                transaction.execute(
                    "INSERT INTO decisions
                     (id, project_id, demand_id, discovery_session_id, status,
                      reason, question, options_json)
                     VALUES (?1, ?2, ?3, ?4, 'open', ?5, ?6, ?7)",
                    params![
                        DecisionId::generate().as_str(),
                        session.project_id.as_str(),
                        session.demand_id.as_str(),
                        session.id.as_str(),
                        resolution.reason,
                        format!("What decision resolves the {} domain?", domain.as_str()),
                        r#"["provide_decision","mark_not_applicable","cancel_demand"]"#
                    ],
                )?;
            }
            transaction.commit()?;
            Ok(())
        })
    }

    pub fn all_domains_ready(&self, session_id: &DiscoverySessionId) -> Result<bool, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT COUNT(*) = ?2 AND
                            SUM(CASE WHEN status IN ('confirmed', 'not_applicable_with_reason')
                                     THEN 1 ELSE 0 END) = ?2
                     FROM discovery_domain_statuses WHERE session_id = ?1",
                    params![session_id.as_str(), REQUIRED_DISCOVERY_DOMAINS.len() as i64],
                    |row| row.get::<_, bool>(0),
                )
                .map_err(DbError::from)
        })
    }

    pub fn readiness_gates(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<Vec<DiscoveryReadinessGateState>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT gate, passed, evidence_summary
                 FROM discovery_readiness_gates
                 WHERE session_id = ?1 ORDER BY rowid",
            )?;
            let rows = statement.query_map(params![session_id.as_str()], |row| {
                let gate_text: String = row.get("gate")?;
                Ok(DiscoveryReadinessGateState {
                    session_id: session_id.clone(),
                    gate: DiscoveryReadinessGate::parse(&gate_text).ok_or_else(|| {
                        rusqlite::Error::InvalidColumnType(
                            0,
                            "gate".to_string(),
                            rusqlite::types::Type::Text,
                        )
                    })?,
                    passed: row.get::<_, i64>("passed")? == 1,
                    evidence_summary: row.get("evidence_summary")?,
                })
            })?;
            rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
        })
    }

    pub fn record_readiness_gate(
        &self,
        session_id: &DiscoverySessionId,
        gate: DiscoveryReadinessGate,
        evidence_summary: &str,
    ) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            let changed = connection.execute(
                "UPDATE discovery_readiness_gates
                 SET passed = 1, evidence_summary = ?1, updated_at = CURRENT_TIMESTAMP
                 WHERE session_id = ?2 AND gate = ?3",
                params![evidence_summary, session_id.as_str(), gate.as_str()],
            )?;
            if changed == 0 {
                return Err(DbError::NotFound);
            }
            Ok(())
        })
    }

    pub fn all_readiness_gates_pass(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<bool, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT COUNT(*) = ?2 AND SUM(passed) = ?2
                     FROM discovery_readiness_gates WHERE session_id = ?1",
                    params![session_id.as_str(), REQUIRED_READINESS_GATES.len() as i64],
                    |row| row.get::<_, bool>(0),
                )
                .map_err(DbError::from)
        })
    }

    pub fn has_confirmation(
        &self,
        session_id: &DiscoverySessionId,
        checkpoint: DiscoveryCheckpoint,
    ) -> Result<bool, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT EXISTS(
                       SELECT 1 FROM confirmation_records
                       WHERE session_id = ?1 AND checkpoint = ?2
                     )",
                    params![session_id.as_str(), checkpoint.as_str()],
                    |row| row.get::<_, bool>(0),
                )
                .map_err(DbError::from)
        })
    }

    pub fn find_confirmation(
        &self,
        session_id: &DiscoverySessionId,
        checkpoint: DiscoveryCheckpoint,
    ) -> Result<Option<ConfirmationRecord>, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT id, subject_type, subject_id, subject_hash
                     FROM confirmation_records
                     WHERE session_id = ?1 AND checkpoint = ?2
                     ORDER BY confirmed_at DESC, rowid DESC LIMIT 1",
                    params![session_id.as_str(), checkpoint.as_str()],
                    |row| {
                        Ok(ConfirmationRecord {
                            id: ConfirmationRecordId::new(row.get::<_, String>("id")?),
                            session_id: session_id.clone(),
                            checkpoint,
                            subject_type: row.get("subject_type")?,
                            subject_id: row.get("subject_id")?,
                            subject_hash: row.get("subject_hash")?,
                        })
                    },
                )
                .optional()
                .map_err(DbError::from)
        })
    }

    pub fn record_confirmation(
        &self,
        session: &DiscoverySession,
        checkpoint: DiscoveryCheckpoint,
        subject: &ConfirmationSubject,
    ) -> Result<ConfirmationRecord, DbError> {
        let record = ConfirmationRecord {
            id: ConfirmationRecordId::generate(),
            session_id: session.id.clone(),
            checkpoint,
            subject_type: subject.subject_type.clone(),
            subject_id: subject.subject_id.clone(),
            subject_hash: subject.subject_hash.clone(),
        };
        self.db.with_connection(|connection| {
            connection.execute(
                "INSERT INTO confirmation_records
                 (id, project_id, demand_id, session_id, checkpoint, subject_type,
                  subject_id, subject_hash, confirmed_by)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'user')",
                params![
                    record.id.as_str(),
                    session.project_id.as_str(),
                    session.demand_id.as_str(),
                    session.id.as_str(),
                    checkpoint.as_str(),
                    record.subject_type,
                    record.subject_id,
                    record.subject_hash
                ],
            )?;
            Ok(())
        })?;
        Ok(record)
    }

    pub fn confirmation_count(
        &self,
        session_id: &DiscoverySessionId,
        checkpoint: DiscoveryCheckpoint,
    ) -> Result<i64, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT COUNT(*) FROM confirmation_records
                     WHERE session_id = ?1 AND checkpoint = ?2",
                    params![session_id.as_str(), checkpoint.as_str()],
                    |row| row.get(0),
                )
                .map_err(DbError::from)
        })
    }

    pub fn record_interaction(
        &self,
        session: &DiscoverySession,
        input: &DiscoveryInteractionInput,
        max_focused_attempts: i64,
        max_no_progress_interactions: i64,
    ) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let sequence = transaction.query_row(
                "SELECT COALESCE(MAX(sequence), 0) + 1
                 FROM discovery_interactions WHERE session_id = ?1",
                params![session.id.as_str()],
                |row| row.get::<_, i64>(0),
            )?;
            transaction.execute(
                "INSERT INTO discovery_interactions
                 (id, session_id, sequence, interaction_type, domain, body_json, made_progress)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    DiscoveryInteractionId::generate().as_str(),
                    session.id.as_str(),
                    sequence,
                    input.interaction_type,
                    input.domain.map(DiscoveryDomain::as_str),
                    serde_json::to_string(&input.body)?,
                    i64::from(input.made_progress)
                ],
            )?;

            let no_progress_count = if input.made_progress {
                0
            } else {
                session.no_progress_count + 1
            };
            transaction.execute(
                "UPDATE discovery_sessions SET no_progress_count = ?1 WHERE id = ?2",
                params![no_progress_count, session.id.as_str()],
            )?;

            let mut domain_attempts = 0;
            if let Some(domain) = input.domain {
                domain_attempts = if input.made_progress {
                    0
                } else {
                    transaction.query_row(
                        "SELECT focused_attempts + 1 FROM discovery_domain_statuses
                         WHERE session_id = ?1 AND domain = ?2",
                        params![session.id.as_str(), domain.as_str()],
                        |row| row.get::<_, i64>(0),
                    )?
                };
                transaction.execute(
                    "UPDATE discovery_domain_statuses
                     SET focused_attempts = ?1, updated_at = CURRENT_TIMESTAMP
                     WHERE session_id = ?2 AND domain = ?3",
                    params![domain_attempts, session.id.as_str(), domain.as_str()],
                )?;
            }

            if no_progress_count >= max_no_progress_interactions
                || domain_attempts >= max_focused_attempts
            {
                let reason = if domain_attempts >= max_focused_attempts {
                    format!(
                        "The critical domain {} remained unresolved after {max_focused_attempts} focused attempts.",
                        input
                            .domain
                            .expect("domain exists when attempts reach threshold")
                            .as_str()
                    )
                } else {
                    format!(
                        "{max_no_progress_interactions} consecutive interactions did not reduce critical unknowns."
                    )
                };
                if let Some(domain) = input.domain {
                    transaction.execute(
                        "UPDATE discovery_domain_statuses
                         SET status = 'blocked_for_user_decision', reason = ?1,
                             updated_at = CURRENT_TIMESTAMP
                         WHERE session_id = ?2 AND domain = ?3",
                        params![reason, session.id.as_str(), domain.as_str()],
                    )?;
                }
                transaction.execute(
                    "UPDATE discovery_sessions
                     SET status = 'blocked', resume_status = ?1
                     WHERE id = ?2",
                    params![session.status.as_str(), session.id.as_str()],
                )?;
                transaction.execute(
                    "INSERT INTO decisions
                     (id, project_id, demand_id, discovery_session_id, status,
                      reason, question, options_json)
                     VALUES (?1, ?2, ?3, ?4, 'open', ?5, ?6, ?7)",
                    params![
                        DecisionId::generate().as_str(),
                        session.project_id.as_str(),
                        session.demand_id.as_str(),
                        session.id.as_str(),
                        reason,
                        "How should discovery proceed?",
                        r#"["provide_decision","defer_domain","cancel_demand"]"#
                    ],
                )?;
            }

            transaction.commit()?;
            Ok(())
        })
    }

    pub fn interactions(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<Vec<DiscoveryInteraction>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, sequence, interaction_type, domain, body_json, made_progress
                 FROM discovery_interactions WHERE session_id = ?1 ORDER BY sequence",
            )?;
            let rows = statement.query_map(params![session_id.as_str()], |row| {
                let domain = row
                    .get::<_, Option<String>>("domain")?
                    .and_then(|value| DiscoveryDomain::parse(&value));
                let body_json: String = row.get("body_json")?;
                Ok(DiscoveryInteraction {
                    id: DiscoveryInteractionId::new(row.get::<_, String>("id")?),
                    session_id: session_id.clone(),
                    sequence: row.get("sequence")?,
                    interaction_type: row.get("interaction_type")?,
                    body: serde_json::from_str(&body_json).map_err(|error| {
                        rusqlite::Error::FromSqlConversionFailure(
                            0,
                            rusqlite::types::Type::Text,
                            Box::new(error),
                        )
                    })?,
                    domain,
                    made_progress: row.get::<_, i64>("made_progress")? == 1,
                })
            })?;
            rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
        })
    }

    pub fn record_policy_violation(
        &self,
        session: &DiscoverySession,
        operation: &str,
    ) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            transaction.execute(
                "UPDATE discovery_sessions
                 SET status = 'policy_violation', resume_status = NULL
                 WHERE id = ?1",
                params![session.id.as_str()],
            )?;
            transaction.execute(
                "INSERT INTO decisions
                 (id, project_id, demand_id, discovery_session_id, status,
                  reason, question, options_json)
                 VALUES (?1, ?2, ?3, ?4, 'open', ?5, ?6, '[]')",
                params![
                    DecisionId::generate().as_str(),
                    session.project_id.as_str(),
                    session.demand_id.as_str(),
                    session.id.as_str(),
                    format!("Discovery attempted forbidden operation: {operation}"),
                    "Review the policy violation before starting another discovery session."
                ],
            )?;
            transaction.commit()?;
            Ok(())
        })
    }

    pub fn open_decision_count(&self, session_id: &DiscoverySessionId) -> Result<i64, DbError> {
        self.decision_count(session_id, "open")
    }

    pub fn resolved_decision_count(&self, session_id: &DiscoverySessionId) -> Result<i64, DbError> {
        self.decision_count(session_id, "resolved")
    }

    fn decision_count(
        &self,
        session_id: &DiscoverySessionId,
        status: &str,
    ) -> Result<i64, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT COUNT(*) FROM decisions
                     WHERE discovery_session_id = ?1 AND status = ?2",
                    params![session_id.as_str(), status],
                    |row| row.get(0),
                )
                .map_err(DbError::from)
        })
    }

    pub fn decisions(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<Vec<DiscoveryDecisionRecord>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT status, reason, question, resolution
                 FROM decisions WHERE discovery_session_id = ?1 ORDER BY created_at, id",
            )?;
            let rows = statement.query_map(params![session_id.as_str()], |row| {
                Ok(DiscoveryDecisionRecord {
                    status: row.get("status")?,
                    reason: row.get("reason")?,
                    question: row.get("question")?,
                    resolution: row.get("resolution")?,
                })
            })?;
            rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
        })
    }

    pub fn resolve_blocker(
        &self,
        session: &DiscoverySession,
        domain_resolution: Option<(DiscoveryDomain, DiscoveryDomainResolution)>,
        resolution: &str,
    ) -> Result<(), DbError> {
        let resume_status = session
            .resume_status
            .ok_or(DbError::InvalidDiscoveryTransition)?;
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            if let Some((domain, domain_resolution)) = domain_resolution {
                transaction.execute(
                    "UPDATE discovery_domain_statuses
                     SET status = ?1, reason = ?2, focused_attempts = 0,
                         updated_at = CURRENT_TIMESTAMP
                     WHERE session_id = ?3 AND domain = ?4",
                    params![
                        domain_resolution.status.as_str(),
                        domain_resolution.reason,
                        session.id.as_str(),
                        domain.as_str()
                    ],
                )?;
            }
            let resolved = transaction.execute(
                "UPDATE decisions
                 SET status = 'resolved', resolution = ?1, resolved_at = CURRENT_TIMESTAMP
                 WHERE discovery_session_id = ?2 AND status = 'open'",
                params![resolution, session.id.as_str()],
            )?;
            if resolved == 0 {
                return Err(DbError::DiscoveryGateNotSatisfied);
            }
            transaction.execute(
                "UPDATE discovery_sessions
                 SET status = ?1, resume_status = NULL, no_progress_count = 0
                 WHERE id = ?2 AND status = 'blocked'",
                params![resume_status.as_str(), session.id.as_str()],
            )?;
            transaction.commit()?;
            Ok(())
        })
    }

    pub fn record_evidence(
        &self,
        session_id: &DiscoverySessionId,
        kind: &str,
        summary: &str,
        metadata: &serde_json::Value,
    ) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            connection.execute(
                "INSERT INTO discovery_evidence
                 (id, session_id, kind, summary, metadata_json)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    DiscoveryEvidenceId::generate().as_str(),
                    session_id.as_str(),
                    kind,
                    summary,
                    serde_json::to_string(metadata)?
                ],
            )?;
            Ok(())
        })
    }

    pub fn evidence_count(&self, session_id: &DiscoverySessionId) -> Result<i64, DbError> {
        self.evidence_count_by_kind(session_id, None)
    }

    pub fn evidence_count_by_kind(
        &self,
        session_id: &DiscoverySessionId,
        kind: Option<&str>,
    ) -> Result<i64, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT COUNT(*) FROM discovery_evidence
                     WHERE session_id = ?1 AND (?2 IS NULL OR kind = ?2)",
                    params![session_id.as_str(), kind],
                    |row| row.get(0),
                )
                .map_err(DbError::from)
        })
    }
}
