use crate::ai_dev_fs::discovery::{
    content_set_hash, initialize_discovery_artifacts, validate_change_discovery_artifacts,
    validate_discovery_artifacts, write_change_decisions_projection,
    write_change_discovery_projection, write_change_readiness_projection,
    write_decisions_projection, write_discovery_projection, write_readiness_projection,
    ArtifactValidation,
};
use crate::ai_dev_fs::execution_context::{execution_artifacts_match, write_execution_artifacts};
use crate::ai_dev_fs::layout::{AiDevLayout, SOURCE_OF_TRUTH_FILES};
use crate::ai_dev_fs::snapshot::{
    change_discovery_draft_content_hash, current_projection_matches, draft_content_hash,
    freeze_change_discovery_snapshot, freeze_snapshot, project_current_snapshot, verify_snapshot,
    FreezeSnapshotRequest, SnapshotError,
};
use crate::db::repositories::{
    ChangeIntakeRepository, DeliveryPlanRepository, DemandRepository, DiscoverySessionRepository,
    PolicyAcknowledgementRepository, PolicyPresentationAcknowledgementRepository,
    SourceOfTruthRepository,
};
use crate::db::{Database, DbError};
use crate::domain::change_intake::{
    ChangeDiscoveryAuthority, ChangeIntakeConfirmation, ChangeRoute, MaterializationIntent,
    MaterializationIntentStatus,
};
use crate::domain::discovery::{
    ConfirmationRecord, ConfirmationSubject, DeliveryPlan, DiscoveryCheckpoint, DiscoveryDomain,
    DiscoveryDomainResolution, DiscoveryDomainState, DiscoveryDomainStatus,
    DiscoveryInteractionInput, DiscoveryReadinessGate, DiscoveryReadinessGateState,
    DiscoverySession, DiscoverySessionStatus, NewDeliveryPlan,
};
use crate::domain::ids::SourceOfTruthSnapshotId;
use crate::domain::ids::{DemandId, DiscoverySessionId, ProjectId};
use crate::domain::policy::PolicyReference;
use crate::domain::source_of_truth::{SourceOfTruthSnapshot, SourceOfTruthStatus};
use crate::domain::{demand::Demand, demand::DemandStatus};
use crate::policies::demand_discovery::{bundled_policy, bundled_rules, PolicyLoadError};
use crate::policies::presentation::{bundled_presentation, PresentationLoadError};
use crate::services::change_intake_materializer::ChangeIntakeMaterializer;
use crate::verification::runner::infer_verification_commands;

#[derive(Clone)]
pub struct DiscoveryService {
    db: Database,
    sessions: DiscoverySessionRepository,
    demands: DemandRepository,
    snapshots: SourceOfTruthRepository,
    delivery_plans: DeliveryPlanRepository,
}

impl DiscoveryService {
    pub fn new(db: Database) -> Self {
        Self {
            db: db.clone(),
            sessions: DiscoverySessionRepository::new(db.clone()),
            demands: DemandRepository::new(db.clone()),
            snapshots: SourceOfTruthRepository::new(db.clone()),
            delivery_plans: DeliveryPlanRepository::new(db),
        }
    }

    pub fn create_session(
        &self,
        project_id: &ProjectId,
        demand_id: &DemandId,
        policy: &PolicyReference,
    ) -> Result<DiscoverySession, DiscoveryServiceError> {
        if bundled_policy()?.reference() != *policy {
            return Err(DbError::StaleDiscoveryPolicy.into());
        }
        let presentation = bundled_presentation(&policy.policy_id, &policy.version, "zh-CN")?
            .ok_or(DbError::StaleDiscoveryPolicy)?;
        let demand = self
            .demands
            .find(demand_id)?
            .ok_or(DiscoveryServiceError::Database(DbError::NotFound))?;
        let session =
            self.sessions
                .create(project_id, demand_id, policy, &presentation.reference)?;
        let project = self
            .demands
            .project_for_demand(demand_id)?
            .ok_or(DiscoveryServiceError::Database(DbError::NotFound))?;
        if let Err(file_error) =
            initialize_discovery_artifacts(&project.root_path, &demand, &session, policy)
        {
            self.sessions
                .rollback_creation(&session.id, demand_id, demand.status.as_str())?;
            return Err(file_error.into());
        }
        Ok(session)
    }

    pub(crate) fn prepare_from_change_intake(
        &self,
        confirmation: &ChangeIntakeConfirmation,
        intent: &MaterializationIntent,
        authority: &ChangeDiscoveryAuthority,
    ) -> Result<(), DiscoveryServiceError> {
        let stored_confirmation = ChangeIntakeRepository::new(self.db.clone())
            .find_confirmation_for_session(&confirmation.session_id)?
            .ok_or(DbError::ChangeIntakeConflict)?;
        let intent_authority = intent.expected_state.get("change_discovery");
        if stored_confirmation != *confirmation
            || confirmation.selected_route != ChangeRoute::CurrentDemandChange
            || intent.status != MaterializationIntentStatus::Prepared
            || intent.confirmation_id != confirmation.id
            || intent.subject_hash != confirmation.subject_hash
            || intent.route != confirmation.selected_route
            || intent.output_ids["discovery_session_id"].as_str() != Some(authority.id.as_str())
            || intent_authority != Some(&serde_json::to_value(authority).map_err(DbError::from)?)
            || authority.origin_change_intake_id != confirmation.session_id.as_str()
        {
            return Err(DbError::ChangeIntakeConflict.into());
        }

        let policy = bundled_policy()?.reference();
        let presentation = bundled_presentation(&policy.policy_id, &policy.version, "zh-CN")?
            .ok_or(DbError::StaleDiscoveryPolicy)?
            .reference;
        if authority.policy != policy || authority.presentation != presentation {
            return Err(DbError::StaleDiscoveryPolicy.into());
        }
        let project_id = ProjectId::new(&authority.project_id);
        let policy_acknowledgement = PolicyAcknowledgementRepository::new(self.db.clone())
            .find(&project_id, &policy)?
            .ok_or(DbError::PolicyNotAcknowledged)?;
        let presentation_acknowledgement =
            PolicyPresentationAcknowledgementRepository::new(self.db.clone())
                .find(&project_id, &presentation)?
                .ok_or(DbError::PolicyPresentationNotAcknowledged)?;
        if policy_acknowledgement.id.as_str() != authority.acknowledgement_id
            || presentation_acknowledgement.id.as_str() != authority.presentation_acknowledgement_id
        {
            return Err(DbError::ContextMismatch.into());
        }

        let demand_id = DemandId::new(&authority.demand_id);
        let project = self
            .demands
            .project_for_demand(&demand_id)?
            .ok_or(DbError::NotFound)?;
        if project.id != project_id {
            return Err(DbError::ContextMismatch.into());
        }
        let parent = self
            .snapshots
            .find(&SourceOfTruthSnapshotId::new(&authority.parent_snapshot_id))?
            .ok_or(DbError::NotFound)?;
        if parent.demand_id != demand_id
            || parent.status != SourceOfTruthStatus::Current
            || !verify_snapshot(&project.root_path, &parent)?
            || !current_projection_matches(&project.root_path, &parent)?
        {
            return Err(DbError::ContextMismatch.into());
        }

        let available = self.db.with_connection(|connection| {
            let active_discovery = connection.query_row(
                "SELECT EXISTS(
                   SELECT 1 FROM discovery_sessions
                   WHERE demand_id = ?1
                     AND status NOT IN ('completed', 'cancelled', 'policy_violation')
                 )",
                [authority.demand_id.as_str()],
                |row| row.get::<_, bool>(0),
            )?;
            let active_run = connection.query_row(
                "SELECT EXISTS(
                   SELECT 1 FROM runs r
                   JOIN internal_tasks task ON task.id = r.task_id
                   WHERE task.demand_id = ?1
                     AND r.status IN ('queued', 'preparing', 'running', 'verifying', 'reviewing')
                 )",
                [authority.demand_id.as_str()],
                |row| row.get::<_, bool>(0),
            )?;
            Ok(!active_discovery && !active_run)
        })?;
        if !available {
            return Err(DbError::ActiveDiscoveryExists.into());
        }
        Ok(())
    }

    pub fn find_session(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<DiscoverySession, DiscoveryServiceError> {
        let session = self
            .sessions
            .find(session_id)?
            .ok_or(DiscoveryServiceError::Database(DbError::NotFound))?;
        self.ensure_change_intake_origin_current(session_id)?;
        Ok(session)
    }

    pub fn find_latest_session_for_demand(
        &self,
        demand_id: &DemandId,
    ) -> Result<DiscoverySession, DiscoveryServiceError> {
        self.sessions
            .find_latest_for_demand(demand_id)?
            .ok_or(DiscoveryServiceError::Database(DbError::NotFound))
    }

    pub fn domain_states(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<Vec<DiscoveryDomainState>, DiscoveryServiceError> {
        Ok(self.sessions.domain_states(session_id)?)
    }

    pub fn readiness_gates(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<Vec<DiscoveryReadinessGateState>, DiscoveryServiceError> {
        Ok(self.sessions.readiness_gates(session_id)?)
    }

    pub fn record_readiness_gate(
        &self,
        session_id: &DiscoverySessionId,
        gate: DiscoveryReadinessGate,
        evidence_summary: &str,
    ) -> Result<(), DiscoveryServiceError> {
        let session = self.find_session(session_id)?;
        if !is_discovery_edit_stage(session.status) {
            return Err(DbError::InvalidDiscoveryTransition.into());
        }
        if evidence_summary.trim().is_empty() {
            return Err(DbError::DiscoveryGateNotSatisfied.into());
        }
        self.sessions
            .record_readiness_gate(session_id, gate, evidence_summary)?;
        self.sync_readiness_projection(&session)?;
        Ok(())
    }

    pub fn resolve_domain(
        &self,
        session_id: &DiscoverySessionId,
        domain: DiscoveryDomain,
        resolution: DiscoveryDomainResolution,
    ) -> Result<(), DiscoveryServiceError> {
        let session = self.find_session(session_id)?;
        if !is_discovery_edit_stage(session.status) {
            return Err(DbError::InvalidDiscoveryTransition.into());
        }
        let reason_is_present = resolution
            .reason
            .as_deref()
            .is_some_and(|reason| !reason.trim().is_empty());
        if matches!(
            resolution.status,
            DiscoveryDomainStatus::NotApplicableWithReason
                | DiscoveryDomainStatus::BlockedForUserDecision
        ) && !reason_is_present
        {
            return Err(DbError::InvalidDomainResolution.into());
        }
        if resolution.status == DiscoveryDomainStatus::Unresolved {
            return Err(DbError::InvalidDomainResolution.into());
        }

        self.sessions
            .resolve_domain(&session, domain, &resolution)?;
        self.sync_readiness_projection(&session)?;
        if resolution.status == DiscoveryDomainStatus::BlockedForUserDecision {
            self.sync_decisions_projection(&session)?;
        }
        Ok(())
    }

    pub fn record_user_confirmation(
        &self,
        session_id: &DiscoverySessionId,
        checkpoint: DiscoveryCheckpoint,
        subject: ConfirmationSubject,
    ) -> Result<ConfirmationRecord, DiscoveryServiceError> {
        let session = self.find_session(session_id)?;
        if session.status.is_terminal()
            || subject.subject_type.trim().is_empty()
            || subject.subject_id.trim().is_empty()
            || subject.subject_hash.trim().is_empty()
            || checkpoint == DiscoveryCheckpoint::PolicyAcknowledgement
        {
            return Err(DbError::DiscoveryGateNotSatisfied.into());
        }
        let checkpoint_is_in_stage = match checkpoint {
            DiscoveryCheckpoint::PolicyAcknowledgement => false,
            DiscoveryCheckpoint::ScopeConfirmation | DiscoveryCheckpoint::DesignConfirmation => {
                session.status == DiscoverySessionStatus::ReviewReady
            }
            DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation => {
                session.status == DiscoverySessionStatus::AwaitingFreezeConfirmation
            }
            DiscoveryCheckpoint::DeliveryPlanConfirmation => {
                session.status == DiscoverySessionStatus::AwaitingPlanConfirmation
            }
        };
        if !checkpoint_is_in_stage {
            return Err(DbError::DiscoveryGateNotSatisfied.into());
        }
        let expected = self.confirmation_subject(session_id, checkpoint)?;
        if subject != expected {
            return Err(DbError::DiscoveryGateNotSatisfied.into());
        }
        Ok(self
            .sessions
            .record_confirmation(&session, checkpoint, &subject)?)
    }

    pub fn has_confirmation(
        &self,
        session_id: &DiscoverySessionId,
        checkpoint: DiscoveryCheckpoint,
    ) -> Result<bool, DiscoveryServiceError> {
        Ok(self.sessions.has_confirmation(session_id, checkpoint)?)
    }

    pub fn has_current_confirmation(
        &self,
        session_id: &DiscoverySessionId,
        checkpoint: DiscoveryCheckpoint,
    ) -> Result<bool, DiscoveryServiceError> {
        if checkpoint == DiscoveryCheckpoint::PolicyAcknowledgement {
            return self.has_confirmation(session_id, checkpoint);
        }
        let Some(actual) = self.sessions.find_confirmation(session_id, checkpoint)? else {
            return Ok(false);
        };
        let session = self.find_session(session_id)?;
        let subject_can_still_change = match checkpoint {
            DiscoveryCheckpoint::PolicyAcknowledgement => false,
            DiscoveryCheckpoint::ScopeConfirmation | DiscoveryCheckpoint::DesignConfirmation => {
                session.status == DiscoverySessionStatus::ReviewReady
            }
            DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation => {
                session.status == DiscoverySessionStatus::AwaitingFreezeConfirmation
            }
            DiscoveryCheckpoint::DeliveryPlanConfirmation => {
                session.status == DiscoverySessionStatus::AwaitingPlanConfirmation
            }
        };
        if !subject_can_still_change {
            return Ok(true);
        }
        let expected = self.confirmation_subject(session_id, checkpoint)?;
        Ok(actual.subject_type == expected.subject_type
            && actual.subject_id == expected.subject_id
            && actual.subject_hash == expected.subject_hash)
    }

    pub fn confirmation_count(
        &self,
        session_id: &DiscoverySessionId,
        checkpoint: DiscoveryCheckpoint,
    ) -> Result<i64, DiscoveryServiceError> {
        Ok(self.sessions.confirmation_count(session_id, checkpoint)?)
    }

    pub fn confirmation_subject(
        &self,
        session_id: &DiscoverySessionId,
        checkpoint: DiscoveryCheckpoint,
    ) -> Result<ConfirmationSubject, DiscoveryServiceError> {
        let session = self.find_session(session_id)?;
        let project = self
            .demands
            .project_for_demand(&session.demand_id)?
            .ok_or(DiscoveryServiceError::Database(DbError::NotFound))?;
        let layout = AiDevLayout::new(&project.root_path);

        match checkpoint {
            DiscoveryCheckpoint::PolicyAcknowledgement => {
                Err(DbError::DiscoveryGateNotSatisfied.into())
            }
            DiscoveryCheckpoint::ScopeConfirmation => {
                let demand_dir = if self.sessions.is_change_intake_origin(session_id)? {
                    layout.change_discovery_dir(session.demand_id.as_str(), session.id.as_str())
                } else {
                    layout.demand_dir(session.demand_id.as_str())
                };
                let paths = [
                    demand_dir.join("demand.md"),
                    demand_dir.join("source-of-truth-draft/PRD.md"),
                ];
                Ok(ConfirmationSubject::new(
                    "scope_review",
                    session.demand_id.as_str(),
                    content_set_hash(&project.root_path, &paths)?,
                ))
            }
            DiscoveryCheckpoint::DesignConfirmation => {
                let draft_dir = if self.sessions.is_change_intake_origin(session_id)? {
                    layout.change_discovery_source_of_truth_draft_dir(
                        session.demand_id.as_str(),
                        session.id.as_str(),
                    )
                } else {
                    layout.demand_source_of_truth_draft_dir(session.demand_id.as_str())
                };
                let paths = SOURCE_OF_TRUTH_FILES
                    .iter()
                    .map(|file_name| draft_dir.join(file_name))
                    .collect::<Vec<_>>();
                Ok(ConfirmationSubject::new(
                    "design_review",
                    session.demand_id.as_str(),
                    content_set_hash(&project.root_path, &paths)?,
                ))
            }
            DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation => Ok(ConfirmationSubject::new(
                "source_of_truth_draft",
                session.demand_id.as_str(),
                self.draft_content_hash(session_id)?,
            )),
            DiscoveryCheckpoint::DeliveryPlanConfirmation => {
                let plan = self.delivery_plans.find_for_session(session_id)?.ok_or(
                    DiscoveryServiceError::Database(DbError::DiscoveryGateNotSatisfied),
                )?;
                Ok(ConfirmationSubject::new(
                    "delivery_plan",
                    plan.id.as_str(),
                    plan.content_hash,
                ))
            }
        }
    }

    pub fn transition(
        &self,
        session_id: &DiscoverySessionId,
        next: DiscoverySessionStatus,
    ) -> Result<(), DiscoveryServiceError> {
        let session = self.find_session(session_id)?;
        if matches!(
            next,
            DiscoverySessionStatus::Frozen | DiscoverySessionStatus::Completed
        ) {
            return Err(DbError::InvalidDiscoveryTransition.into());
        }
        if !is_allowed_transition(&session, next) {
            return Err(DbError::InvalidDiscoveryTransition.into());
        }

        match next {
            DiscoverySessionStatus::ReviewReady => {
                if !self.sessions.all_domains_ready(session_id)?
                    || !self.sessions.all_readiness_gates_pass(session_id)?
                {
                    return Err(DbError::DiscoveryGateNotSatisfied.into());
                }
                if !self.validate_artifacts(session_id)?.valid {
                    return Err(DbError::DiscoveryGateNotSatisfied.into());
                }
            }
            DiscoverySessionStatus::AwaitingFreezeConfirmation => {
                self.require_current_confirmations(
                    session_id,
                    &[
                        DiscoveryCheckpoint::ScopeConfirmation,
                        DiscoveryCheckpoint::DesignConfirmation,
                    ],
                )?;
            }
            DiscoverySessionStatus::Frozen => {
                self.require_confirmations(
                    session_id,
                    &[DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation],
                )?;
            }
            DiscoverySessionStatus::Completed => {
                unreachable!("completed is handled by complete_discovery")
            }
            DiscoverySessionStatus::AwaitingPlanConfirmation => {
                if self.delivery_plans.find_for_session(session_id)?.is_none() {
                    return Err(DbError::DiscoveryGateNotSatisfied.into());
                }
            }
            _ => {}
        }

        let resume_status = if matches!(
            next,
            DiscoverySessionStatus::Paused | DiscoverySessionStatus::Blocked
        ) {
            Some(session.status)
        } else {
            None
        };
        self.sessions.set_status(session_id, next, resume_status)?;
        let demand_status = match next {
            DiscoverySessionStatus::ReviewReady => Some(DemandStatus::ReviewReady),
            DiscoverySessionStatus::Frozen => Some(DemandStatus::Frozen),
            DiscoverySessionStatus::Completed => Some(DemandStatus::Planned),
            DiscoverySessionStatus::Cancelled => Some(DemandStatus::Cancelled),
            _ => None,
        };
        if let Some(status) = demand_status {
            self.demands.set_status(&session.demand_id, status)?;
        }
        Ok(())
    }

    pub fn record_interaction(
        &self,
        session_id: &DiscoverySessionId,
        input: DiscoveryInteractionInput,
    ) -> Result<(), DiscoveryServiceError> {
        let session = self.find_session(session_id)?;
        if !matches!(
            session.status,
            DiscoverySessionStatus::Clarifying
                | DiscoverySessionStatus::Drafting
                | DiscoverySessionStatus::ReviewReady
        ) {
            return Err(DbError::InvalidDiscoveryTransition.into());
        }
        let limits = bundled_rules()?.limits;
        self.sessions.record_interaction(
            &session,
            &input,
            limits.max_focused_attempts_per_critical_domain,
            limits.max_consecutive_no_progress_interactions,
        )?;
        self.sync_discovery_projection(&session)?;
        let updated = self.find_session(session_id)?;
        self.sync_readiness_projection(&updated)?;
        if updated.status == DiscoverySessionStatus::Blocked {
            self.sync_decisions_projection(&updated)?;
        }
        Ok(())
    }

    pub fn authorize_operation(
        &self,
        session_id: &DiscoverySessionId,
        operation: &str,
    ) -> Result<(), DiscoveryServiceError> {
        let session = self.find_session(session_id)?;
        let rules = bundled_rules()?;
        if rules
            .allowed_operations
            .iter()
            .any(|allowed| allowed == operation)
            && !rules
                .forbidden_operations
                .iter()
                .any(|forbidden| forbidden == operation)
        {
            return Ok(());
        }

        self.sessions.record_policy_violation(&session, operation)?;
        Err(DbError::DiscoveryPolicyViolation.into())
    }

    pub fn open_decision_count(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<i64, DiscoveryServiceError> {
        Ok(self.sessions.open_decision_count(session_id)?)
    }

    pub fn resolved_decision_count(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<i64, DiscoveryServiceError> {
        Ok(self.sessions.resolved_decision_count(session_id)?)
    }

    pub fn resolve_blocker(
        &self,
        session_id: &DiscoverySessionId,
        domain_resolution: Option<(DiscoveryDomain, DiscoveryDomainResolution)>,
        resolution: &str,
    ) -> Result<(), DiscoveryServiceError> {
        let session = self.find_session(session_id)?;
        if session.status != DiscoverySessionStatus::Blocked || resolution.trim().is_empty() {
            return Err(DbError::InvalidDiscoveryTransition.into());
        }
        if let Some((_, ref domain_resolution)) = domain_resolution {
            let has_valid_reason = domain_resolution
                .reason
                .as_deref()
                .is_some_and(|reason| !reason.trim().is_empty());
            if domain_resolution.status == DiscoveryDomainStatus::Unresolved
                || (matches!(
                    domain_resolution.status,
                    DiscoveryDomainStatus::NotApplicableWithReason
                        | DiscoveryDomainStatus::BlockedForUserDecision
                ) && !has_valid_reason)
            {
                return Err(DbError::InvalidDomainResolution.into());
            }
        }
        self.sessions
            .resolve_blocker(&session, domain_resolution, resolution)?;
        self.sync_readiness_projection(&session)?;
        self.sync_decisions_projection(&session)?;
        Ok(())
    }

    pub fn find_demand(&self, demand_id: &DemandId) -> Result<Demand, DiscoveryServiceError> {
        self.demands
            .find(demand_id)?
            .ok_or(DiscoveryServiceError::Database(DbError::NotFound))
    }

    pub fn validate_artifacts(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<ArtifactValidation, DiscoveryServiceError> {
        let session = self.find_session(session_id)?;
        let project = self
            .demands
            .project_for_demand(&session.demand_id)?
            .ok_or(DiscoveryServiceError::Database(DbError::NotFound))?;
        Ok(if self.sessions.is_change_intake_origin(session_id)? {
            validate_change_discovery_artifacts(
                &project.root_path,
                session.demand_id.as_str(),
                session.id.as_str(),
            )?
        } else {
            validate_discovery_artifacts(&project.root_path, session.demand_id.as_str())?
        })
    }

    pub fn draft_content_hash(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<String, DiscoveryServiceError> {
        let session = self.find_session(session_id)?;
        let project = self
            .demands
            .project_for_demand(&session.demand_id)?
            .ok_or(DiscoveryServiceError::Database(DbError::NotFound))?;
        Ok(if self.sessions.is_change_intake_origin(session_id)? {
            change_discovery_draft_content_hash(
                &project.root_path,
                &session.demand_id,
                &session.id,
            )?
        } else {
            draft_content_hash(&project.root_path, &session.demand_id)?
        })
    }

    pub fn freeze_source_of_truth(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<SourceOfTruthSnapshot, DiscoveryServiceError> {
        let session = self.find_session(session_id)?;
        if session.status != DiscoverySessionStatus::AwaitingFreezeConfirmation {
            return Err(DbError::InvalidDiscoveryTransition.into());
        }
        let confirmation = self
            .sessions
            .find_confirmation(
                session_id,
                DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
            )?
            .ok_or(DiscoveryServiceError::Database(
                DbError::DiscoveryGateNotSatisfied,
            ))?;
        if confirmation.subject_type != "source_of_truth_draft"
            || confirmation.subject_id != session.demand_id.as_str()
        {
            return Err(DbError::DiscoveryGateNotSatisfied.into());
        }

        let project = self
            .demands
            .project_for_demand(&session.demand_id)?
            .ok_or(DiscoveryServiceError::Database(DbError::NotFound))?;
        let policy = PolicyReference {
            policy_id: session.policy_id.clone(),
            version: session.policy_version.clone(),
            content_hash: session.policy_hash.clone(),
        };
        let snapshot_id = SourceOfTruthSnapshotId::generate();
        let parent_snapshot = self.snapshots.find_current_for_demand(&session.demand_id)?;
        let request = FreezeSnapshotRequest {
            project_id: &session.project_id,
            demand_id: &session.demand_id,
            snapshot_id: &snapshot_id,
            parent_snapshot_id: parent_snapshot.as_ref().map(|snapshot| &snapshot.id),
            discovery_session_id: &session.id,
            policy: &policy,
            confirmation_id: confirmation.id.as_str(),
            expected_content_hash: Some(&confirmation.subject_hash),
        };
        let frozen = if self.sessions.is_change_intake_origin(session_id)? {
            freeze_change_discovery_snapshot(&project.root_path, request)
        } else {
            freeze_snapshot(&project.root_path, request)
        }
        .map_err(|error| match error {
            SnapshotError::ContentHashMismatch => {
                DiscoveryServiceError::Database(DbError::DiscoveryGateNotSatisfied)
            }
            other => DiscoveryServiceError::Snapshot(other),
        })?;
        let snapshot = self
            .snapshots
            .persist_frozen_current(&frozen, &confirmation.id)?;
        project_current_snapshot(&project.root_path, &snapshot)?;
        self.sessions
            .set_status(session_id, DiscoverySessionStatus::Frozen, None)?;
        self.demands
            .set_status(&session.demand_id, DemandStatus::Frozen)?;
        Ok(snapshot)
    }

    pub fn current_snapshot(
        &self,
        demand_id: &DemandId,
    ) -> Result<Option<SourceOfTruthSnapshot>, DiscoveryServiceError> {
        Ok(self.snapshots.find_current_for_demand(demand_id)?)
    }

    pub fn current_projection_matches(
        &self,
        demand_id: &DemandId,
    ) -> Result<bool, DiscoveryServiceError> {
        let snapshot = self
            .snapshots
            .find_current_for_demand(demand_id)?
            .ok_or(DiscoveryServiceError::Database(DbError::NotFound))?;
        let project = self
            .demands
            .project_for_demand(demand_id)?
            .ok_or(DiscoveryServiceError::Database(DbError::NotFound))?;
        Ok(current_projection_matches(&project.root_path, &snapshot)?)
    }

    pub fn create_delivery_plan(
        &self,
        session_id: &DiscoverySessionId,
        draft: NewDeliveryPlan,
    ) -> Result<DeliveryPlan, DiscoveryServiceError> {
        let session = self.find_session(session_id)?;
        if session.status != DiscoverySessionStatus::PlanningTasks || !draft.is_testable() {
            return Err(DbError::DiscoveryGateNotSatisfied.into());
        }
        let snapshot = self
            .snapshots
            .find_current_for_demand(&session.demand_id)?
            .filter(|snapshot| snapshot.discovery_session_id.as_ref() == Some(session_id))
            .ok_or(DiscoveryServiceError::Database(
                DbError::DiscoveryGateNotSatisfied,
            ))?;
        Ok(self.delivery_plans.create(&session, &snapshot, &draft)?)
    }

    pub fn generate_task_contract_drafts(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<DeliveryPlan, DiscoveryServiceError> {
        let session = self.find_session(session_id)?;
        if session.status != DiscoverySessionStatus::AwaitingPlanConfirmation {
            return Err(DbError::InvalidDiscoveryTransition.into());
        }
        let confirmation = self
            .sessions
            .find_confirmation(session_id, DiscoveryCheckpoint::DeliveryPlanConfirmation)?
            .ok_or(DiscoveryServiceError::Database(
                DbError::DiscoveryGateNotSatisfied,
            ))?;
        let plan = self.delivery_plans.find_for_session(session_id)?.ok_or(
            DiscoveryServiceError::Database(DbError::DiscoveryGateNotSatisfied),
        )?;
        if confirmation.subject_type != "delivery_plan"
            || confirmation.subject_id != plan.id.as_str()
        {
            return Err(DbError::DiscoveryGateNotSatisfied.into());
        }
        let project = self
            .demands
            .project_for_demand(&session.demand_id)?
            .ok_or(DiscoveryServiceError::Database(DbError::NotFound))?;
        let verification_commands = infer_verification_commands(&project.root_path);
        if verification_commands.is_empty() {
            return Err(DbError::DiscoveryGateNotSatisfied.into());
        }
        let plan = self.delivery_plans.generate_contracts(
            &session,
            &confirmation.subject_hash,
            &verification_commands,
        )?;
        let bundles = self.delivery_plans.execution_artifacts(session_id)?;
        write_execution_artifacts(&project.root_path, &bundles)?;
        Ok(plan)
    }

    pub fn record_discovery_evidence(
        &self,
        session_id: &DiscoverySessionId,
        kind: &str,
        summary: &str,
        metadata: serde_json::Value,
    ) -> Result<(), DiscoveryServiceError> {
        let session = self.find_session(session_id)?;
        if session.status.is_terminal() || kind.trim().is_empty() || summary.trim().is_empty() {
            return Err(DbError::DiscoveryGateNotSatisfied.into());
        }
        self.sessions
            .record_evidence(session_id, kind, summary, &metadata)?;
        Ok(())
    }

    pub fn complete_discovery(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<(), DiscoveryServiceError> {
        let session = self.find_session(session_id)?;
        if session.status != DiscoverySessionStatus::AwaitingPlanConfirmation
            || !self.sessions.all_domains_ready(session_id)?
            || !self.sessions.all_readiness_gates_pass(session_id)?
            || !self.validate_artifacts(session_id)?.valid
            || !self.execution_artifacts_match(session_id)?
            || self
                .sessions
                .evidence_count_by_kind(session_id, Some("final_discovery_report"))?
                == 0
        {
            return Err(DbError::DiscoveryGateNotSatisfied.into());
        }
        self.require_confirmations(
            session_id,
            &[
                DiscoveryCheckpoint::PolicyAcknowledgement,
                DiscoveryCheckpoint::ScopeConfirmation,
                DiscoveryCheckpoint::DesignConfirmation,
                DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
                DiscoveryCheckpoint::DeliveryPlanConfirmation,
            ],
        )?;
        let plan = self.delivery_plans.find_for_session(session_id)?.ok_or(
            DiscoveryServiceError::Database(DbError::DiscoveryGateNotSatisfied),
        )?;
        let snapshot = self
            .snapshots
            .find_current_for_demand(&session.demand_id)?
            .filter(|snapshot| snapshot.id == plan.source_snapshot_id)
            .ok_or(DiscoveryServiceError::Database(
                DbError::DiscoveryGateNotSatisfied,
            ))?;
        let project = self
            .demands
            .project_for_demand(&session.demand_id)?
            .ok_or(DiscoveryServiceError::Database(DbError::NotFound))?;
        if !verify_snapshot(&project.root_path, &snapshot)?
            || !current_projection_matches(&project.root_path, &snapshot)?
        {
            return Err(DbError::DiscoveryGateNotSatisfied.into());
        }
        let confirmation = self
            .sessions
            .find_confirmation(session_id, DiscoveryCheckpoint::DeliveryPlanConfirmation)?
            .ok_or(DiscoveryServiceError::Database(
                DbError::DiscoveryGateNotSatisfied,
            ))?;
        if confirmation.subject_type != "delivery_plan"
            || confirmation.subject_id != plan.id.as_str()
            || !self
                .delivery_plans
                .binding_is_current(session_id, &confirmation.subject_hash)?
        {
            return Err(DbError::DiscoveryGateNotSatisfied.into());
        }

        self.sessions
            .set_status(session_id, DiscoverySessionStatus::Completed, None)?;
        self.demands
            .set_status(&session.demand_id, DemandStatus::Planned)?;
        Ok(())
    }

    pub fn plan_task_count(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<i64, DiscoveryServiceError> {
        Ok(self.delivery_plans.task_count(session_id)?)
    }

    pub fn plan_draft_contract_count(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<i64, DiscoveryServiceError> {
        Ok(self.delivery_plans.draft_contract_count(session_id)?)
    }

    pub fn execution_artifacts_match(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<bool, DiscoveryServiceError> {
        let session = self.find_session(session_id)?;
        let project = self
            .demands
            .project_for_demand(&session.demand_id)?
            .ok_or(DiscoveryServiceError::Database(DbError::NotFound))?;
        let bundles = self.delivery_plans.execution_artifacts(session_id)?;
        Ok(execution_artifacts_match(&project.root_path, &bundles)?)
    }

    fn require_confirmations(
        &self,
        session_id: &DiscoverySessionId,
        checkpoints: &[DiscoveryCheckpoint],
    ) -> Result<(), DiscoveryServiceError> {
        for checkpoint in checkpoints {
            if !self.sessions.has_confirmation(session_id, *checkpoint)? {
                return Err(DbError::DiscoveryGateNotSatisfied.into());
            }
        }
        Ok(())
    }

    fn require_current_confirmations(
        &self,
        session_id: &DiscoverySessionId,
        checkpoints: &[DiscoveryCheckpoint],
    ) -> Result<(), DiscoveryServiceError> {
        for checkpoint in checkpoints {
            let expected = self.confirmation_subject(session_id, *checkpoint)?;
            let actual = self
                .sessions
                .find_confirmation(session_id, *checkpoint)?
                .ok_or(DiscoveryServiceError::Database(
                    DbError::DiscoveryGateNotSatisfied,
                ))?;
            if actual.subject_type != expected.subject_type
                || actual.subject_id != expected.subject_id
                || actual.subject_hash != expected.subject_hash
            {
                return Err(DbError::DiscoveryGateNotSatisfied.into());
            }
        }
        Ok(())
    }

    fn sync_discovery_projection(
        &self,
        session: &DiscoverySession,
    ) -> Result<(), DiscoveryServiceError> {
        let project = self
            .demands
            .project_for_demand(&session.demand_id)?
            .ok_or(DiscoveryServiceError::Database(DbError::NotFound))?;
        let interactions = self.sessions.interactions(&session.id)?;
        if self.sessions.is_change_intake_origin(&session.id)? {
            write_change_discovery_projection(
                &project.root_path,
                session.demand_id.as_str(),
                session.id.as_str(),
                &interactions,
            )?;
        } else {
            write_discovery_projection(
                &project.root_path,
                session.demand_id.as_str(),
                &interactions,
            )?;
        }
        Ok(())
    }

    fn ensure_change_intake_origin_current(
        &self,
        session_id: &DiscoverySessionId,
    ) -> Result<(), DiscoveryServiceError> {
        let Some(intake_id) = self.sessions.origin_change_intake_id(session_id)? else {
            return Ok(());
        };
        if ChangeIntakeMaterializer::new(self.db.clone())
            .committed_record_is_current(&intake_id)
            .map_err(|_| DbError::DiscoveryGateNotSatisfied)?
        {
            Ok(())
        } else {
            Err(DbError::DiscoveryGateNotSatisfied.into())
        }
    }

    fn sync_readiness_projection(
        &self,
        session: &DiscoverySession,
    ) -> Result<(), DiscoveryServiceError> {
        let project = self
            .demands
            .project_for_demand(&session.demand_id)?
            .ok_or(DiscoveryServiceError::Database(DbError::NotFound))?;
        let domains = self.sessions.domain_states(&session.id)?;
        let gates = self.sessions.readiness_gates(&session.id)?;
        if self.sessions.is_change_intake_origin(&session.id)? {
            write_change_readiness_projection(
                &project.root_path,
                session.demand_id.as_str(),
                session.id.as_str(),
                &domains,
                &gates,
            )?;
        } else {
            write_readiness_projection(
                &project.root_path,
                session.demand_id.as_str(),
                &domains,
                &gates,
            )?;
        }
        Ok(())
    }

    fn sync_decisions_projection(
        &self,
        session: &DiscoverySession,
    ) -> Result<(), DiscoveryServiceError> {
        let project = self
            .demands
            .project_for_demand(&session.demand_id)?
            .ok_or(DiscoveryServiceError::Database(DbError::NotFound))?;
        let decisions = self.sessions.decisions(&session.id)?;
        if self.sessions.is_change_intake_origin(&session.id)? {
            write_change_decisions_projection(
                &project.root_path,
                session.demand_id.as_str(),
                session.id.as_str(),
                &decisions,
            )?;
        } else {
            write_decisions_projection(&project.root_path, session.demand_id.as_str(), &decisions)?;
        }
        Ok(())
    }
}

fn is_allowed_transition(session: &DiscoverySession, next: DiscoverySessionStatus) -> bool {
    use DiscoverySessionStatus as Status;

    if next == Status::Cancelled && !session.status.is_terminal() {
        return true;
    }
    if next == Status::Paused && !session.status.is_terminal() && session.status != Status::Paused {
        return true;
    }
    if session.status == Status::Paused && session.resume_status == Some(next) {
        return true;
    }

    matches!(
        (session.status, next),
        (Status::Created, Status::Clarifying)
            | (Status::Clarifying, Status::Drafting)
            | (Status::Drafting, Status::ReviewReady)
            | (Status::ReviewReady, Status::AwaitingFreezeConfirmation)
            | (Status::AwaitingFreezeConfirmation, Status::Frozen)
            | (Status::Frozen, Status::PlanningTasks)
            | (Status::PlanningTasks, Status::AwaitingPlanConfirmation)
            | (Status::AwaitingPlanConfirmation, Status::Completed)
            | (Status::Clarifying, Status::Blocked)
            | (Status::Drafting, Status::Blocked)
            | (Status::ReviewReady, Status::Blocked)
    )
}

fn is_discovery_edit_stage(status: DiscoverySessionStatus) -> bool {
    matches!(
        status,
        DiscoverySessionStatus::Clarifying
            | DiscoverySessionStatus::Drafting
            | DiscoverySessionStatus::ReviewReady
    )
}

#[derive(Debug, thiserror::Error)]
pub enum DiscoveryServiceError {
    #[error(transparent)]
    Database(#[from] DbError),
    #[error(transparent)]
    Policy(#[from] PolicyLoadError),
    #[error(transparent)]
    Presentation(#[from] PresentationLoadError),
    #[error(transparent)]
    FileSystem(#[from] std::io::Error),
    #[error(transparent)]
    Snapshot(#[from] SnapshotError),
    #[error(transparent)]
    PathAccess(#[from] crate::ai_dev_fs::path_security::PathAccessError),
}

impl DiscoveryServiceError {
    pub fn is_invalid_discovery_transition(&self) -> bool {
        matches!(self, Self::Database(error) if error.is_invalid_discovery_transition())
    }

    pub fn is_discovery_gate_not_satisfied(&self) -> bool {
        matches!(self, Self::Database(error) if error.is_discovery_gate_not_satisfied())
    }

    pub fn is_invalid_domain_resolution(&self) -> bool {
        matches!(self, Self::Database(error) if error.is_invalid_domain_resolution())
    }

    pub fn is_discovery_policy_violation(&self) -> bool {
        matches!(self, Self::Database(error) if error.is_discovery_policy_violation())
    }

    pub fn is_stale_discovery_policy(&self) -> bool {
        matches!(self, Self::Database(error) if error.is_stale_discovery_policy())
    }

    pub fn is_active_discovery_exists(&self) -> bool {
        matches!(self, Self::Database(error) if error.is_active_discovery_exists())
    }
}
