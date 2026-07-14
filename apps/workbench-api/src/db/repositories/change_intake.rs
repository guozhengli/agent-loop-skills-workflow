use rusqlite::{params, OptionalExtension, Row, Transaction, TransactionBehavior};
use serde_json::Value;

use crate::change_intake_authority::{
    authority_digest_in_transaction, committed_authority_digest_in_transaction,
};
use crate::db::{Database, DbError};
use crate::domain::change_intake::{
    ChangeDiscoveryAuthority, ChangeIntakeConfirmation, ChangeIntakeInteraction,
    ChangeIntakeProposal, ChangeIntakeRecord, ChangeIntakeSession, ChangeIntakeStage,
    ChangeIntakeStatus, ChangeRoute, CurrentDeliveryDisposition, DraftDemandAuthority,
    MaterializationIntent, MaterializationIntentStatus, NewChangeIntakeConfirmation,
    NewChangeIntakeRecord, NewChangeIntakeSession, NewMaterializationIntent, ReplacementAuthority,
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

pub(crate) struct MaterializationCommitExpected<'a> {
    pub confirmation: &'a ChangeIntakeConfirmation,
    pub record: &'a NewChangeIntakeRecord,
    pub expected_state: &'a Value,
}

pub(crate) struct CompletedMaterializationExpected<'a> {
    pub record: &'a NewChangeIntakeRecord,
    pub expected_state: &'a Value,
    pub blocked_reason: &'a str,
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

    pub(crate) fn commit_materialization<F>(
        &self,
        intent_id: &ChangeIntakeMaterializationIntentId,
        owner_token: &str,
        expected_revision: i64,
        expected: MaterializationCommitExpected<'_>,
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
            if confirmation != *expected.confirmation
                || confirmation.id != intent.confirmation_id
                || confirmation.subject_hash != intent.subject_hash
                || confirmation.selected_route != intent.route
                || expected.record.confirmation_id != intent.confirmation_id
                || expected.record.selected_route != intent.route
                || expected.record.session_id != intent.session_id
                || intent.expected_state != *expected.expected_state
            {
                return Err(DbError::ChangeIntakeConflict);
            }
            if !record_matches_intent_expected_state(&intent, expected.record)? {
                return Err(DbError::ChangeIntakeConflict);
            }
            let replacement = replacement_from_intent(&intent)?;
            let change_discovery = change_discovery_from_intent(&intent)?;
            let draft_demand = draft_demand_from_intent(&intent)?;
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
            insert_or_validate_replacement(&transaction, replacement.as_ref())?;
            insert_or_validate_change_discovery(&transaction, change_discovery.as_ref())?;
            insert_or_validate_draft_demand(&transaction, draft_demand.as_ref())?;

            if let Some(existing) =
                find_record_by_session(&transaction, &expected.record.session_id)?
            {
                if !final_record_matches(&existing, expected.record) {
                    return Err(DbError::ChangeIntakeConflict);
                }
            } else {
                insert_record(&transaction, expected.record)?;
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
                [expected.record.session_id.as_str()],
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
            let stored = find_record_by_session(&transaction, &expected.record.session_id)?
                .ok_or(DbError::NotFound)?;
            transaction.commit()?;
            Ok(stored)
        })
    }

    pub(crate) fn reconcile_completed_materialization<F>(
        &self,
        intent_id: &ChangeIntakeMaterializationIntentId,
        owner_token: &str,
        expected_revision: i64,
        expected: CompletedMaterializationExpected<'_>,
        validate_files: F,
    ) -> Result<CompletedMaterializationReconciliation, DbError>
    where
        F: FnOnce(&MaterializationIntent) -> Result<(), DbError>,
    {
        self.db.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
            let intent = find_intent(&transaction, intent_id)?.ok_or(DbError::NotFound)?;
            if intent.expected_state != *expected.expected_state {
                return Err(DbError::ChangeIntakeConflict);
            }
            let expected_replacement = replacement_from_intent(&intent)?;
            let expected_change_discovery = change_discovery_from_intent(&intent)?;
            let expected_draft_demand = draft_demand_from_intent(&intent)?;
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
                    && confirmation.proposal_hash == expected.record.proposal_hash
                    && confirmation.session_id == intent.session_id
            });
            let record_matches = record
                .as_ref()
                .is_some_and(|record| final_record_matches(record, expected.record));
            let files_match = match validate_files(&intent) {
                Ok(()) => true,
                Err(DbError::ChangeIntakeConflict) => false,
                Err(error) => return Err(error),
            };
            let expected_state_matches =
                record_matches_intent_expected_state(&intent, expected.record).unwrap_or(false);
            let replacement_matches = replacement_authority_matches_in_connection(
                &transaction,
                expected_replacement.as_ref(),
                true,
            )?;
            let change_discovery_matches = change_discovery_matches_in_connection(
                &transaction,
                expected_change_discovery.as_ref(),
                true,
            )?;
            let draft_demand_matches = draft_demand_matches_in_connection(
                &transaction,
                expected_draft_demand.as_ref(),
                true,
            )?;
            let consistent = authority_matches
                && confirmation_matches
                && record_matches
                && files_match
                && expected_state_matches
                && replacement_matches
                && change_discovery_matches
                && draft_demand_matches;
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
                    params![expected.blocked_reason, intent.session_id.as_str()],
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

    pub fn replacement_authority_matches(
        &self,
        replacement: Option<&ReplacementAuthority>,
        allow_historical_progression: bool,
    ) -> Result<bool, DbError> {
        self.db.with_connection(|connection| {
            replacement_authority_matches_in_connection(
                connection,
                replacement,
                allow_historical_progression,
            )
        })
    }

    pub fn route_authority_matches(
        &self,
        change_discovery: Option<&ChangeDiscoveryAuthority>,
        draft_demand: Option<&DraftDemandAuthority>,
        allow_historical_progression: bool,
    ) -> Result<bool, DbError> {
        self.db.with_connection(|connection| {
            Ok(change_discovery_matches_in_connection(
                connection,
                change_discovery,
                allow_historical_progression,
            )? && draft_demand_matches_in_connection(
                connection,
                draft_demand,
                allow_historical_progression,
            )?)
        })
    }
}

fn replacement_from_intent(
    intent: &MaterializationIntent,
) -> Result<Option<ReplacementAuthority>, DbError> {
    match intent.expected_state.get("replacement") {
        None | Some(Value::Null) => Ok(None),
        Some(value) => serde_json::from_value(value.clone())
            .map(Some)
            .map_err(DbError::from),
    }
}

fn change_discovery_from_intent(
    intent: &MaterializationIntent,
) -> Result<Option<ChangeDiscoveryAuthority>, DbError> {
    optional_expected_authority(&intent.expected_state, "change_discovery")
}

fn draft_demand_from_intent(
    intent: &MaterializationIntent,
) -> Result<Option<DraftDemandAuthority>, DbError> {
    optional_expected_authority(&intent.expected_state, "draft_demand")
}

fn optional_expected_authority<T: serde::de::DeserializeOwned>(
    expected_state: &Value,
    field: &str,
) -> Result<Option<T>, DbError> {
    match expected_state.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => serde_json::from_value(value.clone())
            .map(Some)
            .map_err(DbError::from),
    }
}

fn insert_or_validate_change_discovery(
    connection: &rusqlite::Connection,
    discovery: Option<&ChangeDiscoveryAuthority>,
) -> Result<(), DbError> {
    let Some(discovery) = discovery else {
        return Ok(());
    };
    if change_discovery_matches_in_connection(connection, Some(discovery), false)? {
        return Ok(());
    }
    let existing: i64 = connection.query_row(
        "SELECT COUNT(*) FROM discovery_sessions
         WHERE id = ?1 OR origin_change_intake_id = ?2",
        params![discovery.id, discovery.origin_change_intake_id],
        |row| row.get(0),
    )?;
    if existing != 0 {
        return Err(DbError::ChangeIntakeConflict);
    }
    let source_valid = connection.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM change_intake_sessions intake
           JOIN demands demand ON demand.id = intake.demand_id
           JOIN source_of_truth_snapshots snapshot ON snapshot.id = intake.source_snapshot_id
           WHERE intake.id = ?1 AND intake.status = 'materializing'
             AND intake.project_id = ?2 AND intake.demand_id = ?3
             AND demand.status = 'change_requested'
             AND snapshot.id = ?4 AND snapshot.status = 'current'
         )",
        params![
            discovery.origin_change_intake_id,
            discovery.project_id,
            discovery.demand_id,
            discovery.parent_snapshot_id,
        ],
        |row| row.get::<_, bool>(0),
    )?;
    if !source_valid {
        return Err(DbError::ChangeIntakeConflict);
    }
    connection.execute(
        "INSERT INTO discovery_sessions
         (id, project_id, demand_id, policy_id, policy_version, policy_hash,
          acknowledgement_id, presentation_locale, presentation_version,
          presentation_hash, presentation_acknowledgement_id, status, no_progress_count,
          origin_change_intake_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'created', 0, ?12)",
        params![
            discovery.id,
            discovery.project_id,
            discovery.demand_id,
            discovery.policy.policy_id,
            discovery.policy.version,
            discovery.policy.content_hash,
            discovery.acknowledgement_id,
            discovery.presentation.locale,
            discovery.presentation.presentation_version,
            discovery.presentation.presentation_hash,
            discovery.presentation_acknowledgement_id,
            discovery.origin_change_intake_id,
        ],
    )?;
    for domain in &discovery.domains {
        connection.execute(
            "INSERT INTO discovery_domain_statuses
             (session_id, domain, status, reason, focused_attempts)
             VALUES (?1, ?2, ?3, ?4, 0)",
            params![discovery.id, domain.domain, domain.status, domain.reason],
        )?;
    }
    for gate in crate::domain::discovery::REQUIRED_READINESS_GATES {
        connection.execute(
            "INSERT INTO discovery_readiness_gates (session_id, gate, passed)
             VALUES (?1, ?2, 0)",
            params![discovery.id, gate.as_str()],
        )?;
    }
    connection.execute(
        "INSERT INTO confirmation_records
         (id, project_id, demand_id, session_id, checkpoint, subject_type,
          subject_id, subject_hash, confirmed_by)
         VALUES (?1, ?2, ?3, ?4, 'policy_acknowledgement',
                 'system_loop_policy', ?5, ?6, 'user')",
        params![
            stable_repository_id("confirmation", &[&discovery.id]),
            discovery.project_id,
            discovery.demand_id,
            discovery.id,
            format!(
                "{}@{}",
                discovery.policy.policy_id, discovery.policy.version
            ),
            discovery.policy.content_hash,
        ],
    )?;
    let demand_changed = connection.execute(
        "UPDATE demands SET status = 'discovering', updated_at = CURRENT_TIMESTAMP
         WHERE id = ?1 AND status = 'change_requested'",
        [discovery.demand_id.as_str()],
    )?;
    if demand_changed != 1
        || !change_discovery_matches_in_connection(connection, Some(discovery), false)?
    {
        return Err(DbError::ChangeIntakeConflict);
    }
    Ok(())
}

fn change_discovery_matches_in_connection(
    connection: &rusqlite::Connection,
    discovery: Option<&ChangeDiscoveryAuthority>,
    allow_historical_progression: bool,
) -> Result<bool, DbError> {
    let Some(discovery) = discovery else {
        return Ok(true);
    };
    let session_matches = connection
        .query_row(
            "SELECT project_id = ?2 AND demand_id = ?3 AND policy_id = ?4
                    AND policy_version = ?5 AND policy_hash = ?6
                    AND acknowledgement_id = ?7 AND presentation_locale = ?8
                    AND presentation_version = ?9 AND presentation_hash = ?10
                    AND presentation_acknowledgement_id = ?11
                    AND ((?13 = 0 AND status = 'created') OR (?13 = 1 AND status IN (
                      'created', 'clarifying', 'drafting', 'review_ready',
                      'awaiting_freeze_confirmation', 'frozen', 'planning_tasks',
                      'awaiting_plan_confirmation', 'completed', 'blocked', 'paused',
                      'cancelled', 'policy_violation'
                    )))
                    AND ((?13 = 0 AND no_progress_count = 0)
                         OR (?13 = 1 AND no_progress_count >= 0))
                    AND origin_change_intake_id = ?12
             FROM discovery_sessions WHERE id = ?1",
            params![
                discovery.id,
                discovery.project_id,
                discovery.demand_id,
                discovery.policy.policy_id,
                discovery.policy.version,
                discovery.policy.content_hash,
                discovery.acknowledgement_id,
                discovery.presentation.locale,
                discovery.presentation.presentation_version,
                discovery.presentation.presentation_hash,
                discovery.presentation_acknowledgement_id,
                discovery.origin_change_intake_id,
                i64::from(allow_historical_progression),
            ],
            |row| row.get::<_, bool>(0),
        )
        .optional()?
        .unwrap_or(false);
    if !session_matches {
        return Ok(false);
    }
    let domains = load_change_discovery_domains(connection, &discovery.id)?;
    let gates: i64 = connection.query_row(
        "SELECT COUNT(*) FROM discovery_readiness_gates WHERE session_id = ?1",
        [discovery.id.as_str()],
        |row| row.get(0),
    )?;
    let policy_confirmation: i64 = connection.query_row(
        "SELECT COUNT(*) FROM confirmation_records
         WHERE session_id = ?1 AND checkpoint = 'policy_acknowledgement'
           AND subject_type = 'system_loop_policy' AND subject_id = ?2
           AND subject_hash = ?3",
        params![
            discovery.id,
            format!(
                "{}@{}",
                discovery.policy.policy_id, discovery.policy.version
            ),
            discovery.policy.content_hash,
        ],
        |row| row.get(0),
    )?;
    let parent_valid: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM source_of_truth_snapshots snapshot
         WHERE snapshot.id = ?1 AND snapshot.demand_id = ?2 AND (
           snapshot.status = 'current' OR (?3 = 1 AND snapshot.status = 'superseded'
             AND EXISTS(SELECT 1 FROM source_of_truth_snapshots successor
               WHERE successor.demand_id = snapshot.demand_id
                 AND successor.status = 'current' AND successor.id <> snapshot.id))
         ))",
        params![
            discovery.parent_snapshot_id,
            discovery.demand_id,
            i64::from(allow_historical_progression)
        ],
        |row| row.get(0),
    )?;
    let domains_valid = if allow_historical_progression {
        domains.len() == discovery.domains.len()
            && domains.iter().all(|domain| {
                discovery
                    .domains
                    .iter()
                    .any(|expected| expected.domain == domain.domain)
                    && matches!(
                        domain.status.as_str(),
                        "unresolved"
                            | "confirmed"
                            | "not_applicable_with_reason"
                            | "blocked_for_user_decision"
                    )
            })
    } else {
        domains == discovery.domains
            && connection.query_row(
                "SELECT COUNT(*) FROM discovery_readiness_gates
                 WHERE session_id = ?1 AND passed = 0",
                [discovery.id.as_str()],
                |row| row.get::<_, i64>(0),
            )? == crate::domain::discovery::REQUIRED_READINESS_GATES.len() as i64
    };
    Ok(domains_valid
        && gates == crate::domain::discovery::REQUIRED_READINESS_GATES.len() as i64
        && policy_confirmation == 1
        && parent_valid)
}

fn load_change_discovery_domains(
    connection: &rusqlite::Connection,
    session_id: &str,
) -> Result<Vec<crate::domain::change_intake::ChangeDiscoveryDomainAuthority>, DbError> {
    let mut statement = connection.prepare(
        "SELECT domain, status, reason FROM discovery_domain_statuses
         WHERE session_id = ?1 ORDER BY rowid",
    )?;
    let rows = statement.query_map([session_id], |row| {
        Ok(
            crate::domain::change_intake::ChangeDiscoveryDomainAuthority {
                domain: row.get(0)?,
                status: row.get(1)?,
                reason: row.get(2)?,
            },
        )
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
}

fn insert_or_validate_draft_demand(
    connection: &rusqlite::Connection,
    demand: Option<&DraftDemandAuthority>,
) -> Result<(), DbError> {
    let Some(demand) = demand else {
        return Ok(());
    };
    if draft_demand_matches_in_connection(connection, Some(demand), false)? {
        return Ok(());
    }
    let existing: i64 = connection.query_row(
        "SELECT COUNT(*) FROM demands WHERE id = ?1 OR origin_change_intake_id = ?2",
        params![demand.id, demand.origin_change_intake_id],
        |row| row.get(0),
    )?;
    if existing != 0 {
        return Err(DbError::ChangeIntakeConflict);
    }
    connection.execute(
        "INSERT INTO demands
         (id, project_id, title, raw_text, status, is_current,
          origin_change_intake_id, parent_demand_id)
         VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7)",
        params![
            demand.id,
            demand.project_id,
            demand.title,
            demand.raw_text,
            demand.status,
            demand.origin_change_intake_id,
            demand.parent_demand_id,
        ],
    )?;
    if draft_demand_matches_in_connection(connection, Some(demand), false)? {
        Ok(())
    } else {
        Err(DbError::ChangeIntakeConflict)
    }
}

fn draft_demand_matches_in_connection(
    connection: &rusqlite::Connection,
    demand: Option<&DraftDemandAuthority>,
    allow_historical_progression: bool,
) -> Result<bool, DbError> {
    let Some(demand) = demand else {
        return Ok(true);
    };
    connection
        .query_row(
            "SELECT project_id = ?2 AND title = ?3 AND raw_text = ?4
                    AND ((?8 = 0 AND status = ?5 AND is_current = 0) OR
                         (?8 = 1 AND status IN (
                           'draft', 'backlog', 'discovering', 'review_ready', 'frozen',
                           'planned', 'executing', 'awaiting_acceptance', 'accepted',
                           'change_requested', 'blocked', 'paused', 'cancelled'
                         )))
                    AND origin_change_intake_id = ?6
                    AND parent_demand_id = ?7
             FROM demands WHERE id = ?1",
            params![
                demand.id,
                demand.project_id,
                demand.title,
                demand.raw_text,
                demand.status,
                demand.origin_change_intake_id,
                demand.parent_demand_id,
                i64::from(allow_historical_progression),
            ],
            |row| row.get::<_, bool>(0),
        )
        .optional()
        .map(|value| value.unwrap_or(false))
        .map_err(DbError::from)
}

fn stable_repository_id(prefix: &str, parts: &[&str]) -> String {
    use sha2::{Digest, Sha256};

    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_be_bytes());
        hasher.update(part.as_bytes());
    }
    format!("{prefix}_{:x}", hasher.finalize())
}

fn insert_or_validate_replacement(
    connection: &rusqlite::Connection,
    replacement: Option<&ReplacementAuthority>,
) -> Result<(), DbError> {
    let Some(replacement) = replacement else {
        return Ok(());
    };
    if replacement_authority_matches_in_connection(connection, Some(replacement), false)? {
        return Ok(());
    }
    let existing_rows: i64 = connection.query_row(
        "SELECT
           (SELECT COUNT(*) FROM delivery_plans WHERE id = ?1 OR origin_change_intake_id = ?5)
           + (SELECT COUNT(*) FROM user_stories WHERE id = ?2 OR origin_change_intake_id = ?5)
           + (SELECT COUNT(*) FROM internal_tasks WHERE id = ?3 OR origin_change_intake_id = ?5)
           + (SELECT COUNT(*) FROM loop_contracts WHERE id = ?4 OR origin_change_intake_id = ?5)",
        params![
            replacement.plan.id,
            replacement.story.id,
            replacement.task.id,
            replacement.contract.id,
            replacement.plan.origin_change_intake_id,
        ],
        |row| row.get(0),
    )?;
    if existing_rows != 0 {
        return Err(DbError::ChangeIntakeConflict);
    }
    let source_is_valid = connection.query_row(
        "SELECT EXISTS(
           SELECT 1
           FROM change_intake_sessions intake
           JOIN demands d ON d.id = intake.demand_id
           JOIN internal_tasks old_task ON old_task.id = intake.task_id
           JOIN user_stories old_story ON old_story.id = old_task.story_id
           JOIN delivery_plans old_plan ON old_plan.id = old_task.delivery_plan_id
           JOIN loop_contracts old_contract ON old_contract.id = intake.loop_contract_id
           JOIN source_of_truth_snapshots snapshot ON snapshot.id = intake.source_snapshot_id
           WHERE intake.id = ?1 AND intake.status = 'materializing'
             AND d.id = ?2 AND d.status = 'change_requested'
             AND old_task.id = ?3 AND old_task.status = 'change_requested'
             AND old_story.id = ?4 AND old_plan.id = ?5
             AND old_contract.id = ?6 AND old_contract.status = 'confirmed'
             AND snapshot.id = ?7 AND snapshot.status = 'current'
             AND snapshot.content_hash = ?8
         )",
        params![
            replacement.plan.origin_change_intake_id,
            replacement.plan.demand_id,
            replacement.task.replaces_task_id,
            replacement.story.replaces_story_id,
            replacement.plan.replaces_delivery_plan_id,
            replacement.contract.replaces_contract_id,
            replacement.plan.source_snapshot_id,
            replacement.contract.source_snapshot_hash,
        ],
        |row| row.get::<_, bool>(0),
    )?;
    if !source_is_valid {
        return Err(DbError::ChangeIntakeConflict);
    }

    connection.execute(
        "INSERT INTO delivery_plans
         (id, session_id, demand_id, source_snapshot_id, content_hash, status, origin_kind,
          origin_change_intake_id, replaces_delivery_plan_id)
         VALUES (?1, NULL, ?2, ?3, ?4, 'contracts_generated',
                 'change_intake_replacement', ?5, ?6)",
        params![
            replacement.plan.id,
            replacement.plan.demand_id,
            replacement.plan.source_snapshot_id,
            replacement.plan.content_hash,
            replacement.plan.origin_change_intake_id,
            replacement.plan.replaces_delivery_plan_id,
        ],
    )?;
    connection.execute(
        "INSERT INTO user_stories
         (id, demand_id, delivery_plan_id, source_snapshot_id, title, body, status,
          acceptance_criteria_json, sort_order, replaces_story_id, origin_change_intake_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'draft', ?7, 0, ?8, ?9)",
        params![
            replacement.story.id,
            replacement.story.demand_id,
            replacement.story.delivery_plan_id,
            replacement.story.source_snapshot_id,
            replacement.story.title,
            replacement.story.body,
            serde_json::to_string(&replacement.story.acceptance_criteria)?,
            replacement.story.replaces_story_id,
            replacement.story.origin_change_intake_id,
        ],
    )?;
    connection.execute(
        "INSERT INTO internal_tasks
         (id, story_id, demand_id, project_id, delivery_plan_id, source_snapshot_id,
          loop_contract_id, title, body, status, task_context_hash, planned_contract_goal,
          sort_order, replaces_task_id, origin_change_intake_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'not_started', ?10, ?11, 0,
                 ?12, ?13)",
        params![
            replacement.task.id,
            replacement.task.story_id,
            replacement.task.demand_id,
            replacement.task.project_id,
            replacement.task.delivery_plan_id,
            replacement.task.source_snapshot_id,
            replacement.task.loop_contract_id,
            replacement.task.title,
            replacement.task.body,
            replacement.task.task_context_hash,
            replacement.task.planned_contract_goal,
            replacement.task.replaces_task_id,
            replacement.task.origin_change_intake_id,
        ],
    )?;
    let contract = &replacement.contract;
    let terms = &contract.terms;
    connection.execute(
        "INSERT INTO loop_contracts
         (id, project_id, demand_id, task_id, source_snapshot_id, source_snapshot_hash,
          task_context_hash, version, status, loop_type, goal, inputs_json,
          allowed_actions_json, forbidden_actions_json, success_criteria_json,
          stop_conditions_json, violation_conditions_json, retry_policy_json,
          human_decision_points_json, verification_commands_json, evidence_required_json,
          downstream_effects_json, decision_boundary_json, max_attempts,
          max_wall_clock_seconds, no_progress_attempts, command_timeout_seconds,
          max_output_bytes, max_agent_turns, replaces_contract_id, origin_change_intake_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, 'draft', ?8, ?9, ?10, ?11, ?12,
                 ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25,
                 ?26, ?27, ?28, ?29)",
        params![
            contract.id,
            contract.project_id,
            contract.demand_id,
            contract.task_id,
            contract.source_snapshot_id,
            contract.source_snapshot_hash,
            contract.task_context_hash,
            terms.loop_type,
            terms.goal,
            serde_json::to_string(&terms.inputs)?,
            serde_json::to_string(&terms.allowed_actions)?,
            serde_json::to_string(&terms.forbidden_actions)?,
            serde_json::to_string(&terms.success_criteria)?,
            serde_json::to_string(&terms.stop_conditions)?,
            serde_json::to_string(&terms.violation_conditions)?,
            serde_json::to_string(&terms.retry_policy)?,
            serde_json::to_string(&terms.human_decision_points)?,
            serde_json::to_string(&terms.verification_commands)?,
            serde_json::to_string(&terms.evidence_required)?,
            serde_json::to_string(&terms.downstream_effects)?,
            serde_json::to_string(&terms.decision_boundary)?,
            terms.budgets.max_attempts,
            terms.budgets.max_wall_clock_seconds,
            terms.budgets.no_progress_attempts,
            terms.budgets.command_timeout_seconds,
            terms.budgets.max_output_bytes,
            terms.budgets.max_agent_turns,
            contract.replaces_contract_id,
            contract.origin_change_intake_id,
        ],
    )?;
    if replacement_authority_matches_in_connection(connection, Some(replacement), false)? {
        Ok(())
    } else {
        Err(DbError::ChangeIntakeConflict)
    }
}

pub(super) fn replacement_authority_matches_in_connection(
    connection: &rusqlite::Connection,
    replacement: Option<&ReplacementAuthority>,
    allow_historical_progression: bool,
) -> Result<bool, DbError> {
    let Some(replacement) = replacement else {
        return Ok(true);
    };
    let terms = &replacement.contract.terms;
    connection
        .query_row(
            "SELECT
               p.session_id IS NULL AND p.demand_id = ?2 AND p.source_snapshot_id = ?3
               AND p.content_hash = ?4 AND p.status = 'contracts_generated'
               AND p.origin_kind = 'change_intake_replacement'
               AND p.origin_change_intake_id = ?5 AND p.replaces_delivery_plan_id = ?6
               AND story.demand_id = ?7 AND story.delivery_plan_id = ?1
               AND story.source_snapshot_id = ?3 AND story.title = ?8 AND story.body = ?9
               AND story.status = 'draft' AND story.acceptance_criteria_json = ?10
               AND story.replaces_story_id = ?11 AND story.origin_change_intake_id = ?5
               AND task.story_id = story.id AND task.demand_id = ?2 AND task.project_id = ?12
               AND task.delivery_plan_id = ?1 AND task.source_snapshot_id = ?3
               AND task.loop_contract_id = contract.id AND task.title = ?13 AND task.body = ?14
               AND task.task_context_hash = ?15 AND task.planned_contract_goal = ?16
               AND task.replaces_task_id = ?17 AND task.origin_change_intake_id = ?5
               AND contract.project_id = ?12 AND contract.demand_id = ?2
               AND contract.source_snapshot_id = ?3 AND contract.source_snapshot_hash = ?18
               AND contract.task_context_hash = ?15 AND contract.version = 1
               AND contract.loop_type = ?19 AND contract.goal = ?20
               AND contract.inputs_json = ?21 AND contract.allowed_actions_json = ?22
               AND contract.forbidden_actions_json = ?23 AND contract.success_criteria_json = ?24
               AND contract.stop_conditions_json = ?25 AND contract.violation_conditions_json = ?26
               AND contract.retry_policy_json = ?27 AND contract.human_decision_points_json = ?28
               AND contract.verification_commands_json = ?29 AND contract.evidence_required_json = ?30
               AND contract.downstream_effects_json = ?31 AND contract.decision_boundary_json = ?32
               AND contract.max_attempts = ?33 AND contract.max_wall_clock_seconds = ?34
               AND contract.no_progress_attempts = ?35 AND contract.command_timeout_seconds = ?36
               AND contract.max_output_bytes = ?37 AND contract.max_agent_turns = ?38
               AND contract.replaces_contract_id = ?39 AND contract.origin_change_intake_id = ?5
               AND snapshot.content_hash = ?18
               AND old_task.status = 'change_requested'
               AND (
                 (?43 = 0 AND snapshot.status = 'current'
                  AND contract.status = 'draft' AND task.status = 'not_started'
                  AND old_contract.status = 'confirmed' AND demand.status = 'change_requested')
                 OR
                 (?43 = 1
                  AND (snapshot.status = 'current' OR (
                    snapshot.status = 'superseded' AND EXISTS(
                      SELECT 1 FROM source_of_truth_snapshots successor
                      WHERE successor.demand_id = snapshot.demand_id
                        AND successor.status = 'current' AND successor.id <> snapshot.id
                    )
                  ))
                  AND (
                    (contract.status = 'draft' AND task.status = 'not_started'
                     AND old_contract.status = 'confirmed'
                     AND demand.status = 'change_requested')
                    OR
                    (snapshot.status = 'superseded'
                     AND contract.status = 'draft' AND task.status = 'not_started'
                     AND old_contract.status = 'superseded'
                     AND demand.status IN (
                       'planned', 'executing', 'awaiting_acceptance', 'accepted',
                       'change_requested', 'blocked', 'paused'
                     ))
                    OR
                    (contract.status = 'rejected' AND task.status = 'not_started'
                     AND old_contract.status = 'confirmed'
                     AND demand.status = 'change_requested')
                    OR
                    (contract.status = 'confirmed' AND old_contract.status = 'superseded'
                     AND task.status IN (
                       'ready', 'running', 'verifying', 'change_requested',
                       'passed', 'warning', 'failed', 'blocked'
                     )
                     AND demand.status IN (
                       'planned', 'executing', 'awaiting_acceptance', 'accepted',
                       'change_requested', 'blocked', 'paused'
                     ))
                    OR
                    (contract.status = 'superseded' AND old_contract.status = 'superseded'
                     AND task.status IN ('not_started', 'change_requested')
                     AND demand.status IN ('change_requested', 'planned', 'blocked', 'paused'))
                  ))
               )
               AND (SELECT COUNT(*) FROM delivery_plans WHERE origin_change_intake_id = ?5) = 1
               AND (SELECT COUNT(*) FROM user_stories WHERE origin_change_intake_id = ?5) = 1
               AND (SELECT COUNT(*) FROM internal_tasks WHERE origin_change_intake_id = ?5) = 1
               AND (SELECT COUNT(*) FROM loop_contracts WHERE origin_change_intake_id = ?5) = 1
             FROM delivery_plans p
             JOIN user_stories story ON story.id = ?40
             JOIN internal_tasks task ON task.id = ?41
             JOIN loop_contracts contract ON contract.id = ?42 AND contract.task_id = task.id
             JOIN internal_tasks old_task ON old_task.id = ?17
             JOIN loop_contracts old_contract ON old_contract.id = ?39
             JOIN demands demand ON demand.id = ?2
             JOIN source_of_truth_snapshots snapshot ON snapshot.id = ?3
             WHERE p.id = ?1",
            params![
                replacement.plan.id,
                replacement.plan.demand_id,
                replacement.plan.source_snapshot_id,
                replacement.plan.content_hash,
                replacement.plan.origin_change_intake_id,
                replacement.plan.replaces_delivery_plan_id,
                replacement.story.demand_id,
                replacement.story.title,
                replacement.story.body,
                serde_json::to_string(&replacement.story.acceptance_criteria)?,
                replacement.story.replaces_story_id,
                replacement.task.project_id,
                replacement.task.title,
                replacement.task.body,
                replacement.task.task_context_hash,
                replacement.task.planned_contract_goal,
                replacement.task.replaces_task_id,
                replacement.contract.source_snapshot_hash,
                terms.loop_type,
                terms.goal,
                serde_json::to_string(&terms.inputs)?,
                serde_json::to_string(&terms.allowed_actions)?,
                serde_json::to_string(&terms.forbidden_actions)?,
                serde_json::to_string(&terms.success_criteria)?,
                serde_json::to_string(&terms.stop_conditions)?,
                serde_json::to_string(&terms.violation_conditions)?,
                serde_json::to_string(&terms.retry_policy)?,
                serde_json::to_string(&terms.human_decision_points)?,
                serde_json::to_string(&terms.verification_commands)?,
                serde_json::to_string(&terms.evidence_required)?,
                serde_json::to_string(&terms.downstream_effects)?,
                serde_json::to_string(&terms.decision_boundary)?,
                terms.budgets.max_attempts,
                terms.budgets.max_wall_clock_seconds,
                terms.budgets.no_progress_attempts,
                terms.budgets.command_timeout_seconds,
                terms.budgets.max_output_bytes,
                terms.budgets.max_agent_turns,
                replacement.contract.replaces_contract_id,
                replacement.story.id,
                replacement.task.id,
                replacement.contract.id,
                i64::from(allow_historical_progression),
            ],
            |row| row.get::<_, bool>(0),
        )
        .optional()
        .map(|value| value.unwrap_or(false))
        .map_err(DbError::from)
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
