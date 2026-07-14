use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::ai_dev_fs::change_intake::{
    install_record_noclobber, render_record, ChangeIntakeRecordProjection,
};
use crate::ai_dev_fs::file_transaction::read;
use crate::db::repositories::ChangeIntakeRepository;
use crate::db::{Database, DbError};
use crate::domain::change_intake::{
    ChangeIntakeRecord, ChangeIntakeStatus, MaterializationIntent, MaterializationIntentStatus,
    NewChangeIntakeRecord, NewMaterializationIntent,
};
use crate::domain::ids::{
    AcceptanceId, ChangeIntakeConfirmationId, ChangeIntakeMaterializationIntentId,
    ChangeIntakeRecordId, ChangeIntakeSessionId, DemandId, PolicyPresentationAcknowledgementId,
    ProjectId,
};
use crate::domain::policy::PolicyPresentationReference;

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

#[derive(Clone)]
pub struct ChangeIntakeMaterializer {
    db: Database,
}

impl ChangeIntakeMaterializer {
    pub fn new(db: Database) -> Self {
        Self { db }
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

        if let Some(existing) = repository.find_materialization_intent_for_session(session_id)? {
            if existing.confirmation_id != confirmation.id
                || existing.subject_hash != confirmation.subject_hash
                || existing.route != confirmation.selected_route
            {
                return Err(ChangeIntakeMaterializerError::Conflict);
            }
            return Ok(existing);
        }
        if session.status != ChangeIntakeStatus::Materializing
            || session.selected_route != Some(confirmation.selected_route)
        {
            return Err(ChangeIntakeMaterializerError::Conflict);
        }

        let record_id = ChangeIntakeRecordId::new(stable_id(
            "change_intake_record",
            &[confirmation.id.as_str(), &confirmation.subject_hash],
        ));
        let intent_id = ChangeIntakeMaterializationIntentId::new(stable_id(
            "change_intake_materialization_intent",
            &[confirmation.id.as_str(), &confirmation.subject_hash],
        ));
        let output_ids = json!({"record_id": record_id.as_str()});
        let record_path = format!(
            ".ai-dev/change-intake/{}/{}/record.md",
            session.demand_id, session.id
        );
        let bytes = render_record(&ChangeIntakeRecordProjection {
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
            proposal_hash: &confirmation.proposal_hash,
            context_hash: &session.context_hash,
            subject_hash: &confirmation.subject_hash,
            output_refs: &output_ids,
            presentation_locale: &session.presentation.locale,
            presentation_version: &session.presentation.presentation_version,
            presentation_hash: &session.presentation.presentation_hash,
            presentation_acknowledgement_id: session.presentation_acknowledgement_id.as_str(),
        })?;
        let record_hash = sha256(&bytes);
        let bytes = String::from_utf8(bytes)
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
                proposal_hash: confirmation.proposal_hash.clone(),
                context_hash: session.context_hash.clone(),
                presentation: session.presentation.clone(),
                presentation_acknowledgement_id: session
                    .presentation_acknowledgement_id
                    .to_string(),
                record_path: record_path.clone(),
                record_hash: record_hash.clone(),
            },
            output_refs: output_ids.clone(),
        };
        let projection = PersistedProjection {
            files: vec![PersistedFile {
                path: record_path.clone(),
                bytes,
                sha256: record_hash,
            }],
        };
        Ok(
            repository.create_materialization_intent(&NewMaterializationIntent {
                id: intent_id,
                session_id: session.id,
                confirmation_id: confirmation.id,
                subject_hash: confirmation.subject_hash,
                route: confirmation.selected_route,
                expected_state: serde_json::to_value(expected)?,
                output_ids,
                projection: serde_json::to_value(projection)?,
                owned_paths: vec![record_path],
            })?,
        )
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
        validate_persisted_intent(&session, &intent)?;
        let owner = owner_token();
        let claimed = match repository.claim_intent_lease(
            &intent.id,
            &owner,
            &self.lease_expiry()?,
            intent.state_revision,
        ) {
            Ok(claimed) => claimed,
            Err(DbError::ChangeIntakeLeaseUnavailable | DbError::ChangeIntakeConflict) => {
                return Ok(MaterializationOutcome::InProgress)
            }
            Err(error) => return Err(error.into()),
        };
        let prepared =
            repository.retry_failed_materialization(&claimed.id, &owner, claimed.state_revision)?;
        self.execute_owned(prepared, &owner)
    }

    pub fn reconcile_startup(
        &self,
    ) -> Result<ChangeIntakeRecoveryReport, ChangeIntakeMaterializerError> {
        let repository = ChangeIntakeRepository::new(self.db.clone());
        let mut report = ChangeIntakeRecoveryReport::default();
        for intent in repository.list_committed_materialization_intents()? {
            match self.validate_committed(&intent) {
                Ok(_) => {}
                Err(
                    ChangeIntakeMaterializerError::Integrity(_)
                    | ChangeIntakeMaterializerError::Conflict,
                ) => {
                    report.integrity_issues += 1;
                }
                Err(error) => return Err(error),
            }
        }
        for intent in repository.list_recoverable_materialization_intents()? {
            match self.claim_and_execute(intent) {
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

    fn claim_and_execute(
        &self,
        intent: MaterializationIntent,
    ) -> Result<MaterializationOutcome, ChangeIntakeMaterializerError> {
        let owner = owner_token();
        let repository = ChangeIntakeRepository::new(self.db.clone());
        let claimed = match repository.claim_intent_lease(
            &intent.id,
            &owner,
            &self.lease_expiry()?,
            intent.state_revision,
        ) {
            Ok(claimed) => claimed,
            Err(DbError::ChangeIntakeLeaseUnavailable | DbError::ChangeIntakeConflict) => {
                return Ok(MaterializationOutcome::InProgress)
            }
            Err(error) => return Err(error.into()),
        };
        self.execute_owned(claimed, &owner)
    }

    fn execute_owned(
        &self,
        mut intent: MaterializationIntent,
        owner: &str,
    ) -> Result<MaterializationOutcome, ChangeIntakeMaterializerError> {
        let repository = ChangeIntakeRepository::new(self.db.clone());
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

        if intent.status == MaterializationIntentStatus::Prepared {
            intent = repository.renew_intent_lease(
                &intent.id,
                owner,
                &self.lease_expiry()?,
                intent.state_revision,
            )?;
            let installed = match install_projection(&project_root, &projection) {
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
        let record = record_from_intent(&intent)?;
        repository.commit_materialization(&intent.id, owner, intent.state_revision, &record)?;
        Ok(MaterializationOutcome::Completed)
    }

    fn validate_committed(
        &self,
        intent: &MaterializationIntent,
    ) -> Result<ChangeIntakeRecord, ChangeIntakeMaterializerError> {
        let project_root = self.project_root(&intent.session_id)?;
        let projection = persisted_projection(intent)?;
        validate_owned_paths(intent, &projection)?;
        audit_projection(&project_root, &projection)
            .map_err(ChangeIntakeMaterializerError::Integrity)?;
        let expected = record_from_intent(intent)?;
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
        Ok(stored)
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
}

fn validate_persisted_intent(
    session: &crate::domain::change_intake::ChangeIntakeSession,
    intent: &MaterializationIntent,
) -> Result<(), ChangeIntakeMaterializerError> {
    let expected = persisted_expected(intent)?;
    let record = &expected.record;
    if record.session_id != session.id.as_str()
        || record.project_id != session.project_id.as_str()
        || record.demand_id != session.demand_id.as_str()
        || record.acceptance_id != session.acceptance_id.as_str()
        || record.confirmation_id != intent.confirmation_id.as_str()
        || record.selected_route != intent.route.as_str()
        || expected.output_refs != intent.output_ids
    {
        return Err(ChangeIntakeMaterializerError::Conflict);
    }
    let projection = persisted_projection(intent)?;
    validate_owned_paths(intent, &projection)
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
    let expected_prefix = format!(
        ".ai-dev/change-intake/{}/{}/",
        persisted_expected(intent)?.record.demand_id,
        intent.session_id
    );
    let projected = projection
        .files
        .iter()
        .map(|file| file.path.clone())
        .collect::<Vec<_>>();
    if projected != intent.owned_paths
        || projected.len() != 1
        || projected.iter().any(|path| {
            !path.starts_with(&expected_prefix)
                || path != &format!("{expected_prefix}record.md")
                || Path::new(path).is_absolute()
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

fn install_projection(
    project_root: &Path,
    projection: &PersistedProjection,
) -> Result<BTreeMap<String, String>, String> {
    let mut installed = BTreeMap::new();
    for file in &projection.files {
        if sha256(file.bytes.as_bytes()) != file.sha256 {
            return Err(format!("投影 hash 与持久化字节不一致: {}", file.path));
        }
        let destination = project_root.join(&file.path);
        match read(project_root, &destination) {
            Ok(existing) if existing == file.bytes.as_bytes() => {}
            Ok(_) => return Err(format!("已存在文件与 intent 投影不一致: {}", file.path)),
            Err(DbError::FileSystem(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                if let Err(error) =
                    install_record_noclobber(project_root, &destination, file.bytes.as_bytes())
                {
                    match read(project_root, &destination) {
                        Ok(existing) if existing == file.bytes.as_bytes() => {}
                        _ => return Err(error.to_string()),
                    }
                }
            }
            Err(error) => return Err(error.to_string()),
        }
        installed.insert(file.path.clone(), file.sha256.clone());
    }
    Ok(installed)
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

fn record_from_intent(
    intent: &MaterializationIntent,
) -> Result<NewChangeIntakeRecord, ChangeIntakeMaterializerError> {
    let expected = persisted_expected(intent)?;
    let record = expected.record;
    Ok(NewChangeIntakeRecord {
        id: ChangeIntakeRecordId::new(record.id),
        session_id: ChangeIntakeSessionId::new(record.session_id),
        project_id: ProjectId::new(record.project_id),
        demand_id: DemandId::new(record.demand_id),
        acceptance_id: AcceptanceId::new(record.acceptance_id),
        confirmation_id: ChangeIntakeConfirmationId::new(record.confirmation_id),
        selected_route: crate::domain::change_intake::ChangeRoute::parse(&record.selected_route)
            .map_err(|_| ChangeIntakeMaterializerError::Conflict)?,
        current_delivery_disposition: record
            .current_delivery_disposition
            .as_deref()
            .map(crate::domain::change_intake::CurrentDeliveryDisposition::parse)
            .transpose()
            .map_err(|_| ChangeIntakeMaterializerError::Conflict)?,
        proposal_hash: record.proposal_hash,
        context_hash: record.context_hash,
        output_refs: expected.output_refs,
        presentation: record.presentation,
        presentation_acknowledgement_id: PolicyPresentationAcknowledgementId::new(
            record.presentation_acknowledgement_id,
        ),
        record_path: record.record_path,
        record_hash: record.record_hash,
    })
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
