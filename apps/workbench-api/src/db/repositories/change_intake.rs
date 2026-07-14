use rusqlite::{params, OptionalExtension, Row, Transaction, TransactionBehavior};
use serde_json::Value;

use crate::change_intake_authority::{
    authority_digest_in_transaction, committed_authority_digest_in_transaction,
};
use crate::db::{Database, DbError};
use crate::domain::change_intake::{
    ChangeIntakeConfirmation, ChangeIntakeInteraction, ChangeIntakeProposal, ChangeIntakeRecord,
    ChangeIntakeSession, ChangeIntakeStage, ChangeIntakeStatus, ChangeRoute,
    CurrentDeliveryDisposition, MaterializationIntent, MaterializationIntentStatus,
    NewChangeIntakeConfirmation, NewChangeIntakeRecord, NewChangeIntakeSession,
    NewMaterializationIntent,
};
use crate::domain::ids::{
    AcceptanceId, ChangeIntakeConfirmationId, ChangeIntakeInteractionId,
    ChangeIntakeMaterializationIntentId, ChangeIntakeProposalId, ChangeIntakeRecordId,
    ChangeIntakeSessionId, DemandId, LoopContractId, PolicyAcknowledgementId,
    PolicyPresentationAcknowledgementId, ProjectId, RunId, SourceOfTruthSnapshotId, TaskId,
};
use crate::domain::policy::{PolicyPresentationReference, PolicyReference};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletedMaterializationReconciliation {
    Committed,
    Blocked,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MaterializationRecoveryCandidate {
    Valid(Box<MaterializationIntent>),
    Malformed {
        id: ChangeIntakeMaterializationIntentId,
        session_id: ChangeIntakeSessionId,
        status: MaterializationIntentStatus,
        state_revision: i64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MalformedMaterializationReconciliation {
    InProgress,
    Failed,
    Blocked,
}

#[derive(Clone)]
pub struct ChangeIntakeRepository {
    db: Database,
}

impl ChangeIntakeRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn create_session(
        &self,
        input: &NewChangeIntakeSession,
    ) -> Result<ChangeIntakeSession, DbError> {
        self.db.with_connection(|connection| {
            connection.execute(
                "INSERT INTO change_intake_sessions
                 (id, project_id, demand_id, acceptance_id, run_id, task_id, loop_contract_id,
                  source_snapshot_id, restarts_session_id, policy_id, policy_version, policy_hash,
                  policy_acknowledgement_id, presentation_locale, presentation_version,
                  presentation_hash, presentation_acknowledgement_id, status, stage, context_hash,
                  clarification_json, state_revision, draft_path)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                         ?15, ?16, ?17, 'created', 'load_context', ?18, '{}', 0, ?19)",
                params![
                    input.id.as_str(),
                    input.project_id.as_str(),
                    input.demand_id.as_str(),
                    input.acceptance_id.as_str(),
                    input.run_id.as_str(),
                    input.task_id.as_str(),
                    input.loop_contract_id.as_str(),
                    input.source_snapshot_id.as_str(),
                    input.restarts_session_id.as_ref().map(|id| id.as_str()),
                    input.policy.policy_id,
                    input.policy.version,
                    input.policy.content_hash,
                    input.policy_acknowledgement_id.as_str(),
                    input.presentation.locale,
                    input.presentation.presentation_version,
                    input.presentation.presentation_hash,
                    input.presentation_acknowledgement_id.as_str(),
                    input.context_hash,
                    input.draft_path,
                ],
            )?;
            find_session(connection, &input.id)?.ok_or(DbError::NotFound)
        })
    }

    pub fn find_session(
        &self,
        session_id: &ChangeIntakeSessionId,
    ) -> Result<Option<ChangeIntakeSession>, DbError> {
        self.db
            .with_connection(|connection| find_session(connection, session_id))
    }

    pub fn find_active_for_demand(
        &self,
        demand_id: &DemandId,
    ) -> Result<Option<ChangeIntakeSession>, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT * FROM change_intake_sessions
                     WHERE demand_id = ?1 AND status IN (
                       'created', 'clarifying', 'assessing', 'awaiting_route_confirmation',
                       'materializing', 'materialization_failed', 'blocked', 'paused'
                     )",
                    [demand_id.as_str()],
                    map_change_intake_session,
                )
                .optional()
                .map_err(DbError::from)
        })
    }

    pub fn find_by_acceptance(
        &self,
        acceptance_id: &AcceptanceId,
    ) -> Result<Option<ChangeIntakeSession>, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT * FROM change_intake_sessions
                     WHERE acceptance_id = ?1
                     ORDER BY created_at DESC, rowid DESC
                     LIMIT 1",
                    [acceptance_id.as_str()],
                    map_change_intake_session,
                )
                .optional()
                .map_err(DbError::from)
        })
    }

    pub fn append_interaction(
        &self,
        session_id: &ChangeIntakeSessionId,
        interaction_type: &str,
        body: Value,
        made_progress: bool,
    ) -> Result<ChangeIntakeInteraction, DbError> {
        self.db.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
            let sequence = transaction.query_row(
                "SELECT COALESCE(MAX(sequence), 0) + 1
                 FROM change_intake_interactions WHERE session_id = ?1",
                [session_id.as_str()],
                |row| row.get::<_, i64>(0),
            )?;
            let id = ChangeIntakeInteractionId::generate();
            transaction.execute(
                "INSERT INTO change_intake_interactions
                 (id, session_id, sequence, interaction_type, body_json, made_progress)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    id.as_str(),
                    session_id.as_str(),
                    sequence,
                    interaction_type,
                    serde_json::to_string(&body)?,
                    i64::from(made_progress),
                ],
            )?;
            let interaction = transaction.query_row(
                "SELECT id, session_id, sequence, interaction_type, body_json,
                        made_progress, created_at
                 FROM change_intake_interactions WHERE id = ?1",
                [id.as_str()],
                map_interaction,
            )?;
            transaction.commit()?;
            Ok(interaction)
        })
    }

    pub fn list_interactions(
        &self,
        session_id: &ChangeIntakeSessionId,
    ) -> Result<Vec<ChangeIntakeInteraction>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, session_id, sequence, interaction_type, body_json,
                        made_progress, created_at
                 FROM change_intake_interactions
                 WHERE session_id = ?1 ORDER BY sequence",
            )?;
            let interactions = statement
                .query_map([session_id.as_str()], map_interaction)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(DbError::from)?;
            Ok(interactions)
        })
    }

    pub fn find_current_proposal(
        &self,
        session_id: &ChangeIntakeSessionId,
    ) -> Result<Option<ChangeIntakeProposal>, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT p.* FROM change_intake_proposals p
                     JOIN change_intake_sessions s ON s.current_proposal_id = p.id
                     WHERE s.id = ?1 AND p.session_id = s.id",
                    [session_id.as_str()],
                    map_proposal,
                )
                .optional()
                .map_err(DbError::from)
        })
    }

    pub fn find_confirmation_for_session(
        &self,
        session_id: &ChangeIntakeSessionId,
    ) -> Result<Option<ChangeIntakeConfirmation>, DbError> {
        self.db
            .with_connection(|connection| find_confirmation(connection, session_id))
    }

    pub fn find_materialization_intent_for_session(
        &self,
        session_id: &ChangeIntakeSessionId,
    ) -> Result<Option<MaterializationIntent>, DbError> {
        self.db
            .with_connection(|connection| find_intent_by_session(connection, session_id))
    }

    pub fn find_record_for_session(
        &self,
        session_id: &ChangeIntakeSessionId,
    ) -> Result<Option<ChangeIntakeRecord>, DbError> {
        self.db
            .with_connection(|connection| find_record_by_session(connection, session_id))
    }

    pub fn transition_advisor_failure(
        &self,
        session_id: &ChangeIntakeSessionId,
        expected_revision: i64,
        status: ChangeIntakeStatus,
        reason: &str,
    ) -> Result<ChangeIntakeSession, DbError> {
        if !matches!(
            status,
            ChangeIntakeStatus::Blocked | ChangeIntakeStatus::PolicyViolation
        ) {
            return Err(DbError::InvalidStateTransition);
        }
        self.db.with_connection(|connection| {
            let changed = connection.execute(
                "UPDATE change_intake_sessions
                 SET status = ?1, stage = 'assess_impact', blocked_reason = ?2,
                     resume_status = NULL, state_revision = state_revision + 1,
                     updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?3 AND status = 'assessing' AND state_revision = ?4",
                params![
                    status.as_str(),
                    reason,
                    session_id.as_str(),
                    expected_revision
                ],
            )?;
            if changed != 1 {
                return Err(DbError::ChangeIntakeConflict);
            }
            find_session(connection, session_id)?.ok_or(DbError::NotFound)
        })
    }

    pub fn block_invalid_manual_proposal(
        &self,
        session_id: &ChangeIntakeSessionId,
        reason: &str,
    ) -> Result<ChangeIntakeSession, DbError> {
        self.db.with_connection(|connection| {
            let changed = connection.execute(
                "UPDATE change_intake_sessions
                 SET status = 'blocked', stage = 'assess_impact', blocked_reason = ?1,
                     resume_status = NULL, state_revision = state_revision + 1,
                     updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?2 AND status IN
                   ('clarifying', 'blocked', 'awaiting_route_confirmation')",
                params![reason, session_id.as_str()],
            )?;
            if changed != 1 {
                return Err(DbError::InvalidStateTransition);
            }
            find_session(connection, session_id)?.ok_or(DbError::NotFound)
        })
    }

    pub fn pause_session(
        &self,
        session_id: &ChangeIntakeSessionId,
        expected_revision: i64,
    ) -> Result<ChangeIntakeSession, DbError> {
        self.db.with_connection(|connection| {
            let changed = connection.execute(
                "UPDATE change_intake_sessions
                 SET status = 'paused',
                     resume_status = CASE WHEN status = 'created' THEN 'clarifying' ELSE status END,
                     state_revision = state_revision + 1, updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?1 AND state_revision = ?2
                   AND status IN ('created', 'clarifying', 'assessing',
                                  'awaiting_route_confirmation', 'blocked')",
                params![session_id.as_str(), expected_revision],
            )?;
            if changed != 1 {
                return Err(DbError::ChangeIntakeConflict);
            }
            find_session(connection, session_id)?.ok_or(DbError::NotFound)
        })
    }

    pub fn resume_session(
        &self,
        session_id: &ChangeIntakeSessionId,
        expected_revision: i64,
        current_context_hash: &str,
    ) -> Result<ChangeIntakeSession, DbError> {
        self.db.with_connection(|connection| {
            let current = find_session(connection, session_id)?.ok_or(DbError::NotFound)?;
            if current.status != ChangeIntakeStatus::Paused
                || current.state_revision != expected_revision
            {
                return Err(DbError::ChangeIntakeConflict);
            }
            let stale = current.context_hash != current_context_hash;
            let next = if stale {
                ChangeIntakeStatus::Clarifying
            } else {
                current
                    .resume_status
                    .ok_or(DbError::InvalidStateTransition)?
            };
            let stage = match next {
                ChangeIntakeStatus::Clarifying => ChangeIntakeStage::ClarifyIntent,
                ChangeIntakeStatus::Assessing | ChangeIntakeStatus::Blocked => {
                    ChangeIntakeStage::AssessImpact
                }
                ChangeIntakeStatus::AwaitingRouteConfirmation => {
                    ChangeIntakeStage::UserConfirmation
                }
                _ => return Err(DbError::InvalidStateTransition),
            };
            let changed = connection.execute(
                "UPDATE change_intake_sessions
                 SET status = ?1, stage = ?2, resume_status = NULL,
                     context_hash = ?3,
                     current_proposal_id = CASE WHEN ?4 THEN NULL ELSE current_proposal_id END,
                     state_revision = state_revision + 1, updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?5 AND status = 'paused' AND state_revision = ?6",
                params![
                    next.as_str(),
                    stage.as_str(),
                    current_context_hash,
                    stale,
                    session_id.as_str(),
                    expected_revision,
                ],
            )?;
            if changed != 1 {
                return Err(DbError::ChangeIntakeConflict);
            }
            find_session(connection, session_id)?.ok_or(DbError::NotFound)
        })
    }

    pub fn cancel_session(
        &self,
        session_id: &ChangeIntakeSessionId,
        expected_revision: i64,
    ) -> Result<ChangeIntakeSession, DbError> {
        self.db.with_connection(|connection| {
            let changed = connection.execute(
                "UPDATE change_intake_sessions
                 SET status = 'cancelled', resume_status = NULL,
                     state_revision = state_revision + 1, updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?1 AND state_revision = ?2
                   AND status IN ('created', 'clarifying', 'assessing',
                                  'awaiting_route_confirmation', 'blocked', 'paused')",
                params![session_id.as_str(), expected_revision],
            )?;
            if changed != 1 {
                return Err(DbError::ChangeIntakeConflict);
            }
            find_session(connection, session_id)?.ok_or(DbError::NotFound)
        })
    }

    pub fn insert_proposal(
        &self,
        proposal: &ChangeIntakeProposal,
        expected_revision: i64,
    ) -> Result<ChangeIntakeSession, DbError> {
        self.db.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
            transaction.execute(
                "INSERT INTO change_intake_proposals
                 (id, session_id, sequence, advisor_kind, context_hash, recommended_route,
                  summary, rationale, impact_json, preserved_items_json, changed_items_json,
                  route_blueprints_json, missing_questions_json, proposal_hash, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                params![
                    proposal.id.as_str(),
                    proposal.session_id.as_str(),
                    proposal.sequence,
                    proposal.advisor_kind,
                    proposal.context_hash,
                    proposal.recommended_route.as_str(),
                    proposal.summary,
                    proposal.rationale,
                    serde_json::to_string(&proposal.impact)?,
                    serde_json::to_string(&proposal.preserved_items)?,
                    serde_json::to_string(&proposal.changed_items)?,
                    serde_json::to_string(&proposal.route_blueprints)?,
                    serde_json::to_string(&proposal.missing_questions)?,
                    proposal.proposal_hash,
                    proposal.created_at,
                ],
            )?;
            let changed = transaction.execute(
                "UPDATE change_intake_sessions
                 SET current_proposal_id = ?1, status = 'awaiting_route_confirmation',
                     stage = 'user_confirmation', blocked_reason = NULL, resume_status = NULL,
                     state_revision = state_revision + 1,
                     updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?2 AND context_hash = ?3 AND state_revision = ?4",
                params![
                    proposal.id.as_str(),
                    proposal.session_id.as_str(),
                    proposal.context_hash,
                    expected_revision,
                ],
            )?;
            if changed != 1 {
                return Err(DbError::ChangeIntakeConflict);
            }
            let session =
                find_session(&transaction, &proposal.session_id)?.ok_or(DbError::NotFound)?;
            transaction.commit()?;
            Ok(session)
        })
    }

    pub fn confirm_route(
        &self,
        input: &NewChangeIntakeConfirmation,
        expected_status: ChangeIntakeStatus,
        expected_revision: i64,
    ) -> Result<ChangeIntakeConfirmation, DbError> {
        self.db.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
            if let Some(existing) = find_confirmation(&transaction, &input.session_id)? {
                if confirmation_matches(&existing, input) {
                    transaction.commit()?;
                    return Ok(existing);
                }
                return Err(DbError::ChangeIntakeConflict);
            }
            let session =
                find_session(&transaction, &input.session_id)?.ok_or(DbError::NotFound)?;
            if session.current_proposal_id.as_ref() != Some(&input.proposal_id) {
                return Err(DbError::ChangeIntakeConflict);
            }
            if session.status != expected_status || session.state_revision != expected_revision {
                return Err(DbError::ChangeIntakeConflict);
            }
            let proposal_binding = transaction
                .query_row(
                    "SELECT proposal_hash, recommended_route, context_hash
                     FROM change_intake_proposals
                     WHERE id = ?1 AND session_id = ?2",
                    params![input.proposal_id.as_str(), input.session_id.as_str()],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    },
                )
                .optional()?;
            if !proposal_binding.is_some_and(|(hash, route, context_hash)| {
                hash == input.proposal_hash
                    && route == input.recommended_route.as_str()
                    && context_hash == session.context_hash
            }) {
                return Err(DbError::ChangeIntakeConflict);
            }
            transaction.execute(
                "INSERT INTO change_intake_confirmations
                 (id, session_id, proposal_id, proposal_hash, recommended_route, selected_route,
                  override_reason, current_delivery_disposition, selected_blueprint_json,
                  subject_hash)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    input.id.as_str(),
                    input.session_id.as_str(),
                    input.proposal_id.as_str(),
                    input.proposal_hash,
                    input.recommended_route.as_str(),
                    input.selected_route.as_str(),
                    input.override_reason,
                    input
                        .current_delivery_disposition
                        .map(|value| value.as_str()),
                    serde_json::to_string(&input.selected_blueprint)?,
                    input.subject_hash,
                ],
            )?;
            let changed = transaction.execute(
                "UPDATE change_intake_sessions
                 SET status = 'materializing', stage = 'materialize', selected_route = ?1,
                     current_delivery_disposition = ?2, state_revision = state_revision + 1,
                     updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?3 AND status = ?4 AND state_revision = ?5
                   AND current_proposal_id = ?6",
                params![
                    input.selected_route.as_str(),
                    input
                        .current_delivery_disposition
                        .map(|value| value.as_str()),
                    input.session_id.as_str(),
                    expected_status.as_str(),
                    expected_revision,
                    input.proposal_id.as_str(),
                ],
            )?;
            if changed != 1 {
                return Err(DbError::ChangeIntakeConflict);
            }
            let stored =
                find_confirmation(&transaction, &input.session_id)?.ok_or(DbError::NotFound)?;
            transaction.commit()?;
            Ok(stored)
        })
    }

    pub fn transition_status(
        &self,
        session_id: &ChangeIntakeSessionId,
        expected_status: ChangeIntakeStatus,
        expected_revision: i64,
        next_status: ChangeIntakeStatus,
        next_stage: ChangeIntakeStage,
    ) -> Result<ChangeIntakeSession, DbError> {
        self.db.with_connection(|connection| {
            let changed = connection.execute(
                "UPDATE change_intake_sessions
                 SET status = ?1, stage = ?2, state_revision = state_revision + 1,
                     updated_at = CURRENT_TIMESTAMP,
                     completed_at = CASE WHEN ?1 = 'completed' THEN CURRENT_TIMESTAMP
                                         ELSE completed_at END
                 WHERE id = ?3 AND status = ?4 AND state_revision = ?5",
                params![
                    next_status.as_str(),
                    next_stage.as_str(),
                    session_id.as_str(),
                    expected_status.as_str(),
                    expected_revision,
                ],
            )?;
            if changed != 1 {
                return Err(DbError::ChangeIntakeConflict);
            }
            find_session(connection, session_id)?.ok_or(DbError::NotFound)
        })
    }

    pub fn create_materialization_intent(
        &self,
        input: &NewMaterializationIntent,
    ) -> Result<MaterializationIntent, DbError> {
        self.db.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
            if let Some(existing) = find_intent_by_session(&transaction, &input.session_id)? {
                if materialization_intent_matches(&existing, input) {
                    transaction.commit()?;
                    return Ok(existing);
                }
                return Err(DbError::ChangeIntakeConflict);
            }
            transaction.execute(
                "INSERT INTO change_intake_materialization_intents
                 (id, session_id, confirmation_id, subject_hash, route, expected_state_json,
                  output_ids_json, projection_json, owned_paths_json, status)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'prepared')",
                params![
                    input.id.as_str(),
                    input.session_id.as_str(),
                    input.confirmation_id.as_str(),
                    input.subject_hash,
                    input.route.as_str(),
                    serde_json::to_string(&input.expected_state)?,
                    serde_json::to_string(&input.output_ids)?,
                    serde_json::to_string(&input.projection)?,
                    serde_json::to_string(&input.owned_paths)?,
                ],
            )?;
            let stored = find_intent(&transaction, &input.id)?.ok_or(DbError::NotFound)?;
            transaction.commit()?;
            Ok(stored)
        })
    }

    pub fn find_materialization_intent(
        &self,
        intent_id: &ChangeIntakeMaterializationIntentId,
    ) -> Result<Option<MaterializationIntent>, DbError> {
        self.db
            .with_connection(|connection| find_intent(connection, intent_id))
    }

    pub fn list_recoverable_materialization_intents(
        &self,
    ) -> Result<Vec<MaterializationRecoveryCandidate>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT * FROM change_intake_materialization_intents
                 WHERE status IN ('prepared', 'files_installed')
                 ORDER BY created_at, id",
            )?;
            let rows = statement.query_map([], map_recovery_candidate)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
        })
    }

    pub fn list_committed_materialization_intents(
        &self,
    ) -> Result<Vec<MaterializationRecoveryCandidate>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT * FROM change_intake_materialization_intents
                 WHERE status = 'committed' ORDER BY created_at, id",
            )?;
            let rows = statement.query_map([], map_recovery_candidate)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
        })
    }

    pub fn reconcile_malformed_materialization_intent(
        &self,
        intent_id: &ChangeIntakeMaterializationIntentId,
        session_id: &ChangeIntakeSessionId,
        expected_status: MaterializationIntentStatus,
        expected_revision: i64,
        reason: &str,
    ) -> Result<MalformedMaterializationReconciliation, DbError> {
        self.db.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
            let (status, revision, owner_token, lease_expires_at): (
                String,
                i64,
                Option<String>,
                Option<String>,
            ) = transaction.query_row(
                "SELECT status, state_revision, owner_token, lease_expires_at
                 FROM change_intake_materialization_intents
                 WHERE id = ?1 AND session_id = ?2",
                params![intent_id.as_str(), session_id.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )?;
            let status = parse_intent_status(status)?;
            if status != expected_status || revision != expected_revision {
                return Err(DbError::ChangeIntakeConflict);
            }
            let lease_active = match (owner_token.as_deref(), lease_expires_at.as_deref()) {
                (Some(_), Some(expiry)) => lease_is_active(&transaction, expiry)?,
                _ => false,
            };
            if lease_active {
                transaction.commit()?;
                return Ok(MalformedMaterializationReconciliation::InProgress);
            }
            let session = find_session(&transaction, session_id)?.ok_or(DbError::NotFound)?;
            if session.status == ChangeIntakeStatus::Completed
                || status == MaterializationIntentStatus::Committed
            {
                transaction.execute(
                    "UPDATE change_intake_sessions
                     SET blocked_reason = ?1,
                         state_revision = CASE
                           WHEN blocked_reason = ?1 THEN state_revision
                           ELSE state_revision + 1 END,
                         updated_at = CURRENT_TIMESTAMP
                     WHERE id = ?2 AND status = 'completed'",
                    params![reason, session_id.as_str()],
                )?;
                transaction.commit()?;
                return Ok(MalformedMaterializationReconciliation::Blocked);
            }
            let changed = transaction.execute(
                "UPDATE change_intake_materialization_intents
                 SET status = 'failed', owner_token = NULL, lease_expires_at = NULL,
                     failure_reason = ?1, state_revision = state_revision + 1,
                     updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?2 AND session_id = ?3 AND status = ?4 AND state_revision = ?5",
                params![
                    reason,
                    intent_id.as_str(),
                    session_id.as_str(),
                    expected_status.as_str(),
                    expected_revision,
                ],
            )?;
            if changed != 1 {
                return Err(DbError::ChangeIntakeConflict);
            }
            transaction.execute(
                "UPDATE change_intake_sessions
                 SET status = 'materialization_failed', stage = 'materialize',
                     blocked_reason = ?1, state_revision = state_revision + 1,
                     updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?2 AND status IN ('materializing', 'materialization_failed')",
                params![reason, session_id.as_str()],
            )?;
            transaction.commit()?;
            Ok(MalformedMaterializationReconciliation::Failed)
        })
    }

    pub fn claim_intent_lease(
        &self,
        intent_id: &ChangeIntakeMaterializationIntentId,
        owner_token: &str,
        lease_expires_at: &str,
        expected_revision: i64,
    ) -> Result<MaterializationIntent, DbError> {
        self.db.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
            let current = find_intent(&transaction, intent_id)?.ok_or(DbError::NotFound)?;
            if current
                .owner_token
                .as_deref()
                .is_some_and(|owner| owner != owner_token)
            {
                match current.lease_expires_at.as_deref() {
                    Some(expiry) if !lease_is_active(&transaction, expiry)? => {}
                    _ => return Err(DbError::ChangeIntakeLeaseUnavailable),
                }
            }
            if current.state_revision != expected_revision {
                return Err(DbError::ChangeIntakeConflict);
            }
            let changed = transaction.execute(
                "UPDATE change_intake_materialization_intents
                 SET owner_token = ?1, lease_expires_at = ?2,
                     state_revision = state_revision + 1, updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?3 AND state_revision = ?4
                   AND (
                     owner_token IS NULL OR owner_token = ?1
                     OR (
                       lease_expires_at IS NOT NULL
                       AND julianday(lease_expires_at) <= julianday('now')
                     )
                   )",
                params![
                    owner_token,
                    lease_expires_at,
                    intent_id.as_str(),
                    expected_revision
                ],
            )?;
            if changed != 1 {
                return Err(DbError::ChangeIntakeConflict);
            }
            let claimed = find_intent(&transaction, intent_id)?.ok_or(DbError::NotFound)?;
            transaction.commit()?;
            Ok(claimed)
        })
    }

    pub fn renew_intent_lease(
        &self,
        intent_id: &ChangeIntakeMaterializationIntentId,
        owner_token: &str,
        lease_expires_at: &str,
        expected_revision: i64,
    ) -> Result<MaterializationIntent, DbError> {
        self.db.with_connection(|connection| {
            let changed = connection.execute(
                "UPDATE change_intake_materialization_intents
                 SET lease_expires_at = ?1, state_revision = state_revision + 1,
                     updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?2 AND owner_token = ?3 AND state_revision = ?4
                   AND lease_expires_at IS NOT NULL
                   AND julianday(lease_expires_at) > julianday('now')",
                params![
                    lease_expires_at,
                    intent_id.as_str(),
                    owner_token,
                    expected_revision,
                ],
            )?;
            if changed != 1 {
                return Err(DbError::ChangeIntakeConflict);
            }
            find_intent(connection, intent_id)?.ok_or(DbError::NotFound)
        })
    }

    pub fn transition_intent(
        &self,
        intent_id: &ChangeIntakeMaterializationIntentId,
        owner_token: &str,
        expected_revision: i64,
        expected_status: MaterializationIntentStatus,
        next_status: MaterializationIntentStatus,
    ) -> Result<MaterializationIntent, DbError> {
        self.db.with_connection(|connection| {
            let changed = connection.execute(
                "UPDATE change_intake_materialization_intents
                 SET status = ?1, state_revision = state_revision + 1,
                     updated_at = CURRENT_TIMESTAMP,
                     owner_token = CASE WHEN ?1 IN ('committed', 'failed') THEN NULL
                                        ELSE owner_token END,
                     lease_expires_at = CASE WHEN ?1 IN ('committed', 'failed') THEN NULL
                                             ELSE lease_expires_at END
                 WHERE id = ?2 AND owner_token = ?3 AND state_revision = ?4 AND status = ?5
                   AND lease_expires_at IS NOT NULL
                   AND julianday(lease_expires_at) > julianday('now')",
                params![
                    next_status.as_str(),
                    intent_id.as_str(),
                    owner_token,
                    expected_revision,
                    expected_status.as_str(),
                ],
            )?;
            if changed != 1 {
                return Err(DbError::ChangeIntakeConflict);
            }
            find_intent(connection, intent_id)?.ok_or(DbError::NotFound)
        })
    }

    pub fn mark_files_installed(
        &self,
        intent_id: &ChangeIntakeMaterializationIntentId,
        owner_token: &str,
        expected_revision: i64,
        installed_hashes: &Value,
    ) -> Result<MaterializationIntent, DbError> {
        self.db.with_connection(|connection| {
            let changed = connection.execute(
                "UPDATE change_intake_materialization_intents
                 SET status = 'files_installed', installed_hashes_json = ?1,
                     state_revision = state_revision + 1, updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?2 AND owner_token = ?3 AND state_revision = ?4
                   AND status = 'prepared' AND lease_expires_at IS NOT NULL
                   AND julianday(lease_expires_at) > julianday('now')",
                params![
                    serde_json::to_string(installed_hashes)?,
                    intent_id.as_str(),
                    owner_token,
                    expected_revision,
                ],
            )?;
            if changed != 1 {
                return Err(DbError::ChangeIntakeConflict);
            }
            find_intent(connection, intent_id)?.ok_or(DbError::NotFound)
        })
    }

    pub fn fail_materialization(
        &self,
        intent_id: &ChangeIntakeMaterializationIntentId,
        owner_token: &str,
        expected_revision: i64,
        reason: &str,
    ) -> Result<MaterializationIntent, DbError> {
        self.db.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
            let changed = transaction.execute(
                "UPDATE change_intake_materialization_intents
                 SET status = 'failed', failure_reason = ?1, owner_token = NULL,
                     lease_expires_at = NULL, state_revision = state_revision + 1,
                     updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?2 AND owner_token = ?3 AND state_revision = ?4
                   AND status IN ('prepared', 'files_installed')
                   AND lease_expires_at IS NOT NULL
                   AND julianday(lease_expires_at) > julianday('now')",
                params![reason, intent_id.as_str(), owner_token, expected_revision],
            )?;
            if changed != 1 {
                return Err(DbError::ChangeIntakeConflict);
            }
            transaction.execute(
                "UPDATE change_intake_sessions
                 SET status = 'materialization_failed', stage = 'materialize',
                     blocked_reason = ?1, state_revision = state_revision + 1,
                     updated_at = CURRENT_TIMESTAMP
                 WHERE id = (
                   SELECT session_id FROM change_intake_materialization_intents WHERE id = ?2
                 ) AND status IN ('materializing', 'materialization_failed')",
                params![reason, intent_id.as_str()],
            )?;
            let stored = find_intent(&transaction, intent_id)?.ok_or(DbError::NotFound)?;
            transaction.commit()?;
            Ok(stored)
        })
    }

    pub fn retry_failed_materialization(
        &self,
        intent_id: &ChangeIntakeMaterializationIntentId,
        owner_token: &str,
        expected_revision: i64,
        authority_hash: &str,
    ) -> Result<MaterializationIntent, DbError> {
        self.db.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
            let changed = transaction.execute(
                "UPDATE change_intake_materialization_intents
                 SET status = 'prepared', failure_reason = NULL, installed_hashes_json = NULL,
                     expected_state_json = json_set(expected_state_json, '$.authority_hash', ?1),
                     attempt_count = attempt_count + 1, state_revision = state_revision + 1,
                     updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?2 AND owner_token = ?3 AND state_revision = ?4
                   AND status = 'failed' AND lease_expires_at IS NOT NULL
                   AND julianday(lease_expires_at) > julianday('now')",
                params![
                    authority_hash,
                    intent_id.as_str(),
                    owner_token,
                    expected_revision
                ],
            )?;
            if changed != 1 {
                return Err(DbError::ChangeIntakeConflict);
            }
            transaction.execute(
                "UPDATE change_intake_sessions
                 SET status = 'materializing', stage = 'materialize', blocked_reason = NULL,
                     state_revision = state_revision + 1, updated_at = CURRENT_TIMESTAMP
                 WHERE id = (
                   SELECT session_id FROM change_intake_materialization_intents WHERE id = ?1
                 ) AND status = 'materialization_failed'",
                [intent_id.as_str()],
            )?;
            let stored = find_intent(&transaction, intent_id)?.ok_or(DbError::NotFound)?;
            transaction.commit()?;
            Ok(stored)
        })
    }

    pub fn set_prepared_materialization_authority_hash(
        &self,
        intent_id: &ChangeIntakeMaterializationIntentId,
        expected_revision: i64,
        authority_hash: &str,
    ) -> Result<MaterializationIntent, DbError> {
        self.db.with_connection(|connection| {
            let changed = connection.execute(
                "UPDATE change_intake_materialization_intents
                 SET expected_state_json = json_set(expected_state_json, '$.authority_hash', ?1),
                     updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?2 AND state_revision = ?3 AND status = 'prepared'
                   AND owner_token IS NULL AND lease_expires_at IS NULL
                   AND json_extract(expected_state_json, '$.authority_hash') = ''",
                params![authority_hash, intent_id.as_str(), expected_revision],
            )?;
            if changed != 1 {
                return Err(DbError::ChangeIntakeConflict);
            }
            find_intent(connection, intent_id)?.ok_or(DbError::NotFound)
        })
    }

    pub fn commit_materialization<F>(
        &self,
        intent_id: &ChangeIntakeMaterializationIntentId,
        owner_token: &str,
        expected_revision: i64,
        expected_confirmation: &ChangeIntakeConfirmation,
        record: &NewChangeIntakeRecord,
        validate_files: F,
    ) -> Result<ChangeIntakeRecord, DbError>
    where
        F: FnOnce(&MaterializationIntent) -> Result<(), DbError>,
    {
        self.db.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
            let intent = find_intent(&transaction, intent_id)?.ok_or(DbError::NotFound)?;
            let lease_active = intent
                .lease_expires_at
                .as_deref()
                .map(|expiry| lease_is_active(&transaction, expiry))
                .transpose()?
                .unwrap_or(false);
            if intent.owner_token.as_deref() != Some(owner_token)
                || intent.state_revision != expected_revision
                || intent.status != MaterializationIntentStatus::FilesInstalled
                || !lease_active
            {
                return Err(DbError::ChangeIntakeConflict);
            }
            let confirmation = find_confirmation(&transaction, &intent.session_id)?
                .ok_or(DbError::ChangeIntakeConflict)?;
            if confirmation != *expected_confirmation
                || confirmation.id != intent.confirmation_id
                || confirmation.subject_hash != intent.subject_hash
                || confirmation.selected_route != intent.route
                || record.confirmation_id != intent.confirmation_id
                || record.selected_route != intent.route
                || record.session_id != intent.session_id
            {
                return Err(DbError::ChangeIntakeConflict);
            }
            if !record_matches_intent_expected_state(&intent, record)? {
                return Err(DbError::ChangeIntakeConflict);
            }
            let expected_authority_hash = intent
                .expected_state
                .get("authority_hash")
                .and_then(Value::as_str)
                .ok_or(DbError::ChangeIntakeConflict)?;
            let current_authority_hash =
                authority_digest_in_transaction(&transaction, &intent.session_id)?;
            if current_authority_hash != expected_authority_hash {
                return Err(DbError::ChangeIntakeConflict);
            }
            validate_files(&intent)?;

            if let Some(existing) = find_record_by_session(&transaction, &record.session_id)? {
                if !final_record_matches(&existing, record) {
                    return Err(DbError::ChangeIntakeConflict);
                }
            } else {
                insert_record(&transaction, record)?;
            }
            let session_changed = transaction.execute(
                "UPDATE change_intake_sessions
                 SET status = 'completed', stage = 'finalize_record', blocked_reason = NULL,
                     completed_at = COALESCE(completed_at, CURRENT_TIMESTAMP),
                     state_revision = CASE WHEN status = 'completed' THEN state_revision
                                           ELSE state_revision + 1 END,
                     updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?1 AND status IN (
                   'materializing', 'materialization_failed', 'completed'
                 )",
                [record.session_id.as_str()],
            )?;
            if session_changed != 1 {
                return Err(DbError::ChangeIntakeConflict);
            }
            let intent_changed = transaction.execute(
                "UPDATE change_intake_materialization_intents
                 SET status = 'committed', owner_token = NULL, lease_expires_at = NULL,
                     failure_reason = NULL, state_revision = state_revision + 1,
                     updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?1 AND owner_token = ?2 AND state_revision = ?3
                   AND status = 'files_installed' AND lease_expires_at IS NOT NULL
                   AND julianday(lease_expires_at) > julianday('now')",
                params![intent_id.as_str(), owner_token, expected_revision],
            )?;
            if intent_changed != 1 {
                return Err(DbError::ChangeIntakeConflict);
            }
            let stored = find_record_by_session(&transaction, &record.session_id)?
                .ok_or(DbError::NotFound)?;
            transaction.commit()?;
            Ok(stored)
        })
    }

    pub fn reconcile_completed_materialization<F>(
        &self,
        intent_id: &ChangeIntakeMaterializationIntentId,
        owner_token: &str,
        expected_revision: i64,
        expected_record: &NewChangeIntakeRecord,
        validate_files: F,
        blocked_reason: &str,
    ) -> Result<CompletedMaterializationReconciliation, DbError>
    where
        F: FnOnce(&MaterializationIntent) -> Result<(), DbError>,
    {
        self.db.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
            let intent = find_intent(&transaction, intent_id)?.ok_or(DbError::NotFound)?;
            let session =
                find_session(&transaction, &intent.session_id)?.ok_or(DbError::NotFound)?;
            let confirmation = find_confirmation(&transaction, &intent.session_id)?;
            let record = find_record_by_session(&transaction, &intent.session_id)?;
            let lease_active = intent
                .lease_expires_at
                .as_deref()
                .map(|expiry| lease_is_active(&transaction, expiry))
                .transpose()?
                .unwrap_or(false);
            if session.status != ChangeIntakeStatus::Completed
                || !matches!(
                    intent.status,
                    MaterializationIntentStatus::Prepared
                        | MaterializationIntentStatus::FilesInstalled
                )
                || intent.owner_token.as_deref() != Some(owner_token)
                || intent.state_revision != expected_revision
                || !lease_active
            {
                return Err(DbError::ChangeIntakeConflict);
            }
            let expected_authority_hash = intent
                .expected_state
                .get("authority_hash")
                .and_then(Value::as_str)
                .ok_or(DbError::ChangeIntakeConflict)?;
            let authority_matches =
                match committed_authority_digest_in_transaction(&transaction, &intent.session_id) {
                    Ok(current) => current == expected_authority_hash,
                    Err(DbError::ChangeIntakeConflict) => false,
                    Err(error) => return Err(error),
                };
            let confirmation_matches = confirmation.as_ref().is_some_and(|confirmation| {
                confirmation.id == intent.confirmation_id
                    && confirmation.subject_hash == intent.subject_hash
                    && confirmation.selected_route == intent.route
                    && confirmation.proposal_hash == expected_record.proposal_hash
                    && confirmation.session_id == intent.session_id
            });
            let record_matches = record
                .as_ref()
                .is_some_and(|record| final_record_matches(record, expected_record));
            let files_match = match validate_files(&intent) {
                Ok(()) => true,
                Err(DbError::ChangeIntakeConflict) => false,
                Err(error) => return Err(error),
            };
            let expected_state_matches =
                record_matches_intent_expected_state(&intent, expected_record).unwrap_or(false);
            let consistent = authority_matches
                && confirmation_matches
                && record_matches
                && files_match
                && expected_state_matches;
            let installed_hashes = if consistent {
                Some(projection_hashes_from_intent(&intent)?)
            } else {
                intent.installed_hashes.clone()
            };
            let changed = transaction.execute(
                "UPDATE change_intake_materialization_intents
                 SET status = 'committed', installed_hashes_json = ?1,
                     owner_token = NULL, lease_expires_at = NULL,
                     failure_reason = NULL, state_revision = state_revision + 1,
                     updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?2 AND owner_token = ?3 AND state_revision = ?4
                   AND status IN ('prepared', 'files_installed')
                   AND lease_expires_at IS NOT NULL
                   AND julianday(lease_expires_at) > julianday('now')",
                params![
                    installed_hashes
                        .as_ref()
                        .map(serde_json::to_string)
                        .transpose()?,
                    intent_id.as_str(),
                    owner_token,
                    expected_revision,
                ],
            )?;
            if changed != 1 {
                return Err(DbError::ChangeIntakeConflict);
            }
            if !consistent {
                transaction.execute(
                    "UPDATE change_intake_sessions
                     SET blocked_reason = ?1,
                         state_revision = CASE
                           WHEN blocked_reason = ?1 THEN state_revision
                           ELSE state_revision + 1 END,
                         updated_at = CURRENT_TIMESTAMP
                     WHERE id = ?2 AND status = 'completed'",
                    params![blocked_reason, intent.session_id.as_str()],
                )?;
            }
            transaction.commit()?;
            Ok(if consistent {
                CompletedMaterializationReconciliation::Committed
            } else {
                CompletedMaterializationReconciliation::Blocked
            })
        })
    }

    pub fn seal_completed_materialization_intent(
        &self,
        intent_id: &ChangeIntakeMaterializationIntentId,
        owner_token: &str,
        expected_revision: i64,
        expected_confirmation: &ChangeIntakeConfirmation,
    ) -> Result<MaterializationIntent, DbError> {
        self.db.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
            let intent = find_intent(&transaction, intent_id)?.ok_or(DbError::NotFound)?;
            let session =
                find_session(&transaction, &intent.session_id)?.ok_or(DbError::NotFound)?;
            let record_exists = find_record_by_session(&transaction, &intent.session_id)?.is_some();
            let confirmation = find_confirmation(&transaction, &intent.session_id)?
                .ok_or(DbError::ChangeIntakeConflict)?;
            let lease_active = intent
                .lease_expires_at
                .as_deref()
                .map(|expiry| lease_is_active(&transaction, expiry))
                .transpose()?
                .unwrap_or(false);
            if session.status != ChangeIntakeStatus::Completed
                || !record_exists
                || confirmation != *expected_confirmation
                || confirmation.id != intent.confirmation_id
                || confirmation.subject_hash != intent.subject_hash
                || confirmation.selected_route != intent.route
                || intent.status != MaterializationIntentStatus::FilesInstalled
                || intent.owner_token.as_deref() != Some(owner_token)
                || intent.state_revision != expected_revision
                || !lease_active
            {
                return Err(DbError::ChangeIntakeConflict);
            }
            let changed = transaction.execute(
                "UPDATE change_intake_materialization_intents
                 SET status = 'committed', owner_token = NULL, lease_expires_at = NULL,
                     failure_reason = NULL, state_revision = state_revision + 1,
                     updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?1 AND owner_token = ?2 AND state_revision = ?3
                   AND status = 'files_installed' AND lease_expires_at IS NOT NULL
                   AND julianday(lease_expires_at) > julianday('now')",
                params![intent_id.as_str(), owner_token, expected_revision],
            )?;
            if changed != 1 {
                return Err(DbError::ChangeIntakeConflict);
            }
            let stored = find_intent(&transaction, intent_id)?.ok_or(DbError::NotFound)?;
            transaction.commit()?;
            Ok(stored)
        })
    }

    pub fn block_committed_materialization_integrity(
        &self,
        intent_id: &ChangeIntakeMaterializationIntentId,
        expected_revision: i64,
        reason: &str,
    ) -> Result<ChangeIntakeSession, DbError> {
        self.db.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
            let intent = find_intent(&transaction, intent_id)?.ok_or(DbError::NotFound)?;
            let session =
                find_session(&transaction, &intent.session_id)?.ok_or(DbError::NotFound)?;
            if intent.status != MaterializationIntentStatus::Committed
                || intent.state_revision != expected_revision
                || session.status != ChangeIntakeStatus::Completed
            {
                return Err(DbError::ChangeIntakeConflict);
            }
            if session.blocked_reason.as_deref() == Some(reason) {
                transaction.commit()?;
                return Ok(session);
            }
            let changed = transaction.execute(
                "UPDATE change_intake_sessions
                 SET blocked_reason = ?1, state_revision = state_revision + 1,
                     updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?2 AND status = 'completed'
                   AND (blocked_reason IS NULL OR blocked_reason <> ?1)",
                params![reason, intent.session_id.as_str()],
            )?;
            if changed != 1 {
                return Err(DbError::ChangeIntakeConflict);
            }
            let stored =
                find_session(&transaction, &intent.session_id)?.ok_or(DbError::NotFound)?;
            transaction.commit()?;
            Ok(stored)
        })
    }

    pub fn insert_final_record(
        &self,
        record: &NewChangeIntakeRecord,
    ) -> Result<ChangeIntakeRecord, DbError> {
        self.db.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
            if let Some(existing) = find_record_by_session(&transaction, &record.session_id)? {
                if final_record_matches(&existing, record) {
                    transaction.commit()?;
                    return Ok(existing);
                }
                return Err(DbError::ChangeIntakeConflict);
            }
            insert_record(&transaction, record)?;
            let stored = find_record_by_session(&transaction, &record.session_id)?
                .ok_or(DbError::NotFound)?;
            transaction.commit()?;
            Ok(stored)
        })
    }
}

fn projection_hashes_from_intent(intent: &MaterializationIntent) -> Result<Value, DbError> {
    let projected = intent
        .projection
        .get("files")
        .and_then(Value::as_array)
        .ok_or(DbError::ChangeIntakeConflict)?;
    let mut expected_hashes = serde_json::Map::new();
    for file in projected {
        let path = file
            .get("path")
            .and_then(Value::as_str)
            .ok_or(DbError::ChangeIntakeConflict)?;
        let sha256 = file
            .get("sha256")
            .and_then(Value::as_str)
            .ok_or(DbError::ChangeIntakeConflict)?;
        expected_hashes.insert(path.to_string(), Value::String(sha256.to_string()));
    }
    Ok(Value::Object(expected_hashes))
}

fn insert_record(
    connection: &rusqlite::Connection,
    record: &NewChangeIntakeRecord,
) -> Result<(), DbError> {
    connection.execute(
        "INSERT INTO change_intake_records
         (id, session_id, project_id, demand_id, acceptance_id, confirmation_id,
          selected_route, current_delivery_disposition, proposal_hash, context_hash,
          output_refs_json, presentation_locale, presentation_version,
          presentation_hash, presentation_acknowledgement_id, record_path, record_hash)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                 ?15, ?16, ?17)",
        params![
            record.id.as_str(),
            record.session_id.as_str(),
            record.project_id.as_str(),
            record.demand_id.as_str(),
            record.acceptance_id.as_str(),
            record.confirmation_id.as_str(),
            record.selected_route.as_str(),
            record
                .current_delivery_disposition
                .map(|value| value.as_str()),
            record.proposal_hash,
            record.context_hash,
            serde_json::to_string(&record.output_refs)?,
            record.presentation.locale,
            record.presentation.presentation_version,
            record.presentation.presentation_hash,
            record.presentation_acknowledgement_id.as_str(),
            record.record_path,
            record.record_hash,
        ],
    )?;
    Ok(())
}

fn record_matches_intent_expected_state(
    intent: &MaterializationIntent,
    record: &NewChangeIntakeRecord,
) -> Result<bool, DbError> {
    let expected = intent
        .expected_state
        .get("record")
        .and_then(Value::as_object)
        .ok_or(DbError::ChangeIntakeConflict)?;
    let expected_output_refs = intent
        .expected_state
        .get("output_refs")
        .ok_or(DbError::ChangeIntakeConflict)?;
    let field = |name: &str| expected.get(name).and_then(Value::as_str);
    let actual_disposition = record
        .current_delivery_disposition
        .map(|value| Value::String(value.as_str().to_string()))
        .unwrap_or(Value::Null);
    Ok(field("id") == Some(record.id.as_str())
        && field("session_id") == Some(record.session_id.as_str())
        && field("project_id") == Some(record.project_id.as_str())
        && field("demand_id") == Some(record.demand_id.as_str())
        && field("acceptance_id") == Some(record.acceptance_id.as_str())
        && field("confirmation_id") == Some(record.confirmation_id.as_str())
        && field("selected_route") == Some(record.selected_route.as_str())
        && expected.get("current_delivery_disposition") == Some(&actual_disposition)
        && field("proposal_hash") == Some(record.proposal_hash.as_str())
        && field("context_hash") == Some(record.context_hash.as_str())
        && expected.get("presentation") == Some(&serde_json::to_value(&record.presentation)?)
        && field("presentation_acknowledgement_id")
            == Some(record.presentation_acknowledgement_id.as_str())
        && field("record_path") == Some(record.record_path.as_str())
        && field("record_hash") == Some(record.record_hash.as_str())
        && expected_output_refs == &record.output_refs
        && intent.output_ids == record.output_refs)
}

fn find_session(
    connection: &rusqlite::Connection,
    session_id: &ChangeIntakeSessionId,
) -> Result<Option<ChangeIntakeSession>, DbError> {
    connection
        .query_row(
            "SELECT * FROM change_intake_sessions WHERE id = ?1",
            [session_id.as_str()],
            map_change_intake_session,
        )
        .optional()
        .map_err(DbError::from)
}

pub(crate) fn map_change_intake_session(row: &Row<'_>) -> rusqlite::Result<ChangeIntakeSession> {
    let policy_id: String = row.get("policy_id")?;
    let policy_version: String = row.get("policy_version")?;
    let policy_hash: String = row.get("policy_hash")?;
    Ok(ChangeIntakeSession {
        id: ChangeIntakeSessionId::new(row.get::<_, String>("id")?),
        project_id: ProjectId::new(row.get::<_, String>("project_id")?),
        demand_id: DemandId::new(row.get::<_, String>("demand_id")?),
        acceptance_id: AcceptanceId::new(row.get::<_, String>("acceptance_id")?),
        run_id: RunId::new(row.get::<_, String>("run_id")?),
        task_id: TaskId::new(row.get::<_, String>("task_id")?),
        loop_contract_id: LoopContractId::new(row.get::<_, String>("loop_contract_id")?),
        source_snapshot_id: SourceOfTruthSnapshotId::new(
            row.get::<_, String>("source_snapshot_id")?,
        ),
        restarts_session_id: row
            .get::<_, Option<String>>("restarts_session_id")?
            .map(ChangeIntakeSessionId::new),
        policy: PolicyReference {
            policy_id: policy_id.clone(),
            version: policy_version.clone(),
            content_hash: policy_hash.clone(),
        },
        policy_acknowledgement_id: PolicyAcknowledgementId::new(
            row.get::<_, String>("policy_acknowledgement_id")?,
        ),
        presentation: PolicyPresentationReference {
            policy_id,
            policy_version,
            policy_hash,
            locale: row.get("presentation_locale")?,
            presentation_version: row.get("presentation_version")?,
            presentation_hash: row.get("presentation_hash")?,
        },
        presentation_acknowledgement_id: PolicyPresentationAcknowledgementId::new(
            row.get::<_, String>("presentation_acknowledgement_id")?,
        ),
        status: parse_status(row.get::<_, String>("status")?)?,
        resume_status: row
            .get::<_, Option<String>>("resume_status")?
            .map(parse_status)
            .transpose()?,
        stage: parse_stage(row.get::<_, String>("stage")?)?,
        context_hash: row.get("context_hash")?,
        clarification: parse_json(row.get::<_, String>("clarification_json")?)?,
        current_proposal_id: row
            .get::<_, Option<String>>("current_proposal_id")?
            .map(ChangeIntakeProposalId::new),
        selected_route: row
            .get::<_, Option<String>>("selected_route")?
            .map(parse_route)
            .transpose()?,
        current_delivery_disposition: row
            .get::<_, Option<String>>("current_delivery_disposition")?
            .map(parse_disposition)
            .transpose()?,
        blocked_reason: row.get("blocked_reason")?,
        state_revision: row.get("state_revision")?,
        draft_path: row.get("draft_path")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        completed_at: row.get("completed_at")?,
    })
}

fn map_interaction(row: &Row<'_>) -> rusqlite::Result<ChangeIntakeInteraction> {
    Ok(ChangeIntakeInteraction {
        id: ChangeIntakeInteractionId::new(row.get::<_, String>("id")?),
        session_id: ChangeIntakeSessionId::new(row.get::<_, String>("session_id")?),
        sequence: row.get("sequence")?,
        interaction_type: row.get("interaction_type")?,
        body: parse_json(row.get::<_, String>("body_json")?)?,
        made_progress: row.get::<_, i64>("made_progress")? == 1,
        created_at: row.get("created_at")?,
    })
}

fn map_proposal(row: &Row<'_>) -> rusqlite::Result<ChangeIntakeProposal> {
    Ok(ChangeIntakeProposal {
        id: ChangeIntakeProposalId::new(row.get::<_, String>("id")?),
        session_id: ChangeIntakeSessionId::new(row.get::<_, String>("session_id")?),
        sequence: row.get("sequence")?,
        advisor_kind: row.get("advisor_kind")?,
        context_hash: row.get("context_hash")?,
        recommended_route: parse_route(row.get::<_, String>("recommended_route")?)?,
        summary: row.get("summary")?,
        rationale: row.get("rationale")?,
        impact: serde_json::from_str(&row.get::<_, String>("impact_json")?).map_err(json_error)?,
        preserved_items: serde_json::from_str(&row.get::<_, String>("preserved_items_json")?)
            .map_err(json_error)?,
        changed_items: serde_json::from_str(&row.get::<_, String>("changed_items_json")?)
            .map_err(json_error)?,
        route_blueprints: serde_json::from_str(&row.get::<_, String>("route_blueprints_json")?)
            .map_err(json_error)?,
        missing_questions: serde_json::from_str(&row.get::<_, String>("missing_questions_json")?)
            .map_err(json_error)?,
        proposal_hash: row.get("proposal_hash")?,
        created_at: row.get("created_at")?,
    })
}

fn find_confirmation(
    connection: &rusqlite::Connection,
    session_id: &ChangeIntakeSessionId,
) -> Result<Option<ChangeIntakeConfirmation>, DbError> {
    connection
        .query_row(
            "SELECT * FROM change_intake_confirmations WHERE session_id = ?1",
            [session_id.as_str()],
            |row| {
                Ok(ChangeIntakeConfirmation {
                    id: ChangeIntakeConfirmationId::new(row.get::<_, String>("id")?),
                    session_id: ChangeIntakeSessionId::new(row.get::<_, String>("session_id")?),
                    proposal_id: ChangeIntakeProposalId::new(row.get::<_, String>("proposal_id")?),
                    proposal_hash: row.get("proposal_hash")?,
                    recommended_route: parse_route(row.get::<_, String>("recommended_route")?)?,
                    selected_route: parse_route(row.get::<_, String>("selected_route")?)?,
                    override_reason: row.get("override_reason")?,
                    current_delivery_disposition: row
                        .get::<_, Option<String>>("current_delivery_disposition")?
                        .map(parse_disposition)
                        .transpose()?,
                    selected_blueprint: parse_json(
                        row.get::<_, String>("selected_blueprint_json")?,
                    )?,
                    subject_hash: row.get("subject_hash")?,
                    confirmed_at: row.get("confirmed_at")?,
                })
            },
        )
        .optional()
        .map_err(DbError::from)
}

fn confirmation_matches(
    existing: &ChangeIntakeConfirmation,
    input: &NewChangeIntakeConfirmation,
) -> bool {
    existing.proposal_id == input.proposal_id
        && existing.proposal_hash == input.proposal_hash
        && existing.recommended_route == input.recommended_route
        && existing.selected_route == input.selected_route
        && existing.override_reason == input.override_reason
        && existing.current_delivery_disposition == input.current_delivery_disposition
        && existing.selected_blueprint == input.selected_blueprint
        && existing.subject_hash == input.subject_hash
}

fn find_intent(
    connection: &rusqlite::Connection,
    intent_id: &ChangeIntakeMaterializationIntentId,
) -> Result<Option<MaterializationIntent>, DbError> {
    connection
        .query_row(
            "SELECT * FROM change_intake_materialization_intents WHERE id = ?1",
            [intent_id.as_str()],
            map_intent,
        )
        .optional()
        .map_err(DbError::from)
}

fn find_intent_by_session(
    connection: &rusqlite::Connection,
    session_id: &ChangeIntakeSessionId,
) -> Result<Option<MaterializationIntent>, DbError> {
    connection
        .query_row(
            "SELECT * FROM change_intake_materialization_intents WHERE session_id = ?1",
            [session_id.as_str()],
            map_intent,
        )
        .optional()
        .map_err(DbError::from)
}

fn map_intent(row: &Row<'_>) -> rusqlite::Result<MaterializationIntent> {
    Ok(MaterializationIntent {
        id: ChangeIntakeMaterializationIntentId::new(row.get::<_, String>("id")?),
        session_id: ChangeIntakeSessionId::new(row.get::<_, String>("session_id")?),
        confirmation_id: ChangeIntakeConfirmationId::new(row.get::<_, String>("confirmation_id")?),
        subject_hash: row.get("subject_hash")?,
        route: parse_route(row.get::<_, String>("route")?)?,
        expected_state: parse_json(row.get::<_, String>("expected_state_json")?)?,
        output_ids: parse_json(row.get::<_, String>("output_ids_json")?)?,
        projection: parse_json(row.get::<_, String>("projection_json")?)?,
        owned_paths: serde_json::from_str(&row.get::<_, String>("owned_paths_json")?)
            .map_err(json_error)?,
        installed_hashes: row
            .get::<_, Option<String>>("installed_hashes_json")?
            .map(|value| serde_json::from_str(&value).map_err(json_error))
            .transpose()?,
        status: parse_intent_status(row.get::<_, String>("status")?)?,
        owner_token: row.get("owner_token")?,
        lease_expires_at: row.get("lease_expires_at")?,
        state_revision: row.get("state_revision")?,
        failure_reason: row.get("failure_reason")?,
        attempt_count: row.get("attempt_count")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn map_recovery_candidate(row: &Row<'_>) -> rusqlite::Result<MaterializationRecoveryCandidate> {
    let id = ChangeIntakeMaterializationIntentId::new(row.get::<_, String>("id")?);
    let session_id = ChangeIntakeSessionId::new(row.get::<_, String>("session_id")?);
    let status = parse_intent_status(row.get::<_, String>("status")?)?;
    let state_revision = row.get("state_revision")?;
    Ok(match map_intent(row) {
        Ok(intent) => MaterializationRecoveryCandidate::Valid(Box::new(intent)),
        Err(_) => MaterializationRecoveryCandidate::Malformed {
            id,
            session_id,
            status,
            state_revision,
        },
    })
}

fn materialization_intent_matches(
    existing: &MaterializationIntent,
    input: &NewMaterializationIntent,
) -> bool {
    existing.confirmation_id == input.confirmation_id
        && existing.subject_hash == input.subject_hash
        && existing.route == input.route
        && existing.expected_state == input.expected_state
        && existing.output_ids == input.output_ids
        && existing.projection == input.projection
        && existing.owned_paths == input.owned_paths
}

fn find_record_by_session(
    connection: &rusqlite::Connection,
    session_id: &ChangeIntakeSessionId,
) -> Result<Option<ChangeIntakeRecord>, DbError> {
    connection
        .query_row(
            "SELECT r.*, a.policy_id, a.policy_version, a.policy_hash
             FROM change_intake_records r
             JOIN project_policy_presentation_acknowledgements a
               ON a.id = r.presentation_acknowledgement_id
             WHERE r.session_id = ?1",
            [session_id.as_str()],
            map_record,
        )
        .optional()
        .map_err(DbError::from)
}

fn map_record(row: &Row<'_>) -> rusqlite::Result<ChangeIntakeRecord> {
    let presentation = PolicyPresentationReference {
        policy_id: row.get("policy_id")?,
        policy_version: row.get("policy_version")?,
        policy_hash: row.get("policy_hash")?,
        locale: row.get("presentation_locale")?,
        presentation_version: row.get("presentation_version")?,
        presentation_hash: row.get("presentation_hash")?,
    };
    Ok(ChangeIntakeRecord {
        id: ChangeIntakeRecordId::new(row.get::<_, String>("id")?),
        session_id: ChangeIntakeSessionId::new(row.get::<_, String>("session_id")?),
        project_id: ProjectId::new(row.get::<_, String>("project_id")?),
        demand_id: DemandId::new(row.get::<_, String>("demand_id")?),
        acceptance_id: AcceptanceId::new(row.get::<_, String>("acceptance_id")?),
        confirmation_id: ChangeIntakeConfirmationId::new(row.get::<_, String>("confirmation_id")?),
        selected_route: parse_route(row.get::<_, String>("selected_route")?)?,
        current_delivery_disposition: row
            .get::<_, Option<String>>("current_delivery_disposition")?
            .map(parse_disposition)
            .transpose()?,
        proposal_hash: row.get("proposal_hash")?,
        context_hash: row.get("context_hash")?,
        output_refs: parse_json(row.get::<_, String>("output_refs_json")?)?,
        presentation,
        presentation_acknowledgement_id: PolicyPresentationAcknowledgementId::new(
            row.get::<_, String>("presentation_acknowledgement_id")?,
        ),
        record_path: row.get("record_path")?,
        record_hash: row.get("record_hash")?,
        created_at: row.get("created_at")?,
    })
}

fn final_record_matches(existing: &ChangeIntakeRecord, input: &NewChangeIntakeRecord) -> bool {
    existing.id == input.id
        && existing.project_id == input.project_id
        && existing.demand_id == input.demand_id
        && existing.acceptance_id == input.acceptance_id
        && existing.confirmation_id == input.confirmation_id
        && existing.selected_route == input.selected_route
        && existing.current_delivery_disposition == input.current_delivery_disposition
        && existing.proposal_hash == input.proposal_hash
        && existing.context_hash == input.context_hash
        && existing.output_refs == input.output_refs
        && existing.presentation == input.presentation
        && existing.presentation_acknowledgement_id == input.presentation_acknowledgement_id
        && existing.record_path == input.record_path
        && existing.record_hash == input.record_hash
}

fn parse_json(value: String) -> rusqlite::Result<Value> {
    serde_json::from_str(&value).map_err(json_error)
}

fn json_error(error: serde_json::Error) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(error))
}

fn parse_status(value: String) -> rusqlite::Result<ChangeIntakeStatus> {
    ChangeIntakeStatus::parse(&value).map_err(enum_error)
}

fn parse_stage(value: String) -> rusqlite::Result<ChangeIntakeStage> {
    ChangeIntakeStage::parse(&value).map_err(enum_error)
}

fn parse_route(value: String) -> rusqlite::Result<ChangeRoute> {
    ChangeRoute::parse(&value).map_err(enum_error)
}

fn parse_disposition(value: String) -> rusqlite::Result<CurrentDeliveryDisposition> {
    CurrentDeliveryDisposition::parse(&value).map_err(enum_error)
}

fn parse_intent_status(value: String) -> rusqlite::Result<MaterializationIntentStatus> {
    MaterializationIntentStatus::parse(&value).map_err(enum_error)
}

fn enum_error(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(error))
}

fn lease_is_active(
    connection: &rusqlite::Connection,
    lease_expires_at: &str,
) -> Result<bool, DbError> {
    connection
        .query_row(
            "SELECT COALESCE(julianday(?1) > julianday('now'), 0)",
            [lease_expires_at],
            |row| row.get(0),
        )
        .map_err(DbError::from)
}
