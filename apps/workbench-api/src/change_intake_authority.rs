use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::ai_dev_fs::acceptance::{render as render_acceptance, sha256, AcceptanceProjection};
use crate::ai_dev_fs::file_transaction::read;
use crate::ai_dev_fs::snapshot::{current_projection_matches, verify_snapshot, SnapshotError};
use crate::db::repositories::change_intake::map_change_intake_session;
use crate::db::{Database, DbError};
use crate::domain::change_intake::{
    ChangeIntakeConfirmation, ChangeIntakeProposal, ChangeIntakeSession,
};
use crate::domain::ids::{
    ChangeIntakeSessionId, DemandId, DiscoverySessionId, SourceOfTruthSnapshotId,
};
use crate::domain::policy::{PolicyPresentationReference, PolicyReference};
use crate::domain::source_of_truth::{SourceOfTruthSnapshot, SourceOfTruthStatus};
use crate::services::change_intake_service::{
    canonical_confirmation_subject_hash, canonical_proposal_hash,
};

const ACTIVE_RUN_STATUSES: &str = "'queued','preparing','running','verifying','reviewing'";

#[derive(Debug, Serialize)]
struct AuthorityDigestInput {
    session: Value,
    proposal: Value,
    confirmation: Value,
    demand: Value,
    task: Value,
    run: Value,
    contract: Value,
    snapshot: Value,
    acceptance: Value,
    policy_acknowledgement_exists: bool,
    presentation_acknowledgement_exists: bool,
    evidence_summaries: Vec<Value>,
    confirmed_context_hash: String,
}

#[derive(Debug)]
struct AuthorityContext {
    session_json: String,
    session_context_hash: String,
    project_root: String,
    project_id: String,
    demand_id: String,
    demand_title: String,
    demand_raw_text: String,
    demand_status: String,
    demand_is_current: bool,
    task_id: String,
    task_status: String,
    task_context_hash: String,
    task_source_snapshot_id: String,
    task_loop_contract_id: String,
    run_id: String,
    run_status: String,
    run_task_id: String,
    run_loop_contract_id: String,
    run_source_snapshot_id: String,
    run_source_snapshot_hash: String,
    run_task_context_hash: String,
    loop_contract_id: String,
    contract_status: String,
    source_snapshot_id: String,
    snapshot_status: String,
    snapshot_hash: String,
    snapshot_discovery_session_id: Option<String>,
    snapshot_policy_id: String,
    snapshot_policy_version: String,
    snapshot_policy_hash: String,
    snapshot_version: i64,
    snapshot_manifest_path: String,
    snapshot_project_sot_path: String,
    snapshot_prd_path: String,
    snapshot_architecture_path: String,
    snapshot_ui_spec_path: String,
    snapshot_test_plan_path: String,
    snapshot_acceptance_path: String,
    snapshot_decision_boundary_path: String,
    acceptance_id: String,
    acceptance_project_id: String,
    acceptance_demand_id: String,
    acceptance_task_id: String,
    acceptance_run_id: String,
    acceptance_decision: String,
    acceptance_reason: Option<String>,
    acceptance_policy: PolicyReference,
    acceptance_policy_acknowledgement_id: String,
    acceptance_presentation: Option<PolicyPresentationReference>,
    acceptance_presentation_acknowledgement_id: Option<String>,
    acceptance_source_snapshot_id: String,
    acceptance_source_snapshot_hash: String,
    acceptance_task_context_hash: String,
    acceptance_loop_contract_id: String,
    acceptance_loop_contract_hash: String,
    acceptance_evidence_manifest_hash: String,
    acceptance_change_summary_hash: String,
    acceptance_reviewer_result_hash: String,
    acceptance_record_path: String,
    acceptance_record_hash: String,
    acceptance_knowledge_candidate_id: Option<String>,
    acceptance_created_at: String,
    policy: PolicyReference,
    policy_acknowledgement_id: String,
    presentation: PolicyPresentationReference,
    presentation_acknowledgement_id: String,
    binding_current: bool,
}

struct AuthorityValidation<'a> {
    contract_hash: &'a str,
    policy_acknowledgement_exists: bool,
    presentation_acknowledgement_exists: bool,
    active_run_count: i64,
    current_context_hash: &'a str,
    allow_historical_progression: bool,
    historical_progression_valid: bool,
}

pub(crate) fn authority_digest(
    db: &Database,
    session_id: &ChangeIntakeSessionId,
) -> Result<String, DbError> {
    db.with_connection(|connection| {
        let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Deferred)?;
        let digest = authority_digest_with_mode(&transaction, session_id, false, false)?;
        transaction.commit()?;
        Ok(digest)
    })
}

pub(crate) fn authority_digest_in_transaction(
    transaction: &Transaction<'_>,
    session_id: &ChangeIntakeSessionId,
) -> Result<String, DbError> {
    authority_digest_with_mode(transaction, session_id, false, true)
}

#[doc(hidden)]
pub fn committed_authority_digest(
    db: &Database,
    session_id: &ChangeIntakeSessionId,
) -> Result<String, DbError> {
    db.with_connection(|connection| {
        let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Deferred)?;
        let digest = authority_digest_with_mode(&transaction, session_id, true, true)?;
        transaction.commit()?;
        Ok(digest)
    })
}

#[doc(hidden)]
pub fn raw_committed_authority_digest(
    db: &Database,
    session_id: &ChangeIntakeSessionId,
) -> Result<String, DbError> {
    db.with_connection(|connection| {
        let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Deferred)?;
        let digest = authority_digest_with_mode(&transaction, session_id, true, false)?;
        transaction.commit()?;
        Ok(digest)
    })
}

pub(crate) fn committed_authority_digest_in_transaction(
    transaction: &Transaction<'_>,
    session_id: &ChangeIntakeSessionId,
) -> Result<String, DbError> {
    authority_digest_with_mode(transaction, session_id, true, true)
}

fn authority_digest_with_mode(
    transaction: &Transaction<'_>,
    session_id: &ChangeIntakeSessionId,
    allow_historical_progression: bool,
    validate_canonical: bool,
) -> Result<String, DbError> {
    let context = load_authority_context(transaction, session_id)?.ok_or(DbError::NotFound)?;
    let policy_acknowledgement_exists = policy_acknowledgement_exists(transaction, &context)?;
    let presentation_acknowledgement_exists =
        presentation_acknowledgement_exists(transaction, &context)?;
    let active_run_count = transaction.query_row(
        &format!(
            "SELECT COUNT(*) FROM runs r JOIN internal_tasks t ON t.id = r.task_id
             WHERE t.demand_id = ?1 AND r.status IN ({ACTIVE_RUN_STATUSES})"
        ),
        [&context.demand_id],
        |row| row.get::<_, i64>(0),
    )?;
    let contract_hash = contract_hash(transaction, &context.loop_contract_id)?;
    let evidence_summaries = load_evidence_summaries(transaction, &context.run_id)?;
    let current_context_hash = context_hash(&context, &evidence_summaries)?;
    let historical_progression_valid =
        allow_historical_progression && historical_progression_is_valid(transaction, &context)?;
    let session: Value = serde_json::from_str(&context.session_json)?;
    let canonical_session = load_session(transaction, session_id)?;
    let proposal = load_current_proposal(transaction, session_id)?;
    let confirmation = load_confirmation(transaction, session_id)?;

    validate_authority(
        &context,
        &session,
        AuthorityValidation {
            contract_hash: &contract_hash,
            policy_acknowledgement_exists,
            presentation_acknowledgement_exists,
            active_run_count,
            current_context_hash: &current_context_hash,
            allow_historical_progression,
            historical_progression_valid,
        },
    )?;
    if validate_canonical {
        validate_canonical_chain(&canonical_session, &proposal, &confirmation)?;
    }
    validate_authority_files(&context, allow_historical_progression)?;

    let input = AuthorityDigestInput {
        session,
        proposal: serde_json::to_value(&proposal)?,
        confirmation: serde_json::to_value(&confirmation)?,
        demand: json!({
            "id": context.demand_id,
            "title": context.demand_title,
            "raw_text": context.demand_raw_text,
        }),
        task: json!({
            "id": context.task_id,
            "task_context_hash": context.task_context_hash,
            "source_snapshot_id": context.task_source_snapshot_id,
            "loop_contract_id": context.task_loop_contract_id,
        }),
        run: json!({
            "id": context.run_id,
            "status": context.run_status,
            "task_id": context.run_task_id,
            "loop_contract_id": context.run_loop_contract_id,
            "source_snapshot_id": context.run_source_snapshot_id,
            "source_snapshot_hash": context.run_source_snapshot_hash,
            "task_context_hash": context.run_task_context_hash,
        }),
        contract: json!({
            "id": context.loop_contract_id,
            "status": "confirmed",
            "hash": contract_hash,
        }),
        snapshot: json!({
            "id": context.source_snapshot_id,
            "status": "current",
            "content_hash": context.snapshot_hash,
        }),
        acceptance: json!({
            "id": context.acceptance_id,
            "decision": context.acceptance_decision,
            "reason": context.acceptance_reason,
            "source_snapshot_hash": context.acceptance_source_snapshot_hash,
            "task_context_hash": context.acceptance_task_context_hash,
            "loop_contract_hash": context.acceptance_loop_contract_hash,
            "evidence_manifest_hash": context.acceptance_evidence_manifest_hash,
            "change_summary_hash": context.acceptance_change_summary_hash,
            "reviewer_result_hash": context.acceptance_reviewer_result_hash,
            "record_path": context.acceptance_record_path,
            "record_hash": context.acceptance_record_hash,
        }),
        policy_acknowledgement_exists,
        presentation_acknowledgement_exists,
        evidence_summaries,
        confirmed_context_hash: context.session_context_hash,
    };
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(&input)?)))
}

fn load_authority_context(
    transaction: &Transaction<'_>,
    session_id: &ChangeIntakeSessionId,
) -> Result<Option<AuthorityContext>, DbError> {
    transaction
        .query_row(
            "SELECT json_object(
               'id', s.id, 'project_id', s.project_id, 'demand_id', s.demand_id,
               'acceptance_id', s.acceptance_id, 'run_id', s.run_id, 'task_id', s.task_id,
               'loop_contract_id', s.loop_contract_id, 'source_snapshot_id', s.source_snapshot_id,
               'restarts_session_id', s.restarts_session_id, 'policy_id', s.policy_id,
               'policy_version', s.policy_version, 'policy_hash', s.policy_hash,
               'policy_acknowledgement_id', s.policy_acknowledgement_id,
               'presentation_locale', s.presentation_locale,
               'presentation_version', s.presentation_version,
               'presentation_hash', s.presentation_hash,
               'presentation_acknowledgement_id', s.presentation_acknowledgement_id,
               'status', CASE WHEN s.status IN (
                 'materializing', 'completed', 'materialization_failed'
               ) THEN 'confirmed' ELSE s.status END,
               'resume_status', s.resume_status,
               'stage', CASE WHEN s.status IN (
                 'materializing', 'completed', 'materialization_failed'
               ) THEN 'confirmed' ELSE s.stage END,
               'context_hash', s.context_hash,
               'clarification', json(s.clarification_json),
               'current_proposal_id', s.current_proposal_id, 'selected_route', s.selected_route,
               'current_delivery_disposition', s.current_delivery_disposition,
               'draft_path', s.draft_path),
             s.context_hash, p.root_path, s.project_id, d.id, d.title, d.raw_text, d.status,
             d.is_current,
             t.id, t.status, t.task_context_hash, t.source_snapshot_id, t.loop_contract_id,
             r.id, r.status, r.task_id, r.loop_contract_id, r.source_snapshot_id,
             r.source_snapshot_hash, r.task_context_hash,
             c.id, c.status, snap.id, snap.status, snap.content_hash,
             snap.discovery_session_id, snap.policy_id, snap.policy_version, snap.policy_hash,
             snap.version, snap.manifest_path, snap.project_sot_path, snap.prd_path,
             snap.architecture_path, snap.ui_spec_path, snap.test_plan_path,
             snap.acceptance_path, snap.decision_boundary_path,
             a.id, a.project_id, a.demand_id, a.task_id, a.run_id, a.decision, a.reason,
             a.policy_id, a.policy_version, a.policy_hash, a.policy_acknowledgement_id,
             a.presentation_locale, a.presentation_version, a.presentation_hash,
             a.presentation_acknowledgement_id,
             a.source_snapshot_id, a.source_snapshot_hash, a.task_context_hash, a.loop_contract_id,
             a.loop_contract_hash, a.evidence_manifest_hash, a.change_summary_hash,
             a.reviewer_result_hash, a.record_path, a.record_hash, a.knowledge_candidate_id,
             a.created_at,
             s.policy_id, s.policy_version, s.policy_hash, s.policy_acknowledgement_id,
             s.presentation_locale, s.presentation_version, s.presentation_hash,
             s.presentation_acknowledgement_id,
             COALESCE(
               s.project_id = a.project_id AND s.demand_id = a.demand_id
               AND s.acceptance_id = a.id AND s.run_id = a.run_id AND s.task_id = a.task_id
               AND s.loop_contract_id = a.loop_contract_id
               AND s.source_snapshot_id = a.source_snapshot_id
               AND a.project_id = d.project_id AND a.project_id = t.project_id
               AND a.demand_id = t.demand_id AND a.demand_id = snap.demand_id
               AND a.demand_id = c.demand_id AND a.task_id = r.task_id
               AND a.task_id = c.task_id AND a.loop_contract_id = t.loop_contract_id
               AND a.loop_contract_id = r.loop_contract_id
               AND a.source_snapshot_id = t.source_snapshot_id
               AND a.source_snapshot_id = r.source_snapshot_id
               AND a.source_snapshot_id = c.source_snapshot_id
               AND a.source_snapshot_hash = r.source_snapshot_hash
               AND a.source_snapshot_hash = c.source_snapshot_hash
               AND a.source_snapshot_hash = snap.content_hash
               AND a.task_context_hash = t.task_context_hash
               AND a.task_context_hash = r.task_context_hash
               AND a.task_context_hash = c.task_context_hash,
               0
             )
             FROM change_intake_sessions s
             JOIN projects p ON p.id = s.project_id
             JOIN acceptance_records a ON a.id = s.acceptance_id
             JOIN demands d ON d.id = a.demand_id
             JOIN internal_tasks t ON t.id = a.task_id
             JOIN runs r ON r.id = a.run_id
             JOIN loop_contracts c ON c.id = a.loop_contract_id
             JOIN source_of_truth_snapshots snap ON snap.id = a.source_snapshot_id
             WHERE s.id = ?1",
            [session_id.as_str()],
            |row| {
                Ok(AuthorityContext {
                    session_json: row.get(0)?,
                    session_context_hash: row.get(1)?,
                    project_root: row.get(2)?,
                    project_id: row.get(3)?,
                    demand_id: row.get(4)?,
                    demand_title: row.get(5)?,
                    demand_raw_text: row.get(6)?,
                    demand_status: row.get(7)?,
                    demand_is_current: row.get(8)?,
                    task_id: row.get(9)?,
                    task_status: row.get(10)?,
                    task_context_hash: row.get(11)?,
                    task_source_snapshot_id: row.get(12)?,
                    task_loop_contract_id: row.get(13)?,
                    run_id: row.get(14)?,
                    run_status: row.get(15)?,
                    run_task_id: row.get(16)?,
                    run_loop_contract_id: row.get(17)?,
                    run_source_snapshot_id: row.get(18)?,
                    run_source_snapshot_hash: row.get(19)?,
                    run_task_context_hash: row.get(20)?,
                    loop_contract_id: row.get(21)?,
                    contract_status: row.get(22)?,
                    source_snapshot_id: row.get(23)?,
                    snapshot_status: row.get(24)?,
                    snapshot_hash: row.get(25)?,
                    snapshot_discovery_session_id: row.get(26)?,
                    snapshot_policy_id: row.get(27)?,
                    snapshot_policy_version: row.get(28)?,
                    snapshot_policy_hash: row.get(29)?,
                    snapshot_version: row.get(30)?,
                    snapshot_manifest_path: row.get(31)?,
                    snapshot_project_sot_path: row.get(32)?,
                    snapshot_prd_path: row.get(33)?,
                    snapshot_architecture_path: row.get(34)?,
                    snapshot_ui_spec_path: row.get(35)?,
                    snapshot_test_plan_path: row.get(36)?,
                    snapshot_acceptance_path: row.get(37)?,
                    snapshot_decision_boundary_path: row.get(38)?,
                    acceptance_id: row.get(39)?,
                    acceptance_project_id: row.get(40)?,
                    acceptance_demand_id: row.get(41)?,
                    acceptance_task_id: row.get(42)?,
                    acceptance_run_id: row.get(43)?,
                    acceptance_decision: row.get(44)?,
                    acceptance_reason: row.get(45)?,
                    acceptance_policy: PolicyReference {
                        policy_id: row.get(46)?,
                        version: row.get(47)?,
                        content_hash: row.get(48)?,
                    },
                    acceptance_policy_acknowledgement_id: row.get(49)?,
                    acceptance_presentation: match (
                        row.get::<_, Option<String>>(50)?,
                        row.get::<_, Option<String>>(51)?,
                        row.get::<_, Option<String>>(52)?,
                    ) {
                        (Some(locale), Some(presentation_version), Some(presentation_hash)) => {
                            Some(PolicyPresentationReference {
                                policy_id: row.get(46)?,
                                policy_version: row.get(47)?,
                                policy_hash: row.get(48)?,
                                locale,
                                presentation_version,
                                presentation_hash,
                            })
                        }
                        _ => None,
                    },
                    acceptance_presentation_acknowledgement_id: row.get(53)?,
                    acceptance_source_snapshot_id: row.get(54)?,
                    acceptance_source_snapshot_hash: row.get(55)?,
                    acceptance_task_context_hash: row.get(56)?,
                    acceptance_loop_contract_id: row.get(57)?,
                    acceptance_loop_contract_hash: row.get(58)?,
                    acceptance_evidence_manifest_hash: row.get(59)?,
                    acceptance_change_summary_hash: row.get(60)?,
                    acceptance_reviewer_result_hash: row.get(61)?,
                    acceptance_record_path: row.get(62)?,
                    acceptance_record_hash: row.get(63)?,
                    acceptance_knowledge_candidate_id: row.get(64)?,
                    acceptance_created_at: row.get(65)?,
                    policy: PolicyReference {
                        policy_id: row.get(66)?,
                        version: row.get(67)?,
                        content_hash: row.get(68)?,
                    },
                    policy_acknowledgement_id: row.get(69)?,
                    presentation: PolicyPresentationReference {
                        policy_id: row.get(66)?,
                        policy_version: row.get(67)?,
                        policy_hash: row.get(68)?,
                        locale: row.get(70)?,
                        presentation_version: row.get(71)?,
                        presentation_hash: row.get(72)?,
                    },
                    presentation_acknowledgement_id: row.get(73)?,
                    binding_current: row.get(74)?,
                })
            },
        )
        .optional()
        .map_err(DbError::from)
}

fn validate_authority(
    context: &AuthorityContext,
    session: &Value,
    validation: AuthorityValidation<'_>,
) -> Result<(), DbError> {
    let workflow_state_valid = if validation.allow_historical_progression {
        validation.historical_progression_valid
    } else {
        context.demand_status == "change_requested"
            && context.task_status == "change_requested"
            && context.contract_status == "confirmed"
            && context.snapshot_status == "current"
            && validation.active_run_count == 0
    };
    let valid = session["status"].as_str() == Some("confirmed")
        && workflow_state_valid
        && context.run_status == "passed"
        && context.acceptance_decision == "change_requested"
        && context.binding_current
        && context.project_id == context.acceptance_project_id
        && context.demand_id == context.acceptance_demand_id
        && context.task_id == context.acceptance_task_id
        && context.run_id == context.acceptance_run_id
        && context.loop_contract_id == context.acceptance_loop_contract_id
        && context.source_snapshot_id == context.acceptance_source_snapshot_id
        && context.snapshot_hash == context.acceptance_source_snapshot_hash
        && context.task_context_hash == context.acceptance_task_context_hash
        && validation.contract_hash == context.acceptance_loop_contract_hash
        && validation.policy_acknowledgement_exists
        && validation.presentation_acknowledgement_exists
        && (validation.allow_historical_progression
            || validation.current_context_hash == context.session_context_hash);
    if valid {
        Ok(())
    } else {
        Err(DbError::ChangeIntakeConflict)
    }
}

fn load_current_proposal(
    transaction: &Transaction<'_>,
    session_id: &ChangeIntakeSessionId,
) -> Result<ChangeIntakeProposal, DbError> {
    let encoded = transaction.query_row(
        "SELECT json_object(
           'id', p.id, 'session_id', p.session_id, 'sequence', p.sequence,
           'advisor_kind', p.advisor_kind, 'context_hash', p.context_hash,
           'recommended_route', p.recommended_route, 'summary', p.summary,
           'rationale', p.rationale, 'impact', json(p.impact_json),
           'preserved_items', json(p.preserved_items_json),
           'changed_items', json(p.changed_items_json),
           'route_blueprints', json(p.route_blueprints_json),
           'missing_questions', json(p.missing_questions_json),
           'proposal_hash', p.proposal_hash, 'created_at', p.created_at)
         FROM change_intake_proposals p
         JOIN change_intake_sessions s ON s.current_proposal_id = p.id
         WHERE s.id = ?1",
        [session_id.as_str()],
        |row| row.get::<_, String>(0),
    )?;
    serde_json::from_str(&encoded).map_err(DbError::from)
}

fn load_session(
    transaction: &Transaction<'_>,
    session_id: &ChangeIntakeSessionId,
) -> Result<ChangeIntakeSession, DbError> {
    transaction
        .query_row(
            "SELECT * FROM change_intake_sessions WHERE id = ?1",
            [session_id.as_str()],
            map_change_intake_session,
        )
        .map_err(DbError::from)
}

fn load_confirmation(
    transaction: &Transaction<'_>,
    session_id: &ChangeIntakeSessionId,
) -> Result<ChangeIntakeConfirmation, DbError> {
    let encoded = transaction.query_row(
        "SELECT json_object(
           'id', id, 'session_id', session_id, 'proposal_id', proposal_id,
           'proposal_hash', proposal_hash, 'recommended_route', recommended_route,
           'selected_route', selected_route, 'override_reason', override_reason,
           'current_delivery_disposition', current_delivery_disposition,
           'selected_blueprint', json(selected_blueprint_json),
           'subject_hash', subject_hash, 'confirmed_at', confirmed_at)
         FROM change_intake_confirmations WHERE session_id = ?1",
        [session_id.as_str()],
        |row| row.get::<_, String>(0),
    )?;
    serde_json::from_str(&encoded).map_err(DbError::from)
}

fn validate_canonical_chain(
    session: &ChangeIntakeSession,
    proposal: &ChangeIntakeProposal,
    confirmation: &ChangeIntakeConfirmation,
) -> Result<(), DbError> {
    let proposal_hash = canonical_proposal_hash(proposal)?;
    let (selected_blueprint, subject_hash) = canonical_confirmation_subject_hash(
        session,
        proposal,
        confirmation.selected_route,
        confirmation.override_reason.as_deref(),
        confirmation.current_delivery_disposition,
    )
    .map_err(|_| DbError::ChangeIntakeConflict)?;
    if proposal.proposal_hash != proposal_hash
        || proposal.id != confirmation.proposal_id
        || proposal.session_id != confirmation.session_id
        || proposal.session_id != session.id
        || proposal.context_hash != session.context_hash
        || confirmation.proposal_hash != proposal_hash
        || confirmation.recommended_route != proposal.recommended_route
        || confirmation.selected_blueprint != selected_blueprint
        || confirmation.subject_hash != subject_hash
        || session.current_proposal_id.as_ref() != Some(&proposal.id)
        || session.selected_route != Some(confirmation.selected_route)
        || session.current_delivery_disposition != confirmation.current_delivery_disposition
    {
        return Err(DbError::ChangeIntakeConflict);
    }
    Ok(())
}

fn historical_progression_is_valid(
    transaction: &Transaction<'_>,
    context: &AuthorityContext,
) -> Result<bool, DbError> {
    let demand_status_valid = matches!(
        context.demand_status.as_str(),
        "change_requested"
            | "discovering"
            | "review_ready"
            | "frozen"
            | "planned"
            | "executing"
            | "awaiting_acceptance"
            | "accepted"
    );
    let task_status_valid = context.task_status == "change_requested";
    let contract_status_valid =
        matches!(context.contract_status.as_str(), "confirmed" | "superseded");
    let snapshot_status_valid = match context.snapshot_status.as_str() {
        "current" => true,
        "superseded" => has_successor_current_snapshot(transaction, context)?,
        _ => false,
    };
    Ok(demand_status_valid && task_status_valid && contract_status_valid && snapshot_status_valid)
}

fn has_successor_current_snapshot(
    transaction: &Transaction<'_>,
    context: &AuthorityContext,
) -> Result<bool, DbError> {
    transaction
        .query_row(
            "SELECT EXISTS(
               SELECT 1 FROM source_of_truth_snapshots
               WHERE demand_id = ?1 AND status = 'current' AND id <> ?2
             )",
            rusqlite::params![context.demand_id, context.source_snapshot_id],
            |row| row.get(0),
        )
        .map_err(DbError::from)
}

fn validate_authority_files(
    context: &AuthorityContext,
    allow_historical_progression: bool,
) -> Result<(), DbError> {
    let root = Path::new(&context.project_root);
    let acceptance_bytes = render_acceptance(&AcceptanceProjection {
        acceptance_id: &context.acceptance_id,
        project_id: &context.acceptance_project_id,
        demand_id: &context.acceptance_demand_id,
        task_id: &context.acceptance_task_id,
        run_id: &context.acceptance_run_id,
        decision: &context.acceptance_decision,
        reason: context.acceptance_reason.as_deref(),
        policy_id: &context.acceptance_policy.policy_id,
        policy_version: &context.acceptance_policy.version,
        policy_hash: &context.acceptance_policy.content_hash,
        acknowledgement_id: &context.acceptance_policy_acknowledgement_id,
        presentation: context.acceptance_presentation.as_ref(),
        presentation_acknowledgement_id: context
            .acceptance_presentation_acknowledgement_id
            .as_deref(),
        source_snapshot_id: &context.acceptance_source_snapshot_id,
        source_snapshot_hash: &context.acceptance_source_snapshot_hash,
        task_context_hash: &context.acceptance_task_context_hash,
        loop_contract_id: &context.acceptance_loop_contract_id,
        loop_contract_hash: &context.acceptance_loop_contract_hash,
        evidence_manifest_hash: &context.acceptance_evidence_manifest_hash,
        change_summary_hash: &context.acceptance_change_summary_hash,
        reviewer_result_hash: &context.acceptance_reviewer_result_hash,
        knowledge_candidate_id: context.acceptance_knowledge_candidate_id.as_deref(),
        created_at: &context.acceptance_created_at,
    });
    let expected_acceptance_path = format!(
        ".ai-dev/acceptance/{}/{}.md",
        context.acceptance_demand_id, context.acceptance_id
    );
    let acceptance_path = rooted_path(root, &context.acceptance_record_path);
    let actual_acceptance = read(root, &acceptance_path).map_err(map_authority_file_error)?;
    if context.acceptance_record_path != expected_acceptance_path
        || context.acceptance_record_hash != sha256(&acceptance_bytes)
        || actual_acceptance != acceptance_bytes
    {
        return Err(DbError::ChangeIntakeConflict);
    }

    let snapshot = SourceOfTruthSnapshot {
        id: SourceOfTruthSnapshotId::new(&context.source_snapshot_id),
        demand_id: DemandId::new(&context.demand_id),
        discovery_session_id: context
            .snapshot_discovery_session_id
            .as_deref()
            .map(DiscoverySessionId::new),
        policy: if context.snapshot_policy_id.is_empty() {
            None
        } else {
            Some(PolicyReference {
                policy_id: context.snapshot_policy_id.clone(),
                version: context.snapshot_policy_version.clone(),
                content_hash: context.snapshot_policy_hash.clone(),
            })
        },
        version: context.snapshot_version,
        status: SourceOfTruthStatus::Current,
        content_hash: context.snapshot_hash.clone(),
        manifest_path: rooted_path(root, &context.snapshot_manifest_path),
        project_source_of_truth_path: rooted_path(root, &context.snapshot_project_sot_path),
        prd_path: rooted_path(root, &context.snapshot_prd_path),
        architecture_path: rooted_path(root, &context.snapshot_architecture_path),
        ui_spec_path: rooted_path(root, &context.snapshot_ui_spec_path),
        test_plan_path: rooted_path(root, &context.snapshot_test_plan_path),
        acceptance_path: rooted_path(root, &context.snapshot_acceptance_path),
        decision_boundary_path: rooted_path(root, &context.snapshot_decision_boundary_path),
    };
    let frozen_matches = map_snapshot_validation(verify_snapshot(root, &snapshot))?;
    let current_matches = allow_historical_progression
        || map_snapshot_validation(current_projection_matches(root, &snapshot))?;
    if !frozen_matches || !current_matches {
        return Err(DbError::ChangeIntakeConflict);
    }
    Ok(())
}

fn map_snapshot_validation(result: Result<bool, SnapshotError>) -> Result<bool, DbError> {
    result.map_err(|error| match error {
        SnapshotError::Io(error) if error.kind() == std::io::ErrorKind::NotFound => {
            DbError::ChangeIntakeConflict
        }
        SnapshotError::Io(error) => DbError::FileSystem(error),
        SnapshotError::Json(_) | SnapshotError::PathAccess(_) => DbError::ChangeIntakeConflict,
        SnapshotError::Clock(_)
        | SnapshotError::AlreadyExists(_)
        | SnapshotError::MissingDraftFile(_)
        | SnapshotError::InvalidManifestPath(_)
        | SnapshotError::ContentHashMismatch => DbError::ChangeIntakeConflict,
    })
}

fn map_authority_file_error(error: DbError) -> DbError {
    match error {
        DbError::ContextMismatch => DbError::ChangeIntakeConflict,
        DbError::FileSystem(error) if error.kind() == std::io::ErrorKind::NotFound => {
            DbError::ChangeIntakeConflict
        }
        other => other,
    }
}

fn rooted_path(root: &Path, path: &str) -> PathBuf {
    let path = PathBuf::from(path);
    if path.is_absolute() {
        path
    } else {
        root.join(path)
    }
}

fn context_hash(
    context: &AuthorityContext,
    evidence_summaries: &[Value],
) -> Result<String, DbError> {
    let value = json!({
        "policy": context.policy,
        "policy_acknowledgement_id": context.policy_acknowledgement_id,
        "presentation": context.presentation,
        "presentation_acknowledgement_id": context.presentation_acknowledgement_id,
        "acceptance": {
            "id": context.acceptance_id,
            "record_hash": context.acceptance_record_hash,
            "reason": context.acceptance_reason,
            "evidence_manifest_hash": context.acceptance_evidence_manifest_hash,
            "change_summary_hash": context.acceptance_change_summary_hash,
            "reviewer_result_hash": context.acceptance_reviewer_result_hash,
        },
        "bindings": {
            "project_id": context.acceptance_project_id,
            "demand_id": context.acceptance_demand_id,
            "task_id": context.acceptance_task_id,
            "run_id": context.acceptance_run_id,
            "loop_contract_id": context.acceptance_loop_contract_id,
            "loop_contract_hash": context.acceptance_loop_contract_hash,
            "source_snapshot_id": context.acceptance_source_snapshot_id,
            "source_snapshot_hash": context.acceptance_source_snapshot_hash,
            "task_context_hash": context.acceptance_task_context_hash,
        },
        "demand": {
            "title": context.demand_title,
            "raw_text": sanitize_summary(&context.demand_raw_text),
            "status": context.demand_status,
            "is_current": context.demand_is_current,
        },
        "evidence_summaries": evidence_summaries,
    });
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(&value)?)))
}

fn load_evidence_summaries(
    transaction: &Transaction<'_>,
    run_id: &str,
) -> Result<Vec<Value>, DbError> {
    let mut statement = transaction.prepare(
        "SELECT kind, status, COALESCE(summary, '')
         FROM evidence_items WHERE run_id = ?1 ORDER BY created_at, rowid",
    )?;
    let values = statement
        .query_map([run_id], |row| {
            Ok(json!({
                "kind": row.get::<_, String>(0)?,
                "status": row.get::<_, String>(1)?,
                "summary": sanitize_summary(&row.get::<_, String>(2)?),
            }))
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(DbError::from)?;
    Ok(values)
}

fn policy_acknowledgement_exists(
    transaction: &Transaction<'_>,
    context: &AuthorityContext,
) -> Result<bool, DbError> {
    transaction
        .query_row(
            "SELECT EXISTS(
               SELECT 1 FROM project_policy_acknowledgements
               WHERE id = ?1 AND project_id = ?2 AND policy_id = ?3
                 AND policy_version = ?4 AND policy_hash = ?5
             )",
            rusqlite::params![
                context.policy_acknowledgement_id,
                context.project_id,
                context.policy.policy_id,
                context.policy.version,
                context.policy.content_hash,
            ],
            |row| row.get(0),
        )
        .map_err(DbError::from)
}

fn presentation_acknowledgement_exists(
    transaction: &Transaction<'_>,
    context: &AuthorityContext,
) -> Result<bool, DbError> {
    transaction
        .query_row(
            "SELECT EXISTS(
               SELECT 1 FROM project_policy_presentation_acknowledgements
               WHERE id = ?1 AND project_id = ?2 AND policy_id = ?3
                 AND policy_version = ?4 AND policy_hash = ?5 AND locale = ?6
                 AND presentation_version = ?7 AND presentation_hash = ?8
             )",
            rusqlite::params![
                context.presentation_acknowledgement_id,
                context.project_id,
                context.presentation.policy_id,
                context.presentation.policy_version,
                context.presentation.policy_hash,
                context.presentation.locale,
                context.presentation.presentation_version,
                context.presentation.presentation_hash,
            ],
            |row| row.get(0),
        )
        .map_err(DbError::from)
}

fn contract_hash(transaction: &Transaction<'_>, contract_id: &str) -> Result<String, DbError> {
    let encoded = transaction.query_row(
        "SELECT json_object(
           'id', id, 'project_id', project_id, 'demand_id', demand_id, 'task_id', task_id,
           'source_snapshot_id', source_snapshot_id, 'source_snapshot_hash', source_snapshot_hash,
           'task_context_hash', task_context_hash, 'version', version, 'status',
           'confirmed',
           'loop_type', loop_type, 'goal', goal, 'inputs', json(inputs_json),
           'allowed_actions', json(allowed_actions_json),
           'forbidden_actions', json(forbidden_actions_json),
           'success_criteria', json(success_criteria_json),
           'stop_conditions', json(stop_conditions_json),
           'violation_conditions', json(violation_conditions_json),
           'retry_policy', json(retry_policy_json),
           'human_decision_points', json(human_decision_points_json),
           'verification_commands', json(verification_commands_json),
           'evidence_required', json(evidence_required_json),
           'downstream_effects', json(downstream_effects_json),
           'decision_boundary', json(decision_boundary_json),
           'max_attempts', max_attempts,
           'max_wall_clock_seconds', max_wall_clock_seconds,
           'no_progress_attempts', no_progress_attempts,
           'command_timeout_seconds', command_timeout_seconds,
           'max_output_bytes', max_output_bytes, 'max_agent_turns', max_agent_turns)
         FROM loop_contracts WHERE id = ?1",
        [contract_id],
        |row| row.get::<_, String>(0),
    )?;
    let value: Value = serde_json::from_str(&encoded)?;
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(&value)?)))
}

fn sanitize_summary(value: &str) -> String {
    value
        .chars()
        .filter(|character| !character.is_control() || matches!(character, '\n' | '\t'))
        .take(4_096)
        .collect()
}
