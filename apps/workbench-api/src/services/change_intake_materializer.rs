use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::ai_dev_fs::change_intake::{
    install_record_noclobber, render_record, ChangeIntakeRecordProjection,
};
use crate::ai_dev_fs::execution_context::{
    rendered_confirmed_contract_file, rendered_draft_execution_files,
};
use crate::ai_dev_fs::file_transaction::{read, remove};
use crate::change_intake_authority::{authority_digest, committed_authority_digest};
use crate::db::repositories::{
    ChangeIntakeRepository, CompletedMaterializationExpected,
    CompletedMaterializationReconciliation, MalformedMaterializationReconciliation,
    MaterializationCommitExpected, MaterializationRecoveryCandidate,
};
use crate::db::{Database, DbError};
use crate::domain::change_intake::{
    ChangeIntakeConfirmation, ChangeIntakeProposal, ChangeIntakeRecord, ChangeIntakeSession,
    ChangeIntakeStatus, ImplementationCorrectionBlueprint, MaterializationIntent,
    MaterializationIntentStatus, NewChangeIntakeRecord, NewMaterializationIntent,
    ReplacementAuthority, ReplacementContractAuthority, ReplacementPlanAuthority,
    ReplacementStoryAuthority, ReplacementTaskAuthority,
};
use crate::domain::discovery::ExecutionArtifactBundle;
use crate::domain::ids::{
    ChangeIntakeConfirmationId, ChangeIntakeMaterializationIntentId, ChangeIntakeRecordId,
    ChangeIntakeSessionId, LoopContractId, SourceOfTruthSnapshotId, TaskId,
};
use crate::domain::loop_contract::TaskLoopContractTerms;
use crate::domain::policy::PolicyPresentationReference;
use crate::services::change_intake_service::{
    canonical_confirmation_subject_hash, canonical_proposal_hash, ChangeIntakeService,
    ChangeIntakeServiceError,
};
use crate::verification::runner::VerificationCommand;

const LEASE_SECONDS: i64 = 30;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChangeIntakeRecoveryReport {
    pub in_progress: usize,
    pub committed: usize,
    pub failed: usize,
    pub integrity_issues: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MaterializationOutcome {
    Completed,
    InProgress,
}

#[derive(Debug, thiserror::Error)]
pub enum ChangeIntakeMaterializerError {
    #[error("未找到变更受理记录")]
    NotFound,
    #[error("物化请求与不可变路线确认冲突")]
    Conflict,
    #[error("物化完整性校验失败：{0}")]
    Integrity(String),
    #[error("当前状态不允许重试物化")]
    RetryNotAllowed,
    #[error(transparent)]
    Database(#[from] DbError),
    #[error(transparent)]
    Serialization(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct PersistedExpectedState {
    record: PersistedRecord,
    output_refs: Value,
    replacement: Option<ReplacementAuthority>,
    authority_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct PersistedRecord {
    id: String,
    session_id: String,
    project_id: String,
    demand_id: String,
    acceptance_id: String,
    confirmation_id: String,
    selected_route: String,
    current_delivery_disposition: Option<String>,
    proposal_hash: String,
    context_hash: String,
    presentation: PolicyPresentationReference,
    presentation_acknowledgement_id: String,
    record_path: String,
    record_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct PersistedProjection {
    files: Vec<PersistedFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct PersistedFile {
    path: String,
    bytes: String,
    sha256: String,
}

#[derive(Debug, Clone, PartialEq)]
struct AuthoritativeIntent {
    id: ChangeIntakeMaterializationIntentId,
    confirmation: ChangeIntakeConfirmation,
    confirmation_id: ChangeIntakeConfirmationId,
    subject_hash: String,
    route: crate::domain::change_intake::ChangeRoute,
    expected_state: Value,
    output_ids: Value,
    projection: Value,
    owned_paths: Vec<String>,
    record: NewChangeIntakeRecord,
    replacement: Option<ReplacementAuthority>,
}

#[derive(Clone)]
pub struct ChangeIntakeMaterializer {
    db: Database,
    hooks: Arc<dyn ChangeIntakeMaterializationHooks>,
}

pub trait ChangeIntakeMaterializationHooks: Send + Sync {
    fn before_lease_claim(&self, _intent: &MaterializationIntent) {}
    fn after_lease_claimed(&self, _intent: &MaterializationIntent) {}
    fn after_projection_audit(&self, _intent: &MaterializationIntent) {}
    fn before_completed_seal(&self, _intent: &MaterializationIntent) {}
}

struct NoopMaterializationHooks;

impl ChangeIntakeMaterializationHooks for NoopMaterializationHooks {}

impl ChangeIntakeMaterializer {
    pub fn new(db: Database) -> Self {
        Self {
            db,
            hooks: Arc::new(NoopMaterializationHooks),
        }
    }

    pub fn with_hooks(db: Database, hooks: Arc<dyn ChangeIntakeMaterializationHooks>) -> Self {
        Self { db, hooks }
    }

    pub fn prepare(
        &self,
        session_id: &ChangeIntakeSessionId,
    ) -> Result<MaterializationIntent, ChangeIntakeMaterializerError> {
        let repository = ChangeIntakeRepository::new(self.db.clone());
        let session = repository
            .find_session(session_id)?
            .ok_or(ChangeIntakeMaterializerError::NotFound)?;
        let confirmation = repository
            .find_confirmation_for_session(session_id)?
            .ok_or(ChangeIntakeMaterializerError::Conflict)?;
        let proposal = repository
            .find_current_proposal(session_id)?
            .ok_or(ChangeIntakeMaterializerError::Conflict)?;
        let candidate =
            candidate_intent(&self.db, &session, &proposal, &confirmation, String::new())?;

        if let Some(existing) = repository.find_materialization_intent_for_session(session_id)? {
            return Ok(existing);
        }
        if session.status != ChangeIntakeStatus::Materializing
            || session.selected_route != Some(confirmation.selected_route)
        {
            return Err(ChangeIntakeMaterializerError::Conflict);
        }

        let intent = repository.create_materialization_intent(&NewMaterializationIntent {
            id: candidate.id,
            session_id: session.id.clone(),
            confirmation_id: candidate.confirmation_id,
            subject_hash: candidate.subject_hash,
            route: candidate.route,
            expected_state: candidate.expected_state,
            output_ids: candidate.output_ids,
            projection: candidate.projection,
            owned_paths: candidate.owned_paths,
        })?;
        let authority_hash = match authority_digest(&self.db, session_id) {
            Ok(authority_hash) => authority_hash,
            Err(DbError::ChangeIntakeConflict) => {
                return self.fail_initial_integrity(
                    &repository,
                    &intent,
                    "当前变更上下文权威校验失败",
                )
            }
            Err(error) => return Err(error.into()),
        };
        if let Err(error) = validate_canonical_authority(&session, &proposal, &confirmation) {
            return self.fail_initial_validation(&repository, &intent, error);
        }
        if let Err(error) = self.validate_current_context(session_id) {
            return self.fail_initial_validation(&repository, &intent, error);
        }
        let intent = repository.set_prepared_materialization_authority_hash(
            &intent.id,
            intent.state_revision,
            &authority_hash,
        )?;
        Ok(intent)
    }

    pub fn materialize(
        &self,
        session_id: &ChangeIntakeSessionId,
    ) -> Result<MaterializationOutcome, ChangeIntakeMaterializerError> {
        let intent = self.prepare(session_id)?;
        match intent.status {
            MaterializationIntentStatus::Committed => self
                .validate_committed(&intent)
                .map(|_| MaterializationOutcome::Completed),
            MaterializationIntentStatus::Failed => Err(ChangeIntakeMaterializerError::Integrity(
                intent
                    .failure_reason
                    .unwrap_or_else(|| "物化意图已失败".to_string()),
            )),
            MaterializationIntentStatus::Prepared | MaterializationIntentStatus::FilesInstalled => {
                self.claim_and_execute(intent)
            }
        }
    }

    pub fn retry(
        &self,
        session_id: &ChangeIntakeSessionId,
    ) -> Result<MaterializationOutcome, ChangeIntakeMaterializerError> {
        let repository = ChangeIntakeRepository::new(self.db.clone());
        let session = repository
            .find_session(session_id)?
            .ok_or(ChangeIntakeMaterializerError::NotFound)?;
        let intent = repository
            .find_materialization_intent_for_session(session_id)?
            .ok_or(ChangeIntakeMaterializerError::RetryNotAllowed)?;
        if session.status != ChangeIntakeStatus::MaterializationFailed
            || intent.status != MaterializationIntentStatus::Failed
        {
            return Err(ChangeIntakeMaterializerError::RetryNotAllowed);
        }
        let authoritative = self.validate_persisted_intent(&session, &intent)?;
        let owner = owner_token();
        self.hooks.before_lease_claim(&intent);
        let claimed = match repository.claim_intent_lease(
            &intent.id,
            &owner,
            &self.lease_expiry()?,
            intent.state_revision,
        ) {
            Ok(claimed) => claimed,
            Err(DbError::ChangeIntakeLeaseUnavailable) => {
                return Ok(MaterializationOutcome::InProgress)
            }
            Err(DbError::ChangeIntakeConflict) => {
                return Err(ChangeIntakeMaterializerError::Conflict)
            }
            Err(error) => return Err(error.into()),
        };
        self.hooks.after_lease_claimed(&claimed);
        let refreshed: PersistedExpectedState =
            serde_json::from_value(authoritative.expected_state.clone())?;
        let prepared = repository.retry_failed_materialization(
            &claimed.id,
            &owner,
            claimed.state_revision,
            &refreshed.authority_hash,
        )?;
        self.execute_owned(prepared, &owner)
    }

    pub fn reconcile_startup(
        &self,
    ) -> Result<ChangeIntakeRecoveryReport, ChangeIntakeMaterializerError> {
        let repository = ChangeIntakeRepository::new(self.db.clone());
        let mut report = ChangeIntakeRecoveryReport::default();
        for candidate in repository.list_committed_materialization_intents()? {
            let MaterializationRecoveryCandidate::Valid(intent) = candidate else {
                self.reconcile_malformed_candidate(&repository, candidate, &mut report)?;
                continue;
            };
            match self.validate_committed(&intent) {
                Ok(_) => {}
                Err(
                    ChangeIntakeMaterializerError::Integrity(_)
                    | ChangeIntakeMaterializerError::Conflict,
                ) => {
                    self.block_committed_integrity(&repository, &intent)?;
                    report.failed += 1;
                    report.integrity_issues += 1;
                }
                Err(error) => return Err(error),
            }
        }
        for candidate in repository.list_recoverable_materialization_intents()? {
            let MaterializationRecoveryCandidate::Valid(intent) = candidate else {
                self.reconcile_malformed_candidate(&repository, candidate, &mut report)?;
                continue;
            };
            match self.claim_and_execute(*intent) {
                Ok(MaterializationOutcome::Completed) => report.committed += 1,
                Ok(MaterializationOutcome::InProgress) => report.in_progress += 1,
                Err(ChangeIntakeMaterializerError::Integrity(_)) => {
                    report.failed += 1;
                    report.integrity_issues += 1;
                }
                Err(ChangeIntakeMaterializerError::Conflict) => {
                    report.failed += 1;
                    report.integrity_issues += 1;
                }
                Err(error) => return Err(error),
            }
        }
        Ok(report)
    }

    fn reconcile_malformed_candidate(
        &self,
        repository: &ChangeIntakeRepository,
        candidate: MaterializationRecoveryCandidate,
        report: &mut ChangeIntakeRecoveryReport,
    ) -> Result<(), ChangeIntakeMaterializerError> {
        let MaterializationRecoveryCandidate::Malformed {
            id,
            session_id,
            status,
            state_revision,
        } = candidate
        else {
            return Ok(());
        };
        match repository.reconcile_malformed_materialization_intent(
            &id,
            &session_id,
            status,
            state_revision,
            "变更物化恢复数据损坏，执行已阻断",
        )? {
            MalformedMaterializationReconciliation::InProgress => report.in_progress += 1,
            MalformedMaterializationReconciliation::Failed
            | MalformedMaterializationReconciliation::Blocked => {
                report.failed += 1;
                report.integrity_issues += 1;
            }
        }
        Ok(())
    }

    fn claim_and_execute(
        &self,
        intent: MaterializationIntent,
    ) -> Result<MaterializationOutcome, ChangeIntakeMaterializerError> {
        let owner = owner_token();
        let repository = ChangeIntakeRepository::new(self.db.clone());
        self.hooks.before_lease_claim(&intent);
        let claimed = match repository.claim_intent_lease(
            &intent.id,
            &owner,
            &self.lease_expiry()?,
            intent.state_revision,
        ) {
            Ok(claimed) => claimed,
            Err(DbError::ChangeIntakeLeaseUnavailable) => {
                return Ok(MaterializationOutcome::InProgress)
            }
            Err(DbError::ChangeIntakeConflict) => {
                return Err(ChangeIntakeMaterializerError::Conflict)
            }
            Err(error) => return Err(error.into()),
        };
        self.hooks.after_lease_claimed(&claimed);
        self.execute_owned(claimed, &owner)
    }

    fn execute_owned(
        &self,
        mut intent: MaterializationIntent,
        owner: &str,
    ) -> Result<MaterializationOutcome, ChangeIntakeMaterializerError> {
        let repository = ChangeIntakeRepository::new(self.db.clone());
        let session = repository
            .find_session(&intent.session_id)?
            .ok_or(ChangeIntakeMaterializerError::NotFound)?;
        let project_root = self.project_root(&intent.session_id)?;
        let projection = match persisted_projection(&intent).and_then(|projection| {
            validate_owned_paths(&intent, &projection)?;
            Ok(projection)
        }) {
            Ok(projection) => projection,
            Err(error) => {
                let reason = error.to_string();
                repository.fail_materialization(
                    &intent.id,
                    owner,
                    intent.state_revision,
                    &reason,
                )?;
                return Err(ChangeIntakeMaterializerError::Integrity(reason));
            }
        };
        self.cleanup_owned_temps(&repository, &project_root, &projection, &mut intent, owner)?;

        if session.status == ChangeIntakeStatus::Completed {
            return self.reconcile_completed_rows(&repository, &project_root, intent, owner);
        }

        let authoritative = match self.validate_persisted_intent(&session, &intent) {
            Ok(authoritative) => authoritative,
            Err(error @ ChangeIntakeMaterializerError::Conflict)
            | Err(error @ ChangeIntakeMaterializerError::Integrity(_)) => {
                let reason = error.to_string();
                repository.fail_materialization(
                    &intent.id,
                    owner,
                    intent.state_revision,
                    &reason,
                )?;
                return Err(error);
            }
            Err(error) => return Err(error),
        };

        if intent.status == MaterializationIntentStatus::Prepared {
            intent = repository.renew_intent_lease(
                &intent.id,
                owner,
                &self.lease_expiry()?,
                intent.state_revision,
            )?;
            let installed = match self.install_projection_owned(
                &repository,
                &project_root,
                &projection,
                &mut intent,
                owner,
            ) {
                Ok(installed) => installed,
                Err(reason) => {
                    repository.fail_materialization(
                        &intent.id,
                        owner,
                        intent.state_revision,
                        &reason,
                    )?;
                    return Err(ChangeIntakeMaterializerError::Integrity(reason));
                }
            };
            intent = repository.mark_files_installed(
                &intent.id,
                owner,
                intent.state_revision,
                &serde_json::to_value(installed)?,
            )?;
            intent = repository.renew_intent_lease(
                &intent.id,
                owner,
                &self.lease_expiry()?,
                intent.state_revision,
            )?;
        }

        if let Err(reason) = audit_projection(&project_root, &projection) {
            repository.fail_materialization(&intent.id, owner, intent.state_revision, &reason)?;
            return Err(ChangeIntakeMaterializerError::Integrity(reason));
        }
        self.hooks.after_projection_audit(&intent);
        let expected_confirmation = authoritative.confirmation;
        let record = authoritative.record;
        let expected_state = authoritative.expected_state;
        let commit = repository.commit_materialization(
            &intent.id,
            owner,
            intent.state_revision,
            MaterializationCommitExpected {
                confirmation: &expected_confirmation,
                record: &record,
                expected_state: &expected_state,
            },
            |stored_intent| validate_files_in_transaction(&project_root, stored_intent),
        );
        if let Err(error) = commit {
            if matches!(error, DbError::ChangeIntakeConflict) {
                let reason = "事务内权威或文件完整性校验失败";
                return match repository.fail_materialization(
                    &intent.id,
                    owner,
                    intent.state_revision,
                    reason,
                ) {
                    Ok(_) => Err(ChangeIntakeMaterializerError::Integrity(reason.to_string())),
                    Err(DbError::ChangeIntakeConflict) => {
                        Err(ChangeIntakeMaterializerError::Conflict)
                    }
                    Err(error) => Err(error.into()),
                };
            }
            return Err(map_materialization_db_error(error));
        }
        Ok(MaterializationOutcome::Completed)
    }

    fn validate_committed(
        &self,
        intent: &MaterializationIntent,
    ) -> Result<ChangeIntakeRecord, ChangeIntakeMaterializerError> {
        let repository = ChangeIntakeRepository::new(self.db.clone());
        let session = repository
            .find_session(&intent.session_id)?
            .ok_or(ChangeIntakeMaterializerError::NotFound)?;
        let proposal = repository
            .find_current_proposal(&session.id)?
            .ok_or(ChangeIntakeMaterializerError::Conflict)?;
        let confirmation = repository
            .find_confirmation_for_session(&session.id)?
            .ok_or(ChangeIntakeMaterializerError::Conflict)?;
        validate_canonical_authority(&session, &proposal, &confirmation)?;
        let authority_hash = committed_authority_digest(&self.db, &session.id)
            .map_err(map_materialization_db_error)?;
        let authoritative =
            candidate_intent(&self.db, &session, &proposal, &confirmation, authority_hash)?;
        validate_intent_against_authoritative(intent, &authoritative, false)?;
        let project_root = self.project_root(&intent.session_id)?;
        let projection = persisted_projection(intent)?;
        validate_owned_paths(intent, &projection)?;
        audit_committed_projection(
            &project_root,
            &projection,
            authoritative.replacement.as_ref(),
        )
        .map_err(ChangeIntakeMaterializerError::Integrity)?;
        let expected = authoritative.record;
        let stored = ChangeIntakeRepository::new(self.db.clone())
            .find_record_for_session(&intent.session_id)?
            .ok_or(ChangeIntakeMaterializerError::Integrity(
                "committed intent 缺少最终记录".to_string(),
            ))?;
        if !record_matches(&stored, &expected) {
            return Err(ChangeIntakeMaterializerError::Integrity(
                "committed intent 与最终记录不一致".to_string(),
            ));
        }
        let persisted = persisted_expected(intent)?;
        if !repository.replacement_authority_matches(persisted.replacement.as_ref(), true)? {
            return Err(ChangeIntakeMaterializerError::Integrity(
                "committed intent 与替代执行权威不一致".to_string(),
            ));
        }
        Ok(stored)
    }

    pub fn committed_record_is_current(
        &self,
        session_id: &ChangeIntakeSessionId,
    ) -> Result<bool, ChangeIntakeMaterializerError> {
        let repository = ChangeIntakeRepository::new(self.db.clone());
        let intent = repository.find_materialization_intent_for_session(session_id)?;
        let record_exists = repository.find_record_for_session(session_id)?.is_some();
        let Some(intent) = intent else {
            return Ok(!record_exists);
        };
        if intent.status != MaterializationIntentStatus::Committed && !record_exists {
            return Ok(true);
        }
        match self.validate_committed(&intent) {
            Ok(_) => Ok(true),
            Err(
                ChangeIntakeMaterializerError::NotFound
                | ChangeIntakeMaterializerError::Conflict
                | ChangeIntakeMaterializerError::Integrity(_),
            ) => Ok(false),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn confirmed_replacement_authority(
        &self,
        session_id: &ChangeIntakeSessionId,
    ) -> Result<ReplacementAuthority, ChangeIntakeMaterializerError> {
        let repository = ChangeIntakeRepository::new(self.db.clone());
        let intent = repository
            .find_materialization_intent_for_session(session_id)?
            .ok_or(ChangeIntakeMaterializerError::NotFound)?;
        self.validate_committed(&intent)?;
        persisted_expected(&intent)?
            .replacement
            .ok_or(ChangeIntakeMaterializerError::Conflict)
    }

    fn reconcile_completed_rows(
        &self,
        repository: &ChangeIntakeRepository,
        project_root: &Path,
        intent: MaterializationIntent,
        owner: &str,
    ) -> Result<MaterializationOutcome, ChangeIntakeMaterializerError> {
        let expected_record = record_from_intent(&intent)?;
        let expected_state = intent.expected_state.clone();
        self.hooks.before_completed_seal(&intent);
        match repository
            .reconcile_completed_materialization(
                &intent.id,
                owner,
                intent.state_revision,
                CompletedMaterializationExpected {
                    record: &expected_record,
                    expected_state: &expected_state,
                    blocked_reason: "已提交的变更受理记录完整性校验失败，执行已阻断",
                },
                |stored_intent| validate_files_in_transaction(project_root, stored_intent),
            )
            .map_err(map_materialization_db_error)?
        {
            CompletedMaterializationReconciliation::Committed => {
                Ok(MaterializationOutcome::Completed)
            }
            CompletedMaterializationReconciliation::Blocked => {
                Err(ChangeIntakeMaterializerError::Integrity(
                    "已提交的变更受理记录完整性校验失败".to_string(),
                ))
            }
        }
    }

    fn block_committed_integrity(
        &self,
        repository: &ChangeIntakeRepository,
        intent: &MaterializationIntent,
    ) -> Result<(), ChangeIntakeMaterializerError> {
        repository
            .block_committed_materialization_integrity(
                &intent.id,
                intent.state_revision,
                "已提交的变更受理记录完整性校验失败，执行已阻断",
            )
            .map(|_| ())
            .map_err(map_materialization_db_error)
    }

    fn project_root(
        &self,
        session_id: &ChangeIntakeSessionId,
    ) -> Result<PathBuf, ChangeIntakeMaterializerError> {
        self.db
            .with_connection(|connection| {
                connection
                    .query_row(
                        "SELECT p.root_path FROM projects p
                         JOIN change_intake_sessions s ON s.project_id = p.id
                         WHERE s.id = ?1",
                        [session_id.as_str()],
                        |row| row.get::<_, String>(0),
                    )
                    .map(PathBuf::from)
                    .map_err(DbError::from)
            })
            .map_err(ChangeIntakeMaterializerError::from)
    }

    fn lease_expiry(&self) -> Result<String, ChangeIntakeMaterializerError> {
        Ok(self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1)",
                    [format!("+{LEASE_SECONDS} seconds")],
                    |row| row.get(0),
                )
                .map_err(DbError::from)
        })?)
    }

    fn validate_current_context(
        &self,
        session_id: &ChangeIntakeSessionId,
    ) -> Result<(), ChangeIntakeMaterializerError> {
        ChangeIntakeService::new(self.db.clone())
            .validate_materialization_context(session_id)
            .map_err(|error| match error {
                ChangeIntakeServiceError::NotFound => ChangeIntakeMaterializerError::NotFound,
                ChangeIntakeServiceError::Database(error) => error.into(),
                ChangeIntakeServiceError::Serialization(error) => error.into(),
                other => ChangeIntakeMaterializerError::Integrity(format!(
                    "当前变更上下文完整性校验失败：{other}"
                )),
            })
    }

    fn fail_prepared_intent(
        &self,
        repository: &ChangeIntakeRepository,
        intent: &MaterializationIntent,
        reason: &str,
    ) -> Result<(), ChangeIntakeMaterializerError> {
        let owner = owner_token();
        let claimed = repository.claim_intent_lease(
            &intent.id,
            &owner,
            &self.lease_expiry()?,
            intent.state_revision,
        )?;
        repository.fail_materialization(&claimed.id, &owner, claimed.state_revision, reason)?;
        Ok(())
    }

    fn fail_initial_integrity(
        &self,
        repository: &ChangeIntakeRepository,
        intent: &MaterializationIntent,
        reason: &str,
    ) -> Result<MaterializationIntent, ChangeIntakeMaterializerError> {
        self.fail_prepared_intent(repository, intent, reason)?;
        Err(ChangeIntakeMaterializerError::Integrity(reason.to_string()))
    }

    fn fail_initial_validation(
        &self,
        repository: &ChangeIntakeRepository,
        intent: &MaterializationIntent,
        error: ChangeIntakeMaterializerError,
    ) -> Result<MaterializationIntent, ChangeIntakeMaterializerError> {
        match error {
            ChangeIntakeMaterializerError::Conflict
            | ChangeIntakeMaterializerError::Integrity(_) => {
                self.fail_prepared_intent(repository, intent, &error.to_string())?;
                Err(error)
            }
            other => Err(other),
        }
    }

    fn validate_persisted_intent(
        &self,
        session: &ChangeIntakeSession,
        intent: &MaterializationIntent,
    ) -> Result<AuthoritativeIntent, ChangeIntakeMaterializerError> {
        self.validate_current_context(&session.id)?;
        let repository = ChangeIntakeRepository::new(self.db.clone());
        let proposal = repository
            .find_current_proposal(&session.id)?
            .ok_or(ChangeIntakeMaterializerError::Conflict)?;
        let confirmation = repository
            .find_confirmation_for_session(&session.id)?
            .ok_or(ChangeIntakeMaterializerError::Conflict)?;
        let authority_hash = authority_digest(&self.db, &session.id)?;
        validate_canonical_authority(session, &proposal, &confirmation)?;
        let authoritative =
            candidate_intent(&self.db, session, &proposal, &confirmation, authority_hash)?;
        validate_intent_against_authoritative(
            intent,
            &authoritative,
            intent.status == MaterializationIntentStatus::Failed,
        )?;
        Ok(authoritative)
    }

    fn install_projection_owned(
        &self,
        repository: &ChangeIntakeRepository,
        project_root: &Path,
        projection: &PersistedProjection,
        intent: &mut MaterializationIntent,
        owner: &str,
    ) -> Result<BTreeMap<String, String>, String> {
        let mut installed = BTreeMap::new();
        for file in &projection.files {
            if sha256(file.bytes.as_bytes()) != file.sha256 {
                return Err(format!("投影 hash 与持久化字节不一致: {}", file.path));
            }
            let destination = project_root.join(&file.path);
            *intent = self.renew_owned(repository, intent.clone(), owner)?;
            let existing = read(project_root, &destination);
            *intent = self.renew_owned(repository, intent.clone(), owner)?;
            match existing {
                Ok(existing) if existing == file.bytes.as_bytes() => {}
                Ok(_) => return Err(format!("已存在文件与 intent 投影不一致: {}", file.path)),
                Err(DbError::FileSystem(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                    *intent = self.renew_owned(repository, intent.clone(), owner)?;
                    let install_result = install_record_noclobber(
                        project_root,
                        &destination,
                        &project_root.join(
                            deterministic_temp_path(intent, &file.path)
                                .map_err(|error| error.to_string())?,
                        ),
                        file.bytes.as_bytes(),
                    );
                    *intent = self.renew_owned(repository, intent.clone(), owner)?;
                    if let Err(error) = install_result {
                        match read(project_root, &destination) {
                            Ok(existing) if existing == file.bytes.as_bytes() => {}
                            _ => return Err(error.to_string()),
                        }
                    }
                }
                Err(error) => return Err(error.to_string()),
            }
            *intent = self.renew_owned(repository, intent.clone(), owner)?;
            installed.insert(file.path.clone(), file.sha256.clone());
        }
        Ok(installed)
    }

    fn cleanup_owned_temps(
        &self,
        repository: &ChangeIntakeRepository,
        project_root: &Path,
        projection: &PersistedProjection,
        intent: &mut MaterializationIntent,
        owner: &str,
    ) -> Result<(), ChangeIntakeMaterializerError> {
        for file in &projection.files {
            let temporary_path = deterministic_temp_path(intent, &file.path)?;
            *intent = self
                .renew_owned(repository, intent.clone(), owner)
                .map_err(ChangeIntakeMaterializerError::Integrity)?;
            let removed = remove(project_root, &project_root.join(temporary_path));
            *intent = self
                .renew_owned(repository, intent.clone(), owner)
                .map_err(ChangeIntakeMaterializerError::Integrity)?;
            removed.map_err(|error| {
                ChangeIntakeMaterializerError::Integrity(format!(
                    "清理 intent 临时文件失败：{error}"
                ))
            })?;
        }
        Ok(())
    }

    fn renew_owned(
        &self,
        repository: &ChangeIntakeRepository,
        intent: MaterializationIntent,
        owner: &str,
    ) -> Result<MaterializationIntent, String> {
        repository
            .renew_intent_lease(
                &intent.id,
                owner,
                &self.lease_expiry().map_err(|error| error.to_string())?,
                intent.state_revision,
            )
            .map_err(|error| error.to_string())
    }
}

fn candidate_intent(
    db: &Database,
    session: &ChangeIntakeSession,
    proposal: &ChangeIntakeProposal,
    confirmation: &ChangeIntakeConfirmation,
    authority_hash: String,
) -> Result<AuthoritativeIntent, ChangeIntakeMaterializerError> {
    let proposal_hash = proposal.proposal_hash.clone();
    let subject_hash = confirmation.subject_hash.clone();
    let record_id = ChangeIntakeRecordId::new(stable_id(
        "change_intake_record",
        &[confirmation.id.as_str()],
    ));
    let intent_id = ChangeIntakeMaterializationIntentId::new(stable_id(
        "change_intake_materialization_intent",
        &[confirmation.id.as_str()],
    ));
    let replacement = replacement_authority(db, session, confirmation)?;
    let output_ids = match replacement.as_ref() {
        Some(replacement) => json!({
            "record_id": record_id.as_str(),
            "replacement_delivery_plan_id": replacement.plan.id,
            "replacement_story_id": replacement.story.id,
            "replacement_task_id": replacement.task.id,
            "replacement_contract_id": replacement.contract.id,
        }),
        None => json!({"record_id": record_id.as_str()}),
    };
    let record_path = format!(
        ".ai-dev/change-intake/{}/{}/record.md",
        session.demand_id, session.id
    );
    let record_bytes = render_record(&ChangeIntakeRecordProjection {
        record_id: record_id.as_str(),
        intake_id: session.id.as_str(),
        project_id: session.project_id.as_str(),
        demand_id: session.demand_id.as_str(),
        acceptance_id: session.acceptance_id.as_str(),
        confirmation_id: confirmation.id.as_str(),
        selected_route: confirmation.selected_route.as_str(),
        current_delivery_disposition: confirmation
            .current_delivery_disposition
            .map(|value| value.as_str()),
        proposal_hash: &proposal_hash,
        context_hash: &session.context_hash,
        subject_hash: &subject_hash,
        output_refs: &output_ids,
        presentation_locale: &session.presentation.locale,
        presentation_version: &session.presentation.presentation_version,
        presentation_hash: &session.presentation.presentation_hash,
        presentation_acknowledgement_id: session.presentation_acknowledgement_id.as_str(),
    })?;
    let record_hash = sha256(&record_bytes);
    let record_bytes = String::from_utf8(record_bytes)
        .map_err(|_| ChangeIntakeMaterializerError::Integrity("记录不是 UTF-8".to_string()))?;
    let expected = PersistedExpectedState {
        record: PersistedRecord {
            id: record_id.to_string(),
            session_id: session.id.to_string(),
            project_id: session.project_id.to_string(),
            demand_id: session.demand_id.to_string(),
            acceptance_id: session.acceptance_id.to_string(),
            confirmation_id: confirmation.id.to_string(),
            selected_route: confirmation.selected_route.as_str().to_string(),
            current_delivery_disposition: confirmation
                .current_delivery_disposition
                .map(|value| value.as_str().to_string()),
            proposal_hash,
            context_hash: session.context_hash.clone(),
            presentation: session.presentation.clone(),
            presentation_acknowledgement_id: session.presentation_acknowledgement_id.to_string(),
            record_path: record_path.clone(),
            record_hash: record_hash.clone(),
        },
        output_refs: output_ids.clone(),
        replacement: replacement.clone(),
        authority_hash,
    };
    let record = NewChangeIntakeRecord {
        id: record_id,
        session_id: session.id.clone(),
        project_id: session.project_id.clone(),
        demand_id: session.demand_id.clone(),
        acceptance_id: session.acceptance_id.clone(),
        confirmation_id: confirmation.id.clone(),
        selected_route: confirmation.selected_route,
        current_delivery_disposition: confirmation.current_delivery_disposition,
        proposal_hash: expected.record.proposal_hash.clone(),
        context_hash: session.context_hash.clone(),
        output_refs: output_ids.clone(),
        presentation: session.presentation.clone(),
        presentation_acknowledgement_id: session.presentation_acknowledgement_id.clone(),
        record_path: record_path.clone(),
        record_hash: record_hash.clone(),
    };
    let mut files = vec![PersistedFile {
        path: record_path.clone(),
        bytes: record_bytes,
        sha256: record_hash,
    }];
    if let Some(replacement) = replacement.as_ref() {
        let bundle = replacement_execution_bundle(replacement);
        for (path, bytes) in rendered_draft_execution_files(&bundle) {
            let path = path.to_string_lossy().into_owned();
            files.push(PersistedFile {
                path,
                sha256: sha256(bytes.as_bytes()),
                bytes,
            });
        }
    }
    let owned_paths = files
        .iter()
        .flat_map(|file| {
            [
                file.path.clone(),
                format!("{}.{}.tmp", file.path, intent_id.as_str()),
            ]
        })
        .collect();
    Ok(AuthoritativeIntent {
        id: intent_id,
        confirmation: confirmation.clone(),
        confirmation_id: confirmation.id.clone(),
        subject_hash,
        route: confirmation.selected_route,
        expected_state: serde_json::to_value(expected)?,
        output_ids,
        projection: serde_json::to_value(PersistedProjection { files })?,
        owned_paths,
        record,
        replacement,
    })
}

fn replacement_authority(
    db: &Database,
    session: &ChangeIntakeSession,
    confirmation: &ChangeIntakeConfirmation,
) -> Result<Option<ReplacementAuthority>, ChangeIntakeMaterializerError> {
    if confirmation.selected_route
        != crate::domain::change_intake::ChangeRoute::ImplementationCorrection
    {
        return Ok(None);
    }
    let blueprint: ImplementationCorrectionBlueprint =
        serde_json::from_value(confirmation.selected_blueprint.clone())?;
    if blueprint.replacement_task.verification_commands.is_empty()
        || blueprint
            .replacement_task
            .verification_commands
            .iter()
            .any(|command| !VerificationCommand::is_registered(command))
    {
        return Err(ChangeIntakeMaterializerError::Integrity(
            "替代任务包含未注册的验证命令".to_string(),
        ));
    }
    let (old_plan_id, old_story_id, snapshot_hash): (String, String, String) =
        db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT t.delivery_plan_id, t.story_id, snap.content_hash
                     FROM internal_tasks t
                     JOIN source_of_truth_snapshots snap ON snap.id = t.source_snapshot_id
                     WHERE t.id = ?1 AND t.demand_id = ?2 AND t.project_id = ?3
                       AND t.source_snapshot_id = ?4",
                    rusqlite::params![
                        session.task_id.as_str(),
                        session.demand_id.as_str(),
                        session.project_id.as_str(),
                        session.source_snapshot_id.as_str(),
                    ],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .map_err(DbError::from)
        })?;
    let plan_id = stable_id("delivery_plan", &[confirmation.id.as_str()]);
    let story_id = stable_id("story", &[confirmation.id.as_str()]);
    let task_id = stable_id("task", &[confirmation.id.as_str()]);
    let contract_id = stable_id("contract", &[confirmation.id.as_str()]);
    let plan_hash = sha256(&serde_json::to_vec(&confirmation.selected_blueprint)?);
    let task_context_hash = replacement_task_context_hash(
        session.source_snapshot_id.as_str(),
        &snapshot_hash,
        &blueprint.replacement_story.acceptance_criteria,
        &blueprint.replacement_task.title,
        &blueprint.replacement_task.body,
    )?;
    let mut terms = TaskLoopContractTerms::for_task(
        &blueprint.replacement_task.goal,
        &blueprint.replacement_story.acceptance_criteria,
    );
    append_unique(
        &mut terms.allowed_actions,
        &blueprint.contract_scope.allowed_actions,
    );
    append_unique(
        &mut terms.forbidden_actions,
        &blueprint.contract_scope.forbidden_actions,
    );
    append_unique(
        &mut terms.human_decision_points,
        &blueprint.contract_scope.human_decision_points,
    );
    terms.verification_commands = blueprint.replacement_task.verification_commands.clone();
    Ok(Some(ReplacementAuthority {
        plan: ReplacementPlanAuthority {
            id: plan_id.clone(),
            demand_id: session.demand_id.to_string(),
            source_snapshot_id: session.source_snapshot_id.to_string(),
            content_hash: plan_hash,
            origin_change_intake_id: session.id.to_string(),
            replaces_delivery_plan_id: old_plan_id,
        },
        story: ReplacementStoryAuthority {
            id: story_id.clone(),
            demand_id: session.demand_id.to_string(),
            delivery_plan_id: plan_id.clone(),
            source_snapshot_id: session.source_snapshot_id.to_string(),
            title: blueprint.replacement_story.title,
            body: blueprint.replacement_story.body,
            acceptance_criteria: blueprint.replacement_story.acceptance_criteria,
            origin_change_intake_id: session.id.to_string(),
            replaces_story_id: old_story_id,
        },
        task: ReplacementTaskAuthority {
            id: task_id.clone(),
            story_id,
            demand_id: session.demand_id.to_string(),
            project_id: session.project_id.to_string(),
            delivery_plan_id: plan_id,
            source_snapshot_id: session.source_snapshot_id.to_string(),
            loop_contract_id: contract_id.clone(),
            title: blueprint.replacement_task.title,
            body: blueprint.replacement_task.body,
            task_context_hash: task_context_hash.clone(),
            planned_contract_goal: blueprint.replacement_task.goal,
            origin_change_intake_id: session.id.to_string(),
            replaces_task_id: session.task_id.to_string(),
        },
        contract: ReplacementContractAuthority {
            id: contract_id,
            project_id: session.project_id.to_string(),
            demand_id: session.demand_id.to_string(),
            task_id,
            source_snapshot_id: session.source_snapshot_id.to_string(),
            source_snapshot_hash: snapshot_hash,
            task_context_hash,
            terms,
            origin_change_intake_id: session.id.to_string(),
            replaces_contract_id: session.loop_contract_id.to_string(),
        },
    }))
}

fn replacement_execution_bundle(replacement: &ReplacementAuthority) -> ExecutionArtifactBundle {
    ExecutionArtifactBundle {
        task_id: TaskId::new(&replacement.task.id),
        task_title: replacement.task.title.clone(),
        task_body: replacement.task.body.clone(),
        task_context_hash: replacement.task.task_context_hash.clone(),
        acceptance_criteria: replacement.story.acceptance_criteria.clone(),
        contract_id: LoopContractId::new(&replacement.contract.id),
        source_snapshot_id: SourceOfTruthSnapshotId::new(&replacement.contract.source_snapshot_id),
        source_snapshot_hash: replacement.contract.source_snapshot_hash.clone(),
        contract: replacement.contract.terms.clone(),
    }
}

#[derive(Serialize)]
struct ReplacementTaskContext<'a> {
    snapshot_id: &'a str,
    snapshot_hash: &'a str,
    acceptance_criteria: &'a [String],
    title: &'a str,
    body: &'a str,
}

fn replacement_task_context_hash(
    snapshot_id: &str,
    snapshot_hash: &str,
    acceptance_criteria: &[String],
    title: &str,
    body: &str,
) -> Result<String, ChangeIntakeMaterializerError> {
    Ok(sha256(&serde_json::to_vec(&ReplacementTaskContext {
        snapshot_id,
        snapshot_hash,
        acceptance_criteria,
        title,
        body,
    })?))
}

fn append_unique(target: &mut Vec<String>, additional: &[String]) {
    for value in additional {
        if !target.contains(value) {
            target.push(value.clone());
        }
    }
}

fn validate_canonical_authority(
    session: &ChangeIntakeSession,
    proposal: &ChangeIntakeProposal,
    confirmation: &ChangeIntakeConfirmation,
) -> Result<(), ChangeIntakeMaterializerError> {
    let proposal_hash = canonical_proposal_hash(proposal)?;
    let (selected_blueprint, subject_hash) = canonical_confirmation_subject_hash(
        session,
        proposal,
        confirmation.selected_route,
        confirmation.override_reason.as_deref(),
        confirmation.current_delivery_disposition,
    )
    .map_err(|error| ChangeIntakeMaterializerError::Integrity(error.to_string()))?;
    if proposal.id != confirmation.proposal_id
        || proposal.session_id != session.id
        || proposal.context_hash != session.context_hash
        || proposal.proposal_hash != proposal_hash
        || confirmation.session_id != session.id
        || confirmation.proposal_hash != proposal_hash
        || confirmation.recommended_route != proposal.recommended_route
        || confirmation.selected_blueprint != selected_blueprint
        || confirmation.subject_hash != subject_hash
        || session.current_proposal_id.as_ref() != Some(&proposal.id)
        || session.selected_route != Some(confirmation.selected_route)
        || session.current_delivery_disposition != confirmation.current_delivery_disposition
    {
        return Err(ChangeIntakeMaterializerError::Conflict);
    }
    Ok(())
}

fn record_from_intent(
    intent: &MaterializationIntent,
) -> Result<NewChangeIntakeRecord, ChangeIntakeMaterializerError> {
    let expected = persisted_expected(intent)?;
    Ok(NewChangeIntakeRecord {
        id: ChangeIntakeRecordId::new(expected.record.id),
        session_id: ChangeIntakeSessionId::new(expected.record.session_id),
        project_id: crate::domain::ids::ProjectId::new(expected.record.project_id),
        demand_id: crate::domain::ids::DemandId::new(expected.record.demand_id),
        acceptance_id: crate::domain::ids::AcceptanceId::new(expected.record.acceptance_id),
        confirmation_id: ChangeIntakeConfirmationId::new(expected.record.confirmation_id),
        selected_route: crate::domain::change_intake::ChangeRoute::parse(
            &expected.record.selected_route,
        )
        .map_err(|error| ChangeIntakeMaterializerError::Integrity(error.to_string()))?,
        current_delivery_disposition: expected
            .record
            .current_delivery_disposition
            .as_deref()
            .map(crate::domain::change_intake::CurrentDeliveryDisposition::parse)
            .transpose()
            .map_err(|error| ChangeIntakeMaterializerError::Integrity(error.to_string()))?,
        proposal_hash: expected.record.proposal_hash,
        context_hash: expected.record.context_hash,
        output_refs: expected.output_refs,
        presentation: expected.record.presentation,
        presentation_acknowledgement_id:
            crate::domain::ids::PolicyPresentationAcknowledgementId::new(
                expected.record.presentation_acknowledgement_id,
            ),
        record_path: expected.record.record_path,
        record_hash: expected.record.record_hash,
    })
}

fn validate_intent_against_authoritative(
    intent: &MaterializationIntent,
    authoritative: &AuthoritativeIntent,
    allow_failed_authority_refresh: bool,
) -> Result<(), ChangeIntakeMaterializerError> {
    let expected_matches = if allow_failed_authority_refresh {
        let mut existing = persisted_expected(intent)?;
        let current: PersistedExpectedState =
            serde_json::from_value(authoritative.expected_state.clone())?;
        existing.authority_hash = current.authority_hash.clone();
        existing == current
    } else {
        intent.expected_state == authoritative.expected_state
    };
    if intent.id != authoritative.id
        || intent.confirmation_id != authoritative.confirmation_id
        || intent.subject_hash != authoritative.subject_hash
        || intent.route != authoritative.route
        || !expected_matches
        || intent.output_ids != authoritative.output_ids
        || intent.projection != authoritative.projection
        || intent.owned_paths != authoritative.owned_paths
    {
        return Err(ChangeIntakeMaterializerError::Conflict);
    }
    let hashes_are_valid = match intent.status {
        MaterializationIntentStatus::Prepared => intent.installed_hashes.is_none(),
        MaterializationIntentStatus::FilesInstalled | MaterializationIntentStatus::Committed => {
            intent.installed_hashes.as_ref()
                == Some(&projection_hashes(&persisted_projection(intent)?))
        }
        MaterializationIntentStatus::Failed => match intent.installed_hashes.as_ref() {
            Some(installed) => installed == &projection_hashes(&persisted_projection(intent)?),
            None => true,
        },
    };
    if !hashes_are_valid {
        return Err(ChangeIntakeMaterializerError::Conflict);
    }
    Ok(())
}

fn projection_hashes(projection: &PersistedProjection) -> Value {
    serde_json::to_value(
        projection
            .files
            .iter()
            .map(|file| (file.path.clone(), file.sha256.clone()))
            .collect::<BTreeMap<_, _>>(),
    )
    .expect("BTreeMap<String, String> is always serializable")
}

fn persisted_expected(
    intent: &MaterializationIntent,
) -> Result<PersistedExpectedState, ChangeIntakeMaterializerError> {
    serde_json::from_value(intent.expected_state.clone()).map_err(Into::into)
}

fn persisted_projection(
    intent: &MaterializationIntent,
) -> Result<PersistedProjection, ChangeIntakeMaterializerError> {
    serde_json::from_value(intent.projection.clone()).map_err(Into::into)
}

fn validate_owned_paths(
    intent: &MaterializationIntent,
    projection: &PersistedProjection,
) -> Result<(), ChangeIntakeMaterializerError> {
    let expected = persisted_expected(intent)?;
    let expected_prefix = format!(
        ".ai-dev/change-intake/{}/{}/",
        expected.record.demand_id, intent.session_id
    );
    let projected = projection
        .files
        .iter()
        .map(|file| file.path.clone())
        .collect::<Vec<_>>();
    let expected_projected = match expected.replacement.as_ref() {
        Some(replacement) => vec![
            format!("{expected_prefix}record.md"),
            format!(".ai-dev/tasks/{}/task.md", replacement.task.id),
            format!(".ai-dev/tasks/{}/task-context.md", replacement.task.id),
            format!(".ai-dev/tasks/{}/progress.md", replacement.task.id),
            format!(".ai-dev/tasks/{}/findings.md", replacement.task.id),
            format!(".ai-dev/tasks/{}/decisions.md", replacement.task.id),
            format!(".ai-dev/loop-contracts/{}.md", replacement.contract.id),
        ],
        None => vec![format!("{expected_prefix}record.md")],
    };
    if projected != expected_projected {
        return Err(ChangeIntakeMaterializerError::Integrity(
            "owned_paths 包含非本 intent 的路径".to_string(),
        ));
    }
    let expected_owned = projected
        .iter()
        .flat_map(|path| [path.clone(), format!("{path}.{}.tmp", intent.id.as_str())])
        .collect::<Vec<_>>();
    if intent.owned_paths != expected_owned
        || expected_owned.iter().any(|path| {
            Path::new(path).is_absolute()
                || Path::new(path)
                    .components()
                    .any(|component| !matches!(component, std::path::Component::Normal(_)))
        })
    {
        return Err(ChangeIntakeMaterializerError::Integrity(
            "owned_paths 包含非本 intent 的路径".to_string(),
        ));
    }
    Ok(())
}

fn deterministic_temp_path(
    intent: &MaterializationIntent,
    final_path: &str,
) -> Result<String, ChangeIntakeMaterializerError> {
    let temporary = format!("{final_path}.{}.tmp", intent.id.as_str());
    if intent.owned_paths.iter().any(|path| path == &temporary) {
        Ok(temporary)
    } else {
        Err(ChangeIntakeMaterializerError::Integrity(
            "intent 未持有确定性临时路径".to_string(),
        ))
    }
}

fn audit_projection(project_root: &Path, projection: &PersistedProjection) -> Result<(), String> {
    for file in &projection.files {
        let destination = project_root.join(&file.path);
        let actual = read(project_root, &destination).map_err(|error| error.to_string())?;
        if actual != file.bytes.as_bytes() || sha256(&actual) != file.sha256 {
            return Err(format!("文件完整性校验失败: {}", file.path));
        }
    }
    Ok(())
}

fn audit_committed_projection(
    project_root: &Path,
    projection: &PersistedProjection,
    replacement: Option<&ReplacementAuthority>,
) -> Result<(), String> {
    let confirmed_contract = replacement.map(|replacement| {
        let bundle = replacement_execution_bundle(replacement);
        let (path, bytes) = rendered_confirmed_contract_file(&bundle);
        (path.to_string_lossy().into_owned(), bytes)
    });
    for file in &projection.files {
        let destination = project_root.join(&file.path);
        let actual = read(project_root, &destination).map_err(|error| error.to_string())?;
        let draft_matches = actual == file.bytes.as_bytes() && sha256(&actual) == file.sha256;
        let confirmed_matches = confirmed_contract
            .as_ref()
            .is_some_and(|(path, bytes)| path == &file.path && actual == bytes.as_bytes());
        if !draft_matches && !confirmed_matches {
            return Err(format!("文件完整性校验失败: {}", file.path));
        }
    }
    Ok(())
}

fn validate_files_in_transaction(
    project_root: &Path,
    intent: &MaterializationIntent,
) -> Result<(), DbError> {
    let projection: PersistedProjection = serde_json::from_value(intent.projection.clone())?;
    let expected_hashes = projection_hashes(&projection);
    if intent.status == MaterializationIntentStatus::FilesInstalled
        && intent.installed_hashes.as_ref() != Some(&expected_hashes)
    {
        return Err(DbError::ChangeIntakeConflict);
    }
    for file in projection.files {
        let actual = read(project_root, &project_root.join(&file.path))?;
        if actual != file.bytes.as_bytes() || sha256(&actual) != file.sha256 {
            return Err(DbError::ChangeIntakeConflict);
        }
    }
    Ok(())
}

fn record_matches(existing: &ChangeIntakeRecord, expected: &NewChangeIntakeRecord) -> bool {
    existing.id == expected.id
        && existing.session_id == expected.session_id
        && existing.project_id == expected.project_id
        && existing.demand_id == expected.demand_id
        && existing.acceptance_id == expected.acceptance_id
        && existing.confirmation_id == expected.confirmation_id
        && existing.selected_route == expected.selected_route
        && existing.current_delivery_disposition == expected.current_delivery_disposition
        && existing.proposal_hash == expected.proposal_hash
        && existing.context_hash == expected.context_hash
        && existing.output_refs == expected.output_refs
        && existing.presentation == expected.presentation
        && existing.presentation_acknowledgement_id == expected.presentation_acknowledgement_id
        && existing.record_path == expected.record_path
        && existing.record_hash == expected.record_hash
}

fn stable_id(prefix: &str, parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_be_bytes());
        hasher.update(part.as_bytes());
    }
    format!("{prefix}_{:x}", hasher.finalize())
}

fn owner_token() -> String {
    format!("change_intake_owner_{}", Uuid::new_v4().simple())
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn map_materialization_db_error(error: DbError) -> ChangeIntakeMaterializerError {
    match error {
        DbError::ChangeIntakeConflict => ChangeIntakeMaterializerError::Conflict,
        other => ChangeIntakeMaterializerError::Database(other),
    }
}
