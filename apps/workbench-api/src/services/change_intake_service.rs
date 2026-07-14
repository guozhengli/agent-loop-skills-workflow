use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::agent::change_intake_advisor::{
    ChangeIntakeAdvisor, ChangeIntakeAdvisorError, ChangeIntakeAdvisorInput,
    ChangeIntakeAdvisorOutput, ChangeIntakeAdvisorTask, ChangeIntakeClarification,
    ChangeRequestContext,
};
use crate::agent::task_context::SourceOfTruthDocument;
use crate::ai_dev_fs::acceptance::{render as render_acceptance, sha256, AcceptanceProjection};
use crate::ai_dev_fs::change_intake::{
    write_draft, ChangeIntakeClarificationProjection, ChangeIntakeDraftProjection,
};
use crate::ai_dev_fs::file_transaction::{capture, restore};
use crate::db::repositories::{
    AcceptanceReadRepository, ChangeIntakeRepository, LoopContractRepository,
};
use crate::db::{Database, DbError};
use crate::domain::acceptance::{AcceptanceDecision, AcceptanceRecord};
use crate::domain::change_intake::{
    ChangeIntakeConfirmation, ChangeIntakeInteraction, ChangeIntakeProposal, ChangeIntakeRecord,
    ChangeIntakeSession, ChangeIntakeStage, ChangeIntakeStatus, ChangeRoute,
    CurrentDeliveryDisposition, ImpactClassification, MaterializationIntent,
    NewChangeIntakeConfirmation, NewChangeIntakeSession,
};
use crate::domain::ids::{
    AcceptanceId, ChangeIntakeConfirmationId, ChangeIntakeInteractionId, ChangeIntakeProposalId,
    ChangeIntakeSessionId, PolicyAcknowledgementId, PolicyPresentationAcknowledgementId,
};
use crate::domain::loop_contract::TaskLoopContractTerms;
use crate::domain::policy::PolicyPresentationReference;
use crate::policies::change_intake;
use crate::policies::presentation::bundled_presentation;
use crate::services::change_intake_materializer::ChangeIntakeMaterializer;
use crate::services::evidence_service::{EvidenceService, EvidenceServiceError, TaskEvidence};
use crate::services::source_of_truth_service::{SourceOfTruthError, SourceOfTruthService};
use crate::verification::runner::VerificationCommand;

const ACTIVE_INTAKE_STATUSES: &str =
    "'created','clarifying','assessing','awaiting_route_confirmation','materializing',\
     'materialization_failed','blocked','paused'";
const ACTIVE_RUN_STATUSES: &str = "'queued','preparing','running','verifying','reviewing'";

#[derive(Clone)]
pub struct ChangeIntakeService {
    db: Database,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClarificationField {
    ChangeReason,
    NeededTiming,
    ExpectedScope,
    ExpectedOutcome,
    SuccessCriteria,
    PreservedItems,
}

pub struct ConfirmRouteCommand {
    pub proposal_id: ChangeIntakeProposalId,
    pub proposal_hash: String,
    pub selected_route: ChangeRoute,
    pub override_reason: Option<String>,
    pub disposition: Option<CurrentDeliveryDisposition>,
    pub expected_revision: i64,
}

impl ClarificationField {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ChangeReason => "change_reason",
            Self::NeededTiming => "needed_timing",
            Self::ExpectedScope => "expected_scope",
            Self::ExpectedOutcome => "expected_outcome",
            Self::SuccessCriteria => "success_criteria",
            Self::PreservedItems => "preserved_items",
        }
    }
}

impl ChangeIntakeService {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn start(
        &self,
        acceptance_id: &AcceptanceId,
    ) -> Result<ChangeIntakeSession, ChangeIntakeServiceError> {
        let acceptance = self.load_acceptance(acceptance_id)?;
        self.ensure_no_active_run(&acceptance)?;
        validate_acceptance_projection(&self.db, &acceptance)?;
        let evidence = EvidenceService::new(self.db.clone())
            .task_evidence(&acceptance.task_id)
            .map_err(ChangeIntakeServiceError::Evidence)?;
        validate_evidence(&acceptance, &evidence)?;

        let policy = change_intake::bundled_policy()?;
        let presentation = bundled_presentation(&policy.policy_id, &policy.version, "zh-CN")?
            .ok_or(ChangeIntakeServiceError::MissingPresentation)?;
        let session_id = ChangeIntakeSessionId::generate();
        let draft_relative = PathBuf::from(".ai-dev")
            .join("change-intake")
            .join(acceptance.demand_id.as_str())
            .join(session_id.as_str())
            .join("draft.md");

        let session = self
            .db
            .with_connection(|connection| {
                let transaction =
                    Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
                let persisted = load_persisted_context(&transaction, acceptance_id)?
                    .ok_or(DbError::NotFound)?;
                validate_persisted_context(&transaction, &persisted, &acceptance)?;
                ensure_start_available(&transaction, &persisted, acceptance_id)?;

                let policy_acknowledgement_id = find_policy_acknowledgement(
                    &transaction,
                    &persisted.project_id,
                    &policy.reference(),
                )?
                .ok_or(DbError::PolicyNotAcknowledged)?;
                let presentation_acknowledgement_id = find_presentation_acknowledgement(
                    &transaction,
                    &persisted.project_id,
                    &presentation.reference,
                )?
                .ok_or(DbError::PolicyPresentationNotAcknowledged)?;
                let restarts_session_id =
                    latest_restartable_session(&transaction, acceptance_id, &persisted.demand_id)?;
                let evidence_summaries = load_evidence_summaries(&transaction, &persisted.run_id)?;
                let context_hash = context_hash(
                    &persisted,
                    &acceptance,
                    &evidence_summaries,
                    &policy.reference(),
                    &policy_acknowledgement_id,
                    &presentation.reference,
                    &presentation_acknowledgement_id,
                )?;
                let input = NewChangeIntakeSession {
                    id: session_id.clone(),
                    project_id: acceptance.project_id.clone(),
                    demand_id: acceptance.demand_id.clone(),
                    acceptance_id: acceptance.id.clone(),
                    run_id: acceptance.run_id.clone(),
                    task_id: acceptance.task_id.clone(),
                    loop_contract_id: acceptance.loop_contract_id.clone(),
                    source_snapshot_id: acceptance.source_snapshot_id.clone(),
                    restarts_session_id,
                    policy: policy.reference(),
                    policy_acknowledgement_id,
                    presentation: presentation.reference.clone(),
                    presentation_acknowledgement_id,
                    context_hash,
                    draft_path: draft_relative.to_string_lossy().into_owned(),
                };
                let draft_path = PathBuf::from(&persisted.project_root).join(&input.draft_path);
                let snapshot = capture(Path::new(&persisted.project_root), &draft_path)?;
                if let Err(error) = write_draft(
                    Path::new(&persisted.project_root),
                    &initial_projection(&input, acceptance.reason.as_deref().unwrap_or_default()),
                ) {
                    restore(Path::new(&persisted.project_root), &snapshot)?;
                    remove_empty_session_dir(&draft_path)?;
                    return Err(error);
                }
                if let Err(error) = insert_session(&transaction, &input).and_then(|_| {
                    transaction.commit()?;
                    Ok(())
                }) {
                    restore(Path::new(&persisted.project_root), &snapshot)?;
                    remove_empty_session_dir(&draft_path)?;
                    return Err(error);
                }
                Ok(input.id)
            })
            .map_err(map_start_error)?;

        let stored = ChangeIntakeRepository::new(self.db.clone())
            .find_session(&session)?
            .ok_or(ChangeIntakeServiceError::NotFound)?;
        Ok(stored)
    }

    pub fn find(
        &self,
        session_id: &ChangeIntakeSessionId,
    ) -> Result<Option<ChangeIntakeSession>, ChangeIntakeServiceError> {
        Ok(ChangeIntakeRepository::new(self.db.clone()).find_session(session_id)?)
    }

    pub fn workbench_for_acceptance(
        &self,
        acceptance_id: &AcceptanceId,
    ) -> Result<ChangeIntakeWorkbenchView, ChangeIntakeServiceError> {
        let session = ChangeIntakeRepository::new(self.db.clone())
            .find_by_acceptance(acceptance_id)?
            .filter(|session| !matches!(session.status.as_str(), "cancelled" | "policy_violation"))
            .ok_or(ChangeIntakeServiceError::NotFound)?;
        self.workbench(&session.id)
    }

    pub fn workbench(
        &self,
        session_id: &ChangeIntakeSessionId,
    ) -> Result<ChangeIntakeWorkbenchView, ChangeIntakeServiceError> {
        let repository = ChangeIntakeRepository::new(self.db.clone());
        let session = repository
            .find_session(session_id)?
            .ok_or(ChangeIntakeServiceError::NotFound)?;
        let interactions = repository.list_interactions(session_id)?;
        let current_proposal = repository.find_current_proposal(session_id)?;
        let confirmation = repository.find_confirmation_for_session(session_id)?;
        let materialization_intent =
            repository.find_materialization_intent_for_session(session_id)?;
        let record = repository.find_record_for_session(session_id)?;
        let context_current = self
            .recompute_session_context_hash(session_id)
            .is_ok_and(|hash| hash == session.context_hash);
        let record_current = session.blocked_reason.is_none()
            && ChangeIntakeMaterializer::new(self.db.clone())
                .committed_record_is_current(session_id)
                .unwrap_or(false);
        let questions = clarification_questions(&session.clarification);
        Ok(ChangeIntakeWorkbenchView {
            session,
            questions,
            interactions,
            current_proposal,
            confirmation,
            materialization_intent,
            record,
            integrity: ChangeIntakeIntegrityView {
                context_current,
                record_current,
            },
            execution_allowed: false,
        })
    }

    pub fn record_clarification(
        &self,
        session_id: &ChangeIntakeSessionId,
        field: ClarificationField,
        answer: &str,
    ) -> Result<ChangeIntakeSession, ChangeIntakeServiceError> {
        let answer = answer.trim();
        if answer.is_empty() {
            return Err(ChangeIntakeServiceError::InvalidClarification);
        }

        self.db
            .with_connection(|connection| {
                let transaction =
                    Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
                let context = load_clarification_context(&transaction, session_id)?
                    .ok_or(DbError::NotFound)?;
                if !matches!(context.status.as_str(), "created" | "clarifying") {
                    return Err(DbError::InvalidStateTransition);
                }
                let draft_path = PathBuf::from(&context.project_root).join(&context.draft_path);
                let snapshot = capture(Path::new(&context.project_root), &draft_path)?;
                let sequence = transaction.query_row(
                    "SELECT COALESCE(MAX(sequence), 0) + 1
                 FROM change_intake_interactions WHERE session_id = ?1",
                    [session_id.as_str()],
                    |row| row.get::<_, i64>(0),
                )?;
                transaction.execute(
                    "INSERT INTO change_intake_interactions
                 (id, session_id, sequence, interaction_type, body_json, made_progress)
                 VALUES (?1, ?2, ?3, 'clarification', ?4, 1)",
                    params![
                        ChangeIntakeInteractionId::generate().as_str(),
                        session_id.as_str(),
                        sequence,
                        serde_json::to_string(&json!({
                            "field": field.as_str(),
                            "answer": answer,
                        }))?,
                    ],
                )?;
                let clarification = clarification_projection(&transaction, session_id)?;
                let clarification_json = serde_json::to_string(&clarification)?;
                let changed = transaction.execute(
                    "UPDATE change_intake_sessions
                 SET status = 'clarifying', stage = 'clarify_intent',
                     clarification_json = ?1, state_revision = state_revision + 1,
                     updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?2 AND status IN ('created', 'clarifying')",
                    params![clarification_json, session_id.as_str()],
                )?;
                if changed != 1 {
                    return Err(DbError::InvalidStateTransition);
                }
                if let Err(error) = write_clarification_draft(&context, &clarification) {
                    restore(Path::new(&context.project_root), &snapshot)?;
                    return Err(error);
                }
                if let Err(error) = transaction.commit() {
                    restore(Path::new(&context.project_root), &snapshot)?;
                    return Err(error.into());
                }
                Ok(())
            })
            .map_err(|error| match error {
                DbError::NotFound => ChangeIntakeServiceError::NotFound,
                DbError::InvalidStateTransition => {
                    ChangeIntakeServiceError::ClarificationNotAllowed
                }
                other => ChangeIntakeServiceError::Database(other),
            })?;

        self.find(session_id)?
            .ok_or(ChangeIntakeServiceError::NotFound)
    }

    pub fn analyze(
        &self,
        session_id: &ChangeIntakeSessionId,
        advisor: &dyn ChangeIntakeAdvisor,
    ) -> Result<ChangeIntakeSession, ChangeIntakeServiceError> {
        let (input, expected_revision) = self.prepare_analysis(session_id)?;
        let output = match advisor.analyze(input.clone()) {
            Ok(output) => output,
            Err(error) => {
                self.block_after_advisor_failure(session_id, expected_revision + 1, &error)?;
                return Err(ChangeIntakeServiceError::Advisor(error));
            }
        };
        match self.persist_proposal(
            session_id,
            expected_revision + 1,
            "codex_cli",
            input,
            output,
        ) {
            Ok(session) => Ok(session),
            Err(error @ ChangeIntakeServiceError::InvalidProposal)
            | Err(
                error @ ChangeIntakeServiceError::Advisor(ChangeIntakeAdvisorError::InvalidOutput(
                    _,
                )),
            ) => {
                let advisor_error = ChangeIntakeAdvisorError::InvalidOutput(error.to_string());
                self.block_after_advisor_failure(
                    session_id,
                    expected_revision + 1,
                    &advisor_error,
                )?;
                Err(ChangeIntakeServiceError::Advisor(advisor_error))
            }
            Err(error @ ChangeIntakeServiceError::StaleBinding) => {
                let advisor_error = ChangeIntakeAdvisorError::InvalidOutput(
                    "advisor context became stale before proposal persistence".to_string(),
                );
                self.block_after_advisor_failure(
                    session_id,
                    expected_revision + 1,
                    &advisor_error,
                )?;
                Err(error)
            }
            Err(error) => Err(error),
        }
    }

    pub fn submit_manual_proposal(
        &self,
        session_id: &ChangeIntakeSessionId,
        output: ChangeIntakeAdvisorOutput,
    ) -> Result<ChangeIntakeSession, ChangeIntakeServiceError> {
        let session = self
            .find(session_id)?
            .ok_or(ChangeIntakeServiceError::NotFound)?;
        if !matches!(
            session.status,
            ChangeIntakeStatus::Blocked
                | ChangeIntakeStatus::Clarifying
                | ChangeIntakeStatus::AwaitingRouteConfirmation
        ) {
            return Err(ChangeIntakeServiceError::ProposalNotAllowed);
        }
        let input = self.load_advisor_input(session_id)?;
        match self.persist_proposal(session_id, session.state_revision, "user", input, output) {
            Ok(session) => Ok(session),
            Err(error @ ChangeIntakeServiceError::InvalidProposal)
            | Err(
                error @ ChangeIntakeServiceError::Advisor(ChangeIntakeAdvisorError::InvalidOutput(
                    _,
                )),
            ) => {
                let _ = ChangeIntakeRepository::new(self.db.clone())
                    .block_invalid_manual_proposal(session_id, "人工方案未通过完整性校验")?;
                Err(error)
            }
            Err(error) => Err(error),
        }
    }

    pub fn confirm_route(
        &self,
        session_id: &ChangeIntakeSessionId,
        command: ConfirmRouteCommand,
    ) -> Result<ChangeIntakeConfirmation, ChangeIntakeServiceError> {
        let ConfirmRouteCommand {
            proposal_id,
            proposal_hash,
            selected_route,
            override_reason,
            disposition,
            expected_revision,
        } = command;
        let repository = ChangeIntakeRepository::new(self.db.clone());
        let session = repository
            .find_session(session_id)?
            .ok_or(ChangeIntakeServiceError::NotFound)?;
        if let Some(existing) = repository.find_confirmation_for_session(session_id)? {
            if existing.proposal_id == proposal_id
                && existing.proposal_hash == proposal_hash
                && existing.selected_route == selected_route
                && existing.override_reason == override_reason
                && existing.current_delivery_disposition == disposition
            {
                return Ok(existing);
            }
            return Err(ChangeIntakeServiceError::ConfirmationConflict);
        }
        if session.status != ChangeIntakeStatus::AwaitingRouteConfirmation
            || session.state_revision != expected_revision
        {
            return Err(ChangeIntakeServiceError::StateConflict);
        }
        let current_input = self.load_advisor_input(session_id)?;
        if current_input.context_hash != session.context_hash {
            return Err(ChangeIntakeServiceError::StaleBinding);
        }
        let proposal = repository
            .find_current_proposal(session_id)?
            .filter(|proposal| {
                proposal.id == proposal_id && proposal.proposal_hash == proposal_hash
            })
            .ok_or(ChangeIntakeServiceError::ProposalStale)?;
        let override_reason = override_reason
            .as_deref()
            .map(str::trim)
            .filter(|reason| !reason.is_empty());
        if selected_route != proposal.recommended_route
            && !override_reason.is_some_and(contains_chinese)
        {
            return Err(ChangeIntakeServiceError::OverrideReasonRequired);
        }
        if matches!(
            selected_route,
            ChangeRoute::Backlog | ChangeRoute::NewDemand
        ) {
            if disposition.is_none() {
                return Err(ChangeIntakeServiceError::DeliveryDispositionRequired);
            }
        } else if disposition.is_some() {
            return Err(ChangeIntakeServiceError::InvalidProposal);
        }
        let (selected_blueprint, subject_hash) = canonical_confirmation_subject_hash(
            &session,
            &proposal,
            selected_route,
            override_reason,
            disposition,
        )?;
        Ok(repository.confirm_route(
            &NewChangeIntakeConfirmation {
                id: ChangeIntakeConfirmationId::generate(),
                session_id: session_id.clone(),
                proposal_id: proposal.id,
                proposal_hash: proposal.proposal_hash,
                recommended_route: proposal.recommended_route,
                selected_route,
                override_reason: override_reason.map(str::to_string),
                current_delivery_disposition: disposition,
                selected_blueprint,
                subject_hash,
            },
            ChangeIntakeStatus::AwaitingRouteConfirmation,
            expected_revision,
        )?)
    }

    pub fn pause(
        &self,
        session_id: &ChangeIntakeSessionId,
        expected_revision: i64,
    ) -> Result<ChangeIntakeSession, ChangeIntakeServiceError> {
        let session = self
            .find(session_id)?
            .ok_or(ChangeIntakeServiceError::NotFound)?;
        if session.status == ChangeIntakeStatus::Materializing {
            return Err(ChangeIntakeServiceError::MaterializingLocked);
        }
        ChangeIntakeRepository::new(self.db.clone())
            .pause_session(session_id, expected_revision)
            .map_err(map_control_error)
    }

    pub fn resume(
        &self,
        session_id: &ChangeIntakeSessionId,
        expected_revision: i64,
    ) -> Result<ChangeIntakeSession, ChangeIntakeServiceError> {
        let current_hash = self.recompute_session_context_hash(session_id)?;
        ChangeIntakeRepository::new(self.db.clone())
            .resume_session(session_id, expected_revision, &current_hash)
            .map_err(map_control_error)
    }

    pub fn cancel(
        &self,
        session_id: &ChangeIntakeSessionId,
        expected_revision: i64,
    ) -> Result<ChangeIntakeSession, ChangeIntakeServiceError> {
        let session = self
            .find(session_id)?
            .ok_or(ChangeIntakeServiceError::NotFound)?;
        if matches!(
            session.status,
            ChangeIntakeStatus::Materializing | ChangeIntakeStatus::MaterializationFailed
        ) {
            return Err(ChangeIntakeServiceError::MaterializingLocked);
        }
        ChangeIntakeRepository::new(self.db.clone())
            .cancel_session(session_id, expected_revision)
            .map_err(map_control_error)
    }

    fn prepare_analysis(
        &self,
        session_id: &ChangeIntakeSessionId,
    ) -> Result<(ChangeIntakeAdvisorInput, i64), ChangeIntakeServiceError> {
        let session = self
            .find(session_id)?
            .ok_or(ChangeIntakeServiceError::NotFound)?;
        if !matches!(
            session.status,
            ChangeIntakeStatus::Created
                | ChangeIntakeStatus::Clarifying
                | ChangeIntakeStatus::Blocked
        ) {
            return Err(ChangeIntakeServiceError::AnalysisNotAllowed);
        }
        ensure_clarification_complete(&session.clarification)?;
        let input = self.load_advisor_input(session_id)?;
        let updated = ChangeIntakeRepository::new(self.db.clone()).transition_status(
            session_id,
            session.status,
            session.state_revision,
            ChangeIntakeStatus::Assessing,
            ChangeIntakeStage::AssessImpact,
        )?;
        Ok((input, updated.state_revision - 1))
    }

    fn persist_proposal(
        &self,
        session_id: &ChangeIntakeSessionId,
        expected_revision: i64,
        advisor_kind: &str,
        input: ChangeIntakeAdvisorInput,
        output: ChangeIntakeAdvisorOutput,
    ) -> Result<ChangeIntakeSession, ChangeIntakeServiceError> {
        let current_input = self.load_advisor_input(session_id)?;
        if current_input.context_hash != input.context_hash {
            return Err(ChangeIntakeServiceError::StaleBinding);
        }
        output.validate_for(&current_input)?;
        validate_proposal_semantics(&output)?;
        let sequence = self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT COALESCE(MAX(sequence), 0) + 1
                     FROM change_intake_proposals WHERE session_id = ?1",
                    [session_id.as_str()],
                    |row| row.get::<_, i64>(0),
                )
                .map_err(DbError::from)
        })?;
        let mut proposal = ChangeIntakeProposal {
            id: ChangeIntakeProposalId::generate(),
            session_id: session_id.clone(),
            sequence,
            advisor_kind: advisor_kind.to_string(),
            context_hash: output.context_hash,
            recommended_route: output.recommended_route,
            summary: output.summary,
            rationale: output.rationale,
            impact: output.impact,
            preserved_items: output.preserved_items,
            changed_items: output.changed_items,
            route_blueprints: output.route_blueprints,
            missing_questions: output.missing_questions,
            proposal_hash: String::new(),
            created_at: current_timestamp(&self.db)?,
        };
        proposal.proposal_hash = canonical_proposal_hash(&proposal)?;
        Ok(ChangeIntakeRepository::new(self.db.clone())
            .insert_proposal(&proposal, expected_revision)?)
    }

    fn block_after_advisor_failure(
        &self,
        session_id: &ChangeIntakeSessionId,
        expected_revision: i64,
        error: &ChangeIntakeAdvisorError,
    ) -> Result<(), ChangeIntakeServiceError> {
        let (status, reason) = match error {
            ChangeIntakeAdvisorError::PolicyViolation(_) => (
                ChangeIntakeStatus::PolicyViolation,
                "顾问尝试执行被禁止的工具、网络、命令或写入操作",
            ),
            _ => (
                ChangeIntakeStatus::Blocked,
                "顾问不可用或返回结果未通过完整性校验",
            ),
        };
        let _ = ChangeIntakeRepository::new(self.db.clone()).transition_advisor_failure(
            session_id,
            expected_revision,
            status,
            reason,
        )?;
        Ok(())
    }

    fn load_advisor_input(
        &self,
        session_id: &ChangeIntakeSessionId,
    ) -> Result<ChangeIntakeAdvisorInput, ChangeIntakeServiceError> {
        let repository = ChangeIntakeRepository::new(self.db.clone());
        let session = repository
            .find_session(session_id)?
            .ok_or(ChangeIntakeServiceError::NotFound)?;
        let acceptance = AcceptanceReadRepository::new(self.db.clone())
            .find_for_run(&session.run_id)?
            .filter(|record| record.id == session.acceptance_id)
            .ok_or(ChangeIntakeServiceError::NotFound)?;
        let contract = LoopContractRepository::new(self.db.clone())
            .review(&session.loop_contract_id)?
            .ok_or(ChangeIntakeServiceError::StaleBinding)?;
        let context = self.db.with_connection(|connection| {
            load_analysis_context(connection, &session, acceptance, contract)
        })?;
        let current_hash = context_hash(
            &context.persisted,
            &context.acceptance,
            &context.evidence_summaries,
            &context.session.policy,
            &context.session.policy_acknowledgement_id,
            &context.session.presentation,
            &context.session.presentation_acknowledgement_id,
        )?;
        if current_hash != context.session.context_hash {
            return Err(ChangeIntakeServiceError::StaleBinding);
        }
        let source = SourceOfTruthService::new(self.db.clone()).view(&context.session.demand_id)?;
        if source.content_hash != context.acceptance.source_snapshot_hash {
            return Err(ChangeIntakeServiceError::StaleBinding);
        }
        let source_of_truth = source
            .files
            .into_iter()
            .map(|file| SourceOfTruthDocument {
                name: file.name,
                content: file.content,
            })
            .collect();
        Ok(ChangeIntakeAdvisorInput {
            session_id: context.session.id.as_str().to_string(),
            context_hash: current_hash,
            policy: context.session.policy,
            source_of_truth,
            task: ChangeIntakeAdvisorTask {
                task_id: context.session.task_id.as_str().to_string(),
                title: context.task_title,
                body: context.task_body,
                source_snapshot_id: context.session.source_snapshot_id.as_str().to_string(),
                source_snapshot_hash: context.acceptance.source_snapshot_hash,
                task_context_hash: context.acceptance.task_context_hash,
            },
            loop_contract: context.contract,
            acceptance_change_request: ChangeRequestContext {
                acceptance_id: context.acceptance.id.as_str().to_string(),
                reason: context.acceptance.reason.unwrap_or_default(),
            },
            change_summary: context.change_summary,
            reviewer_summary: context.reviewer_summary,
            evidence_summaries: context
                .evidence_summaries
                .into_iter()
                .map(|value| value.to_string())
                .collect(),
            clarification: clarification_input(&context.session.clarification)?,
        })
    }

    fn recompute_session_context_hash(
        &self,
        session_id: &ChangeIntakeSessionId,
    ) -> Result<String, ChangeIntakeServiceError> {
        let repository = ChangeIntakeRepository::new(self.db.clone());
        let session = repository
            .find_session(session_id)?
            .ok_or(ChangeIntakeServiceError::NotFound)?;
        let acceptance = AcceptanceReadRepository::new(self.db.clone())
            .find_for_run(&session.run_id)?
            .filter(|record| record.id == session.acceptance_id)
            .ok_or(ChangeIntakeServiceError::NotFound)?;
        self.db
            .with_connection(|connection| {
                let transaction =
                    Transaction::new_unchecked(connection, TransactionBehavior::Deferred)?;
                let persisted = load_persisted_context(&transaction, &session.acceptance_id)?
                    .ok_or(DbError::NotFound)?;
                validate_persisted_context(&transaction, &persisted, &acceptance)?;
                let summaries = load_evidence_summaries(&transaction, session.run_id.as_str())?;
                let hash = context_hash(
                    &persisted,
                    &acceptance,
                    &summaries,
                    &session.policy,
                    &session.policy_acknowledgement_id,
                    &session.presentation,
                    &session.presentation_acknowledgement_id,
                )?;
                transaction.commit()?;
                Ok(hash)
            })
            .map_err(ChangeIntakeServiceError::Database)
    }

    pub(crate) fn validate_materialization_context(
        &self,
        session_id: &ChangeIntakeSessionId,
    ) -> Result<(), ChangeIntakeServiceError> {
        let session = self
            .find(session_id)?
            .ok_or(ChangeIntakeServiceError::NotFound)?;
        let acceptance = self.load_acceptance(&session.acceptance_id)?;
        validate_acceptance_projection(&self.db, &acceptance)?;
        let input = self.load_advisor_input(session_id)?;
        if input.context_hash != session.context_hash {
            return Err(ChangeIntakeServiceError::StaleBinding);
        }
        Ok(())
    }

    fn ensure_no_active_run(
        &self,
        acceptance: &AcceptanceRecord,
    ) -> Result<(), ChangeIntakeServiceError> {
        let active = self.db.with_connection(|connection| {
            connection
                .query_row(
                    &format!(
                        "SELECT EXISTS(
                           SELECT 1 FROM runs r JOIN internal_tasks t ON t.id = r.task_id
                           WHERE t.demand_id = ?1 AND r.status IN ({ACTIVE_RUN_STATUSES})
                         )"
                    ),
                    [acceptance.demand_id.as_str()],
                    |row| row.get::<_, bool>(0),
                )
                .map_err(DbError::from)
        })?;
        if active {
            Err(ChangeIntakeServiceError::ActiveRun)
        } else {
            Ok(())
        }
    }

    fn load_acceptance(
        &self,
        acceptance_id: &AcceptanceId,
    ) -> Result<AcceptanceRecord, ChangeIntakeServiceError> {
        let acceptance = self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT run_id FROM acceptance_records WHERE id = ?1",
                    [acceptance_id.as_str()],
                    |row| row.get::<_, String>(0),
                )
                .optional()
                .map_err(DbError::from)
        })?;
        let Some(run_id) = acceptance else {
            return Err(ChangeIntakeServiceError::NotFound);
        };
        crate::db::repositories::AcceptanceReadRepository::new(self.db.clone())
            .find_for_run(&crate::domain::ids::RunId::new(run_id))?
            .ok_or(ChangeIntakeServiceError::NotFound)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChangeIntakeWorkbenchView {
    pub session: ChangeIntakeSession,
    pub questions: Vec<ChangeIntakeQuestionView>,
    pub interactions: Vec<ChangeIntakeInteraction>,
    pub current_proposal: Option<ChangeIntakeProposal>,
    pub confirmation: Option<ChangeIntakeConfirmation>,
    pub materialization_intent: Option<MaterializationIntent>,
    pub record: Option<ChangeIntakeRecord>,
    pub integrity: ChangeIntakeIntegrityView,
    pub execution_allowed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChangeIntakeQuestionView {
    pub field: &'static str,
    pub label: &'static str,
    pub answered: bool,
    pub answer: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChangeIntakeIntegrityView {
    pub context_current: bool,
    pub record_current: bool,
}

fn clarification_questions(value: &serde_json::Value) -> Vec<ChangeIntakeQuestionView> {
    let object = value.as_object();
    [
        ("change_reason", "为什么需要变更"),
        ("needed_timing", "何时需要处理"),
        ("expected_scope", "变化涉及什么范围"),
        ("expected_outcome", "期望结果是什么"),
        ("success_criteria", "成功标准是什么"),
        ("preserved_items", "哪些内容不能改变"),
    ]
    .into_iter()
    .map(|(field, label)| {
        let answer = object
            .and_then(|object| object.get(field))
            .and_then(serde_json::Value::as_str)
            .filter(|answer| !answer.trim().is_empty())
            .map(str::to_string);
        ChangeIntakeQuestionView {
            field,
            label,
            answered: answer.is_some(),
            answer,
        }
    })
    .collect()
}

fn selected_blueprint(
    proposal: &ChangeIntakeProposal,
    selected_route: ChangeRoute,
) -> Result<serde_json::Value, ChangeIntakeServiceError> {
    match selected_route {
        ChangeRoute::ImplementationCorrection => proposal
            .route_blueprints
            .implementation_correction
            .available
            .then_some(
                &proposal
                    .route_blueprints
                    .implementation_correction
                    .blueprint,
            )
            .and_then(Option::as_ref)
            .map(serde_json::to_value)
            .transpose()?
            .ok_or(ChangeIntakeServiceError::RouteUnavailable),
        ChangeRoute::CurrentDemandChange => proposal
            .route_blueprints
            .current_demand_change
            .available
            .then_some(&proposal.route_blueprints.current_demand_change.domain_plan)
            .and_then(Option::as_ref)
            .map(serde_json::to_value)
            .transpose()?
            .ok_or(ChangeIntakeServiceError::RouteUnavailable),
        ChangeRoute::Backlog => proposal
            .route_blueprints
            .backlog
            .available
            .then(|| serde_json::to_value(&proposal.route_blueprints.backlog))
            .transpose()?
            .ok_or(ChangeIntakeServiceError::RouteUnavailable),
        ChangeRoute::NewDemand => proposal
            .route_blueprints
            .new_demand
            .available
            .then(|| serde_json::to_value(&proposal.route_blueprints.new_demand))
            .transpose()?
            .ok_or(ChangeIntakeServiceError::RouteUnavailable),
    }
}

pub(crate) fn canonical_proposal_hash(
    proposal: &ChangeIntakeProposal,
) -> Result<String, serde_json::Error> {
    let output = ChangeIntakeAdvisorOutput {
        context_hash: proposal.context_hash.clone(),
        summary: proposal.summary.clone(),
        recommended_route: proposal.recommended_route,
        rationale: proposal.rationale.clone(),
        impact: proposal.impact.clone(),
        preserved_items: proposal.preserved_items.clone(),
        changed_items: proposal.changed_items.clone(),
        route_blueprints: proposal.route_blueprints.clone(),
        missing_questions: proposal.missing_questions.clone(),
    };
    Ok(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&output)?)
    ))
}

pub(crate) fn canonical_confirmation_subject_hash(
    session: &ChangeIntakeSession,
    proposal: &ChangeIntakeProposal,
    selected_route: ChangeRoute,
    override_reason: Option<&str>,
    disposition: Option<CurrentDeliveryDisposition>,
) -> Result<(serde_json::Value, String), ChangeIntakeServiceError> {
    let selected_blueprint = selected_blueprint(proposal, selected_route)?;
    let subject = json!({
        "policy": session.policy,
        "presentation": session.presentation,
        "context_hash": session.context_hash,
        "proposal_id": proposal.id.as_str(),
        "proposal_hash": proposal.proposal_hash,
        "selected_route": selected_route.as_str(),
        "override_reason": override_reason,
        "current_delivery_disposition": disposition.map(|value| value.as_str()),
        "selected_blueprint": selected_blueprint,
    });
    let subject_hash = format!("{:x}", Sha256::digest(serde_json::to_vec(&subject)?));
    Ok((subject["selected_blueprint"].clone(), subject_hash))
}

fn contains_chinese(value: &str) -> bool {
    value.chars().any(|character| {
        matches!(
            character as u32,
            0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff
        )
    })
}

fn map_control_error(error: DbError) -> ChangeIntakeServiceError {
    match error {
        DbError::NotFound => ChangeIntakeServiceError::NotFound,
        DbError::ChangeIntakeConflict | DbError::InvalidStateTransition => {
            ChangeIntakeServiceError::StateConflict
        }
        other => ChangeIntakeServiceError::Database(other),
    }
}

fn ensure_clarification_complete(
    value: &serde_json::Value,
) -> Result<(), ChangeIntakeServiceError> {
    if clarification_questions(value)
        .iter()
        .all(|question| question.answered)
    {
        Ok(())
    } else {
        Err(ChangeIntakeServiceError::ClarificationIncomplete)
    }
}

fn clarification_input(
    value: &serde_json::Value,
) -> Result<ChangeIntakeClarification, ChangeIntakeServiceError> {
    ensure_clarification_complete(value)?;
    let get = |field: &str| {
        value
            .get(field)
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
            .ok_or(ChangeIntakeServiceError::ClarificationIncomplete)
    };
    Ok(ChangeIntakeClarification {
        change_reason: get("change_reason")?,
        needed_timing: get("needed_timing")?,
        expected_scope: get("expected_scope")?,
        expected_outcome: get("expected_outcome")?,
        success_criteria: get("success_criteria")?,
        preserved_items: get("preserved_items")?,
    })
}

fn validate_proposal_semantics(
    output: &ChangeIntakeAdvisorOutput,
) -> Result<(), ChangeIntakeServiceError> {
    if !output.missing_questions.is_empty() {
        return Err(ChangeIntakeServiceError::InvalidProposal);
    }
    let assessments = [
        &output.impact.requirements,
        &output.impact.architecture,
        &output.impact.ui,
        &output.impact.testing,
        &output.impact.permissions,
        &output.impact.decision_boundary,
    ];
    let has_implementation_gap = assessments
        .iter()
        .any(|assessment| assessment.classification == ImpactClassification::ImplementationGap);
    let has_material_change = assessments
        .iter()
        .any(|assessment| assessment.classification == ImpactClassification::MaterialChange);
    let implementation_available = output.route_blueprints.implementation_correction.available;
    if implementation_available {
        let bounded_permissions = matches!(
            output.impact.permissions.classification,
            ImpactClassification::Preserved | ImpactClassification::NotApplicableWithReason
        );
        let bounded_decision_boundary = matches!(
            output.impact.decision_boundary.classification,
            ImpactClassification::Preserved | ImpactClassification::NotApplicableWithReason
        );
        if !has_implementation_gap
            || has_material_change
            || !bounded_permissions
            || !bounded_decision_boundary
        {
            return Err(ChangeIntakeServiceError::InvalidProposal);
        }
    }
    if output.route_blueprints.current_demand_change.available && !has_material_change {
        return Err(ChangeIntakeServiceError::InvalidProposal);
    }
    for blueprint in [
        output
            .route_blueprints
            .implementation_correction
            .blueprint
            .as_ref(),
        output
            .route_blueprints
            .backlog
            .requires_correction_blueprint
            .as_ref(),
        output
            .route_blueprints
            .new_demand
            .requires_correction_blueprint
            .as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        if blueprint
            .replacement_task
            .verification_commands
            .iter()
            .any(|command| !VerificationCommand::is_registered(command))
        {
            return Err(ChangeIntakeServiceError::InvalidProposal);
        }
    }
    Ok(())
}

fn current_timestamp(db: &Database) -> Result<String, DbError> {
    db.with_connection(|connection| {
        connection
            .query_row("SELECT CURRENT_TIMESTAMP", [], |row| row.get(0))
            .map_err(DbError::from)
    })
}

struct AnalysisContext {
    session: ChangeIntakeSession,
    acceptance: AcceptanceRecord,
    persisted: PersistedStartContext,
    task_title: String,
    task_body: String,
    contract: TaskLoopContractTerms,
    change_summary: String,
    reviewer_summary: String,
    evidence_summaries: Vec<serde_json::Value>,
}

fn load_analysis_context(
    connection: &rusqlite::Connection,
    session: &ChangeIntakeSession,
    acceptance: AcceptanceRecord,
    contract: crate::domain::loop_contract::LoopContractReview,
) -> Result<AnalysisContext, DbError> {
    let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Deferred)?;
    let persisted =
        load_persisted_context(&transaction, &session.acceptance_id)?.ok_or(DbError::NotFound)?;
    validate_persisted_context(&transaction, &persisted, &acceptance)?;
    let evidence_summaries = load_evidence_summaries(&transaction, session.run_id.as_str())?;
    let (task_title, task_body, change_summary, reviewer_summary) = transaction.query_row(
        "SELECT t.title, t.body,
                COALESCE(ir.change_summary, ''), COALESCE(rr.summary, '')
         FROM internal_tasks t
         JOIN runs r ON r.task_id = t.id
         JOIN run_iterations i ON i.run_id = r.id
         JOIN iteration_results ir ON ir.iteration_id = i.id
         JOIN reviewer_results rr ON rr.iteration_id = i.id
         WHERE r.id = ?1
         ORDER BY i.sequence DESC LIMIT 1",
        [session.run_id.as_str()],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        },
    )?;
    let context = AnalysisContext {
        session: session.clone(),
        acceptance,
        persisted,
        task_title,
        task_body,
        contract: contract.terms,
        change_summary: sanitize_summary(&change_summary),
        reviewer_summary: sanitize_summary(&reviewer_summary),
        evidence_summaries,
    };
    transaction.commit()?;
    Ok(context)
}

#[derive(Debug)]
struct ClarificationContext {
    project_root: String,
    demand_id: String,
    session_id: String,
    status: String,
    acceptance_id: String,
    run_id: String,
    task_id: String,
    loop_contract_id: String,
    source_snapshot_id: String,
    context_hash: String,
    draft_path: String,
    change_request: String,
}

fn load_clarification_context(
    transaction: &Transaction<'_>,
    session_id: &ChangeIntakeSessionId,
) -> Result<Option<ClarificationContext>, DbError> {
    transaction
        .query_row(
            "SELECT p.root_path, s.demand_id, s.id, s.status, s.acceptance_id, s.run_id,
                    s.task_id, s.loop_contract_id, s.source_snapshot_id, s.context_hash,
                    s.draft_path, COALESCE(a.reason, '')
             FROM change_intake_sessions s
             JOIN projects p ON p.id = s.project_id
             JOIN acceptance_records a ON a.id = s.acceptance_id
             WHERE s.id = ?1",
            [session_id.as_str()],
            |row| {
                Ok(ClarificationContext {
                    project_root: row.get(0)?,
                    demand_id: row.get(1)?,
                    session_id: row.get(2)?,
                    status: row.get(3)?,
                    acceptance_id: row.get(4)?,
                    run_id: row.get(5)?,
                    task_id: row.get(6)?,
                    loop_contract_id: row.get(7)?,
                    source_snapshot_id: row.get(8)?,
                    context_hash: row.get(9)?,
                    draft_path: row.get(10)?,
                    change_request: row.get(11)?,
                })
            },
        )
        .optional()
        .map_err(DbError::from)
}

fn clarification_projection(
    transaction: &Transaction<'_>,
    session_id: &ChangeIntakeSessionId,
) -> Result<BTreeMap<String, String>, DbError> {
    let mut statement = transaction.prepare(
        "SELECT body_json FROM change_intake_interactions
         WHERE session_id = ?1 AND interaction_type = 'clarification'
         ORDER BY sequence",
    )?;
    let mut rows = statement.query([session_id.as_str()])?;
    let mut projection = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let body: serde_json::Value = serde_json::from_str(&row.get::<_, String>(0)?)?;
        let field = body
            .get("field")
            .and_then(serde_json::Value::as_str)
            .ok_or(DbError::ContextMismatch)?;
        let answer = body
            .get("answer")
            .and_then(serde_json::Value::as_str)
            .ok_or(DbError::ContextMismatch)?;
        if !is_clarification_field(field) || answer.trim().is_empty() {
            return Err(DbError::ContextMismatch);
        }
        projection.insert(field.to_string(), answer.to_string());
    }
    Ok(projection)
}

fn is_clarification_field(field: &str) -> bool {
    matches!(
        field,
        "change_reason"
            | "needed_timing"
            | "expected_scope"
            | "expected_outcome"
            | "success_criteria"
            | "preserved_items"
    )
}

fn write_clarification_draft(
    context: &ClarificationContext,
    clarification: &BTreeMap<String, String>,
) -> Result<(), DbError> {
    let unresolved = "待用户澄清";
    write_draft(
        Path::new(&context.project_root),
        &ChangeIntakeDraftProjection {
            demand_id: &context.demand_id,
            intake_id: &context.session_id,
            status: ChangeIntakeStatus::Clarifying,
            stage: ChangeIntakeStage::ClarifyIntent,
            acceptance_id: &context.acceptance_id,
            run_id: &context.run_id,
            task_id: &context.task_id,
            loop_contract_id: &context.loop_contract_id,
            source_snapshot_id: &context.source_snapshot_id,
            context_hash: &context.context_hash,
            change_request: &context.change_request,
            clarification: ChangeIntakeClarificationProjection {
                change_reason: clarification
                    .get("change_reason")
                    .map(String::as_str)
                    .unwrap_or(unresolved),
                needed_timing: clarification
                    .get("needed_timing")
                    .map(String::as_str)
                    .unwrap_or(unresolved),
                expected_scope: clarification
                    .get("expected_scope")
                    .map(String::as_str)
                    .unwrap_or(unresolved),
                expected_outcome: clarification
                    .get("expected_outcome")
                    .map(String::as_str)
                    .unwrap_or(unresolved),
                success_criteria: clarification
                    .get("success_criteria")
                    .map(String::as_str)
                    .unwrap_or(unresolved),
                preserved_items: clarification
                    .get("preserved_items")
                    .map(String::as_str)
                    .unwrap_or(unresolved),
            },
        },
    )?;
    Ok(())
}

fn remove_empty_session_dir(draft_path: &Path) -> Result<(), DbError> {
    let session_dir = draft_path.parent().ok_or(DbError::ContextMismatch)?;
    match std::fs::remove_dir(session_dir) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::DirectoryNotEmpty => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn validate_acceptance_projection(
    db: &Database,
    record: &AcceptanceRecord,
) -> Result<(), ChangeIntakeServiceError> {
    let root = db.with_connection(|connection| {
        connection
            .query_row(
                "SELECT root_path FROM projects WHERE id = ?1",
                [record.project_id.as_str()],
                |row| row.get::<_, String>(0),
            )
            .map_err(DbError::from)
    })?;
    if acceptance_projection_matches(Path::new(&root), record)? {
        Ok(())
    } else {
        Err(ChangeIntakeServiceError::AcceptanceIntegrity)
    }
}

fn acceptance_projection_matches(root: &Path, record: &AcceptanceRecord) -> Result<bool, DbError> {
    let rendered = render_acceptance(&AcceptanceProjection {
        acceptance_id: record.id.as_str(),
        project_id: record.project_id.as_str(),
        demand_id: record.demand_id.as_str(),
        task_id: record.task_id.as_str(),
        run_id: record.run_id.as_str(),
        decision: match record.decision {
            AcceptanceDecision::Accepted => "accepted",
            AcceptanceDecision::ChangeRequested => "change_requested",
        },
        reason: record.reason.as_deref(),
        policy_id: &record.policy.policy_id,
        policy_version: &record.policy.version,
        policy_hash: &record.policy.content_hash,
        acknowledgement_id: record.policy_acknowledgement_id.as_str(),
        presentation: record.presentation.as_ref(),
        presentation_acknowledgement_id: record
            .presentation_acknowledgement_id
            .as_ref()
            .map(|id| id.as_str()),
        source_snapshot_id: record.source_snapshot_id.as_str(),
        source_snapshot_hash: &record.source_snapshot_hash,
        task_context_hash: &record.task_context_hash,
        loop_contract_id: record.loop_contract_id.as_str(),
        loop_contract_hash: &record.loop_contract_hash,
        evidence_manifest_hash: &record.evidence_manifest_hash,
        change_summary_hash: &record.change_summary_hash,
        reviewer_result_hash: &record.reviewer_result_hash,
        knowledge_candidate_id: record.knowledge_candidate_id.as_ref().map(|id| id.as_str()),
        created_at: &record.created_at,
    });
    let expected_path = format!(".ai-dev/acceptance/{}/{}.md", record.demand_id, record.id);
    let actual = crate::ai_dev_fs::file_transaction::read(root, &root.join(&record.record_path));
    Ok(record.record_path == expected_path
        && sha256(&rendered) == record.record_hash
        && matches!(actual, Ok(bytes) if bytes == rendered))
}

#[derive(Debug)]
struct PersistedStartContext {
    project_root: String,
    project_id: String,
    demand_id: String,
    demand_title: String,
    demand_raw_text: String,
    demand_status: String,
    demand_is_current: bool,
    task_id: String,
    task_status: String,
    run_id: String,
    run_status: String,
    loop_contract_id: String,
    contract_status: String,
    source_snapshot_id: String,
    snapshot_status: String,
    snapshot_hash: String,
    task_context_hash: String,
    acceptance_reason: Option<String>,
    acceptance_decision: String,
    acceptance_policy_id: String,
    acceptance_policy_version: String,
    acceptance_policy_hash: String,
    acceptance_policy_acknowledgement_id: String,
    acceptance_presentation_locale: Option<String>,
    acceptance_presentation_version: Option<String>,
    acceptance_presentation_hash: Option<String>,
    acceptance_presentation_acknowledgement_id: Option<String>,
    acceptance_source_snapshot_hash: String,
    acceptance_loop_contract_hash: String,
    acceptance_evidence_manifest_hash: String,
    acceptance_change_summary_hash: String,
    acceptance_reviewer_result_hash: String,
    acceptance_record_path: String,
    acceptance_record_hash: String,
    binding_current: bool,
}

fn load_persisted_context(
    transaction: &Transaction<'_>,
    acceptance_id: &AcceptanceId,
) -> Result<Option<PersistedStartContext>, DbError> {
    transaction
        .query_row(
            "SELECT p.root_path, a.project_id, a.demand_id, d.title, d.raw_text, d.status,
                    d.is_current, a.task_id, t.status, a.run_id, r.status,
                    a.loop_contract_id, c.status, a.source_snapshot_id, s.status, s.content_hash,
                    a.task_context_hash, a.reason, a.decision, a.policy_id, a.policy_version,
                    a.policy_hash, a.policy_acknowledgement_id, a.presentation_locale,
                    a.presentation_version, a.presentation_hash,
                    a.presentation_acknowledgement_id, a.source_snapshot_hash,
                    a.loop_contract_hash, a.evidence_manifest_hash, a.change_summary_hash,
                    a.reviewer_result_hash, a.record_path, a.record_hash,
                    COALESCE(
                      a.project_id = d.project_id
                      AND a.project_id = t.project_id
                      AND a.demand_id = t.demand_id
                      AND a.demand_id = s.demand_id
                      AND a.demand_id = c.demand_id
                      AND a.task_id = r.task_id
                      AND a.task_id = c.task_id
                      AND a.loop_contract_id = t.loop_contract_id
                      AND a.loop_contract_id = r.loop_contract_id
                      AND a.source_snapshot_id = t.source_snapshot_id
                      AND a.source_snapshot_id = r.source_snapshot_id
                      AND a.source_snapshot_id = c.source_snapshot_id
                      AND a.source_snapshot_hash = r.source_snapshot_hash
                      AND a.source_snapshot_hash = c.source_snapshot_hash
                      AND a.source_snapshot_hash = s.content_hash
                      AND a.task_context_hash = t.task_context_hash
                      AND a.task_context_hash = r.task_context_hash
                      AND a.task_context_hash = c.task_context_hash,
                      0
                    )
             FROM acceptance_records a
             JOIN projects p ON p.id = a.project_id
             JOIN demands d ON d.id = a.demand_id
             JOIN internal_tasks t ON t.id = a.task_id
             JOIN runs r ON r.id = a.run_id
             JOIN loop_contracts c ON c.id = a.loop_contract_id
             JOIN source_of_truth_snapshots s ON s.id = a.source_snapshot_id
             WHERE a.id = ?1",
            [acceptance_id.as_str()],
            |row| {
                Ok(PersistedStartContext {
                    project_root: row.get(0)?,
                    project_id: row.get(1)?,
                    demand_id: row.get(2)?,
                    demand_title: row.get(3)?,
                    demand_raw_text: row.get(4)?,
                    demand_status: row.get(5)?,
                    demand_is_current: row.get(6)?,
                    task_id: row.get(7)?,
                    task_status: row.get(8)?,
                    run_id: row.get(9)?,
                    run_status: row.get(10)?,
                    loop_contract_id: row.get(11)?,
                    contract_status: row.get(12)?,
                    source_snapshot_id: row.get(13)?,
                    snapshot_status: row.get(14)?,
                    snapshot_hash: row.get(15)?,
                    task_context_hash: row.get(16)?,
                    acceptance_reason: row.get(17)?,
                    acceptance_decision: row.get(18)?,
                    acceptance_policy_id: row.get(19)?,
                    acceptance_policy_version: row.get(20)?,
                    acceptance_policy_hash: row.get(21)?,
                    acceptance_policy_acknowledgement_id: row.get(22)?,
                    acceptance_presentation_locale: row.get(23)?,
                    acceptance_presentation_version: row.get(24)?,
                    acceptance_presentation_hash: row.get(25)?,
                    acceptance_presentation_acknowledgement_id: row.get(26)?,
                    acceptance_source_snapshot_hash: row.get(27)?,
                    acceptance_loop_contract_hash: row.get(28)?,
                    acceptance_evidence_manifest_hash: row.get(29)?,
                    acceptance_change_summary_hash: row.get(30)?,
                    acceptance_reviewer_result_hash: row.get(31)?,
                    acceptance_record_path: row.get(32)?,
                    acceptance_record_hash: row.get(33)?,
                    binding_current: row.get(34)?,
                })
            },
        )
        .optional()
        .map_err(DbError::from)
}

fn validate_evidence(
    acceptance: &AcceptanceRecord,
    evidence: &TaskEvidence,
) -> Result<(), ChangeIntakeServiceError> {
    if acceptance.decision != AcceptanceDecision::ChangeRequested {
        return Err(ChangeIntakeServiceError::NotChangeRequested);
    }
    if evidence.acceptance.as_ref() != Some(acceptance)
        || evidence.acceptance_integrity.status != "valid"
    {
        return Err(ChangeIntakeServiceError::AcceptanceIntegrity);
    }
    let binding_is_current = evidence.run.as_ref().is_some_and(|run| {
        run.id == acceptance.run_id.as_str()
            && run.status == "passed"
            && run.loop_contract_id == acceptance.loop_contract_id.as_str()
            && run.source_snapshot_id == acceptance.source_snapshot_id.as_str()
            && run.source_snapshot_hash == acceptance.source_snapshot_hash
            && run.task_context_hash == acceptance.task_context_hash
    }) && evidence.task.id == acceptance.task_id.as_str()
        && evidence.task.status == "change_requested"
        && evidence.demand.id == acceptance.demand_id.as_str()
        && evidence.demand.status == "change_requested"
        && evidence.bindings.current
        && evidence.bindings.source_of_truth_integrity
        && evidence.bindings.execution_authority_integrity
        && evidence.bindings.snapshot_hash_matches
        && evidence.bindings.contract_binding_matches
        && evidence.bindings.run_binding_matches
        && evidence.bindings.task_context_matches
        && evidence.completion_integrity.status == "valid";
    if !binding_is_current {
        return Err(ChangeIntakeServiceError::StaleBinding);
    }
    if acceptance.presentation.is_none() || acceptance.presentation_acknowledgement_id.is_none() {
        return Err(ChangeIntakeServiceError::AcceptanceIntegrity);
    }
    Ok(())
}

fn validate_persisted_context(
    transaction: &Transaction<'_>,
    persisted: &PersistedStartContext,
    acceptance: &AcceptanceRecord,
) -> Result<(), DbError> {
    let current_contract_hash =
        contract_hash_in_transaction(transaction, &persisted.loop_contract_id)?;
    let presentation_matches = match (
        acceptance.presentation.as_ref(),
        acceptance.presentation_acknowledgement_id.as_ref(),
    ) {
        (Some(presentation), Some(acknowledgement_id)) => {
            persisted.acceptance_presentation_locale.as_deref()
                == Some(presentation.locale.as_str())
                && persisted.acceptance_presentation_version.as_deref()
                    == Some(presentation.presentation_version.as_str())
                && persisted.acceptance_presentation_hash.as_deref()
                    == Some(presentation.presentation_hash.as_str())
                && persisted
                    .acceptance_presentation_acknowledgement_id
                    .as_deref()
                    == Some(acknowledgement_id.as_str())
        }
        _ => false,
    };
    let unchanged = persisted.project_id == acceptance.project_id.as_str()
        && persisted.demand_id == acceptance.demand_id.as_str()
        && persisted.demand_status == "change_requested"
        && persisted.task_id == acceptance.task_id.as_str()
        && persisted.task_status == "change_requested"
        && persisted.run_id == acceptance.run_id.as_str()
        && persisted.run_status == "passed"
        && persisted.loop_contract_id == acceptance.loop_contract_id.as_str()
        && persisted.contract_status == "confirmed"
        && persisted.source_snapshot_id == acceptance.source_snapshot_id.as_str()
        && persisted.snapshot_status == "current"
        && persisted.snapshot_hash == acceptance.source_snapshot_hash
        && persisted.task_context_hash == acceptance.task_context_hash
        && persisted.acceptance_reason == acceptance.reason
        && persisted.acceptance_decision == "change_requested"
        && persisted.acceptance_policy_id == acceptance.policy.policy_id
        && persisted.acceptance_policy_version == acceptance.policy.version
        && persisted.acceptance_policy_hash == acceptance.policy.content_hash
        && persisted.acceptance_policy_acknowledgement_id
            == acceptance.policy_acknowledgement_id.as_str()
        && presentation_matches
        && persisted.acceptance_source_snapshot_hash == acceptance.source_snapshot_hash
        && persisted.acceptance_loop_contract_hash == acceptance.loop_contract_hash
        && persisted.acceptance_evidence_manifest_hash == acceptance.evidence_manifest_hash
        && persisted.acceptance_change_summary_hash == acceptance.change_summary_hash
        && persisted.acceptance_reviewer_result_hash == acceptance.reviewer_result_hash
        && persisted.acceptance_record_path == acceptance.record_path
        && persisted.acceptance_record_hash == acceptance.record_hash
        && persisted.binding_current
        && current_contract_hash == acceptance.loop_contract_hash
        && acceptance_projection_matches(Path::new(&persisted.project_root), acceptance)?;
    if unchanged {
        Ok(())
    } else {
        Err(DbError::StaleContractBinding)
    }
}

fn ensure_start_available(
    transaction: &Transaction<'_>,
    persisted: &PersistedStartContext,
    acceptance_id: &AcceptanceId,
) -> Result<(), DbError> {
    let active_run = transaction.query_row(
        &format!(
            "SELECT EXISTS(
               SELECT 1 FROM runs r JOIN internal_tasks t ON t.id = r.task_id
               WHERE t.demand_id = ?1 AND r.status IN ({ACTIVE_RUN_STATUSES})
             )"
        ),
        [&persisted.demand_id],
        |row| row.get::<_, bool>(0),
    )?;
    if active_run {
        return Err(DbError::ActiveRunExists);
    }
    let active_intake = transaction.query_row(
        &format!(
            "SELECT EXISTS(
               SELECT 1 FROM change_intake_sessions
               WHERE demand_id = ?1 AND status IN ({ACTIVE_INTAKE_STATUSES})
             )"
        ),
        [&persisted.demand_id],
        |row| row.get::<_, bool>(0),
    )?;
    if active_intake {
        return Err(DbError::ChangeIntakeConflict);
    }
    let completed = transaction.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM change_intake_records WHERE acceptance_id = ?1
           UNION ALL
           SELECT 1 FROM change_intake_sessions
           WHERE acceptance_id = ?1 AND status = 'completed'
         )",
        [acceptance_id.as_str()],
        |row| row.get::<_, bool>(0),
    )?;
    if completed {
        return Err(DbError::InvalidStateTransition);
    }
    Ok(())
}

fn find_policy_acknowledgement(
    transaction: &Transaction<'_>,
    project_id: &str,
    policy: &crate::domain::policy::PolicyReference,
) -> Result<Option<PolicyAcknowledgementId>, DbError> {
    transaction
        .query_row(
            "SELECT id FROM project_policy_acknowledgements
             WHERE project_id = ?1 AND policy_id = ?2
               AND policy_version = ?3 AND policy_hash = ?4",
            params![
                project_id,
                policy.policy_id,
                policy.version,
                policy.content_hash
            ],
            |row| row.get::<_, String>(0).map(PolicyAcknowledgementId::new),
        )
        .optional()
        .map_err(DbError::from)
}

fn find_presentation_acknowledgement(
    transaction: &Transaction<'_>,
    project_id: &str,
    presentation: &PolicyPresentationReference,
) -> Result<Option<PolicyPresentationAcknowledgementId>, DbError> {
    transaction
        .query_row(
            "SELECT id FROM project_policy_presentation_acknowledgements
             WHERE project_id = ?1 AND policy_id = ?2 AND policy_version = ?3
               AND policy_hash = ?4 AND locale = ?5
               AND presentation_version = ?6 AND presentation_hash = ?7",
            params![
                project_id,
                presentation.policy_id,
                presentation.policy_version,
                presentation.policy_hash,
                presentation.locale,
                presentation.presentation_version,
                presentation.presentation_hash,
            ],
            |row| {
                row.get::<_, String>(0)
                    .map(PolicyPresentationAcknowledgementId::new)
            },
        )
        .optional()
        .map_err(DbError::from)
}

fn latest_restartable_session(
    transaction: &Transaction<'_>,
    acceptance_id: &AcceptanceId,
    demand_id: &str,
) -> Result<Option<ChangeIntakeSessionId>, DbError> {
    transaction
        .query_row(
            "SELECT id FROM change_intake_sessions
             WHERE acceptance_id = ?1 AND demand_id = ?2
               AND status IN ('cancelled', 'policy_violation')
             ORDER BY rowid DESC LIMIT 1",
            params![acceptance_id.as_str(), demand_id],
            |row| row.get::<_, String>(0).map(ChangeIntakeSessionId::new),
        )
        .optional()
        .map_err(DbError::from)
}

fn context_hash(
    persisted: &PersistedStartContext,
    acceptance: &AcceptanceRecord,
    evidence_summaries: &[serde_json::Value],
    policy: &crate::domain::policy::PolicyReference,
    policy_acknowledgement_id: &PolicyAcknowledgementId,
    presentation: &PolicyPresentationReference,
    presentation_acknowledgement_id: &PolicyPresentationAcknowledgementId,
) -> Result<String, DbError> {
    let value = json!({
        "policy": policy,
        "policy_acknowledgement_id": policy_acknowledgement_id.as_str(),
        "presentation": presentation,
        "presentation_acknowledgement_id": presentation_acknowledgement_id.as_str(),
        "acceptance": {
            "id": acceptance.id.as_str(),
            "record_hash": acceptance.record_hash,
            "reason": acceptance.reason,
            "evidence_manifest_hash": acceptance.evidence_manifest_hash,
            "change_summary_hash": acceptance.change_summary_hash,
            "reviewer_result_hash": acceptance.reviewer_result_hash,
        },
        "bindings": {
            "project_id": acceptance.project_id.as_str(),
            "demand_id": acceptance.demand_id.as_str(),
            "task_id": acceptance.task_id.as_str(),
            "run_id": acceptance.run_id.as_str(),
            "loop_contract_id": acceptance.loop_contract_id.as_str(),
            "loop_contract_hash": acceptance.loop_contract_hash,
            "source_snapshot_id": acceptance.source_snapshot_id.as_str(),
            "source_snapshot_hash": acceptance.source_snapshot_hash,
            "task_context_hash": acceptance.task_context_hash,
        },
        "demand": {
            "title": persisted.demand_title,
            "raw_text": sanitize_summary(&persisted.demand_raw_text),
            "status": persisted.demand_status,
            "is_current": persisted.demand_is_current,
        },
        "evidence_summaries": evidence_summaries,
    });
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(&value)?)))
}

fn load_evidence_summaries(
    transaction: &Transaction<'_>,
    run_id: &str,
) -> Result<Vec<serde_json::Value>, DbError> {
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
        .collect::<Result<Vec<_>, _>>()?;
    Ok(values)
}

fn contract_hash_in_transaction(
    transaction: &Transaction<'_>,
    contract_id: &str,
) -> Result<String, DbError> {
    let json = transaction.query_row(
        "SELECT json_object(
           'id', id, 'project_id', project_id, 'demand_id', demand_id, 'task_id', task_id,
           'source_snapshot_id', source_snapshot_id, 'source_snapshot_hash', source_snapshot_hash,
           'task_context_hash', task_context_hash, 'version', version, 'status', status,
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
    let value: serde_json::Value = serde_json::from_str(&json)?;
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(&value)?)))
}

fn sanitize_summary(value: &str) -> String {
    value
        .chars()
        .filter(|character| !character.is_control() || matches!(character, '\n' | '\t'))
        .take(4_096)
        .collect::<String>()
        .trim()
        .to_string()
}

fn initial_projection<'a>(
    input: &'a NewChangeIntakeSession,
    change_request: &'a str,
) -> ChangeIntakeDraftProjection<'a> {
    ChangeIntakeDraftProjection {
        demand_id: input.demand_id.as_str(),
        intake_id: input.id.as_str(),
        status: ChangeIntakeStatus::Created,
        stage: ChangeIntakeStage::LoadContext,
        acceptance_id: input.acceptance_id.as_str(),
        run_id: input.run_id.as_str(),
        task_id: input.task_id.as_str(),
        loop_contract_id: input.loop_contract_id.as_str(),
        source_snapshot_id: input.source_snapshot_id.as_str(),
        context_hash: &input.context_hash,
        change_request,
        clarification: ChangeIntakeClarificationProjection {
            change_reason: "待用户澄清",
            needed_timing: "待用户澄清",
            expected_scope: "待用户澄清",
            expected_outcome: "待用户澄清",
            success_criteria: "待用户澄清",
            preserved_items: "待用户澄清",
        },
    }
}

fn insert_session(
    transaction: &Transaction<'_>,
    input: &NewChangeIntakeSession,
) -> Result<(), DbError> {
    transaction.execute(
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
    Ok(())
}

fn map_start_error(error: DbError) -> ChangeIntakeServiceError {
    match error {
        DbError::NotFound => ChangeIntakeServiceError::NotFound,
        DbError::PolicyNotAcknowledged => ChangeIntakeServiceError::MachinePolicyNotAcknowledged,
        DbError::PolicyPresentationNotAcknowledged => {
            ChangeIntakeServiceError::PresentationNotAcknowledged
        }
        DbError::ActiveRunExists => ChangeIntakeServiceError::ActiveRun,
        DbError::ChangeIntakeConflict => ChangeIntakeServiceError::ActiveIntake,
        DbError::InvalidStateTransition => ChangeIntakeServiceError::Completed,
        DbError::StaleContractBinding | DbError::ContextMismatch => {
            ChangeIntakeServiceError::StaleBinding
        }
        other => ChangeIntakeServiceError::Database(other),
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ChangeIntakeServiceError {
    #[error("Acceptance record was not found")]
    NotFound,
    #[error("only immutable change_requested Acceptance records can start Change Intake")]
    NotChangeRequested,
    #[error("Acceptance projection integrity is invalid")]
    AcceptanceIntegrity,
    #[error("Acceptance binding is stale")]
    StaleBinding,
    #[error("the Change Intake machine policy has not been acknowledged")]
    MachinePolicyNotAcknowledged,
    #[error("the Change Intake Chinese policy presentation has not been acknowledged")]
    PresentationNotAcknowledged,
    #[error("an active Change Intake already exists for this demand")]
    ActiveIntake,
    #[error("an active run exists for this demand")]
    ActiveRun,
    #[error("a completed Change Intake already exists for this Acceptance")]
    Completed,
    #[error("the bundled Change Intake presentation is missing")]
    MissingPresentation,
    #[error("clarification answer must be non-empty")]
    InvalidClarification,
    #[error("this Change Intake state does not accept clarification")]
    ClarificationNotAllowed,
    #[error("all six Change Intake clarification answers are required before analysis")]
    ClarificationIncomplete,
    #[error("this Change Intake state does not allow analysis")]
    AnalysisNotAllowed,
    #[error("this Change Intake state does not allow a manual proposal")]
    ProposalNotAllowed,
    #[error("the Change Intake proposal violates the selected route constraints")]
    InvalidProposal,
    #[error("the selected Change Intake route is unavailable")]
    RouteUnavailable,
    #[error("selecting a route different from the recommendation requires a Chinese reason")]
    OverrideReasonRequired,
    #[error("Backlog and new-demand routes require a current delivery disposition")]
    DeliveryDispositionRequired,
    #[error("the Change Intake proposal binding is stale")]
    ProposalStale,
    #[error("a conflicting Change Intake confirmation already exists")]
    ConfirmationConflict,
    #[error("the Change Intake state revision conflicts with this request")]
    StateConflict,
    #[error("Change Intake cannot be paused or cancelled during materialization")]
    MaterializingLocked,
    #[error(transparent)]
    Advisor(#[from] ChangeIntakeAdvisorError),
    #[error(transparent)]
    SourceOfTruth(#[from] SourceOfTruthError),
    #[error(transparent)]
    Serialization(#[from] serde_json::Error),
    #[error(transparent)]
    Evidence(#[from] EvidenceServiceError),
    #[error(transparent)]
    Database(#[from] DbError),
    #[error(transparent)]
    Policy(#[from] change_intake::PolicyLoadError),
    #[error(transparent)]
    Presentation(#[from] crate::policies::presentation::PresentationLoadError),
}
