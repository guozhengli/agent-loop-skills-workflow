use std::path::{Path, PathBuf};

use rusqlite::{params, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::ai_dev_fs::acceptance::{render as render_acceptance, sha256, AcceptanceProjection};
use crate::ai_dev_fs::completion_evidence::CompletionManifest;
use crate::ai_dev_fs::file_transaction::{install_temp, read, remove};
use crate::ai_dev_fs::knowledge::{render as render_knowledge, KnowledgeProjection};
use crate::db::repositories::{
    AcceptanceReadRepository, KnowledgeCandidateRecord, KnowledgeReadRepository,
};
use crate::db::{Database, DbError};
use crate::domain::acceptance::{AcceptanceDecision, AcceptanceRecord};
use crate::domain::ids::{
    AcceptanceId, AcceptanceWriteIntentId, KnowledgeCandidateId, RunId, TaskId,
};
use crate::domain::policy::PolicyPresentationReference;
use crate::services::evidence_service::{EvidenceService, EvidenceServiceError, TaskEvidence};
use crate::services::knowledge_service::projection_integrity;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcceptanceDecisionRequest {
    Accepted,
    ChangeRequested,
}

impl AcceptanceDecisionRequest {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::ChangeRequested => "change_requested",
        }
    }

    fn as_domain(&self) -> AcceptanceDecision {
        match self {
            Self::Accepted => AcceptanceDecision::Accepted,
            Self::ChangeRequested => AcceptanceDecision::ChangeRequested,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct AcceptanceRequest {
    pub decision: AcceptanceDecisionRequest,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AcceptanceIntentDecision {
    decision: String,
    reason: Option<String>,
    created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AcceptanceExpectedState {
    project_id: String,
    demand_id: String,
    task_id: String,
    run_id: String,
    demand_status: String,
    task_status: String,
    run_status: String,
    source_snapshot_id: String,
    source_snapshot_hash: String,
    task_context_hash: String,
    loop_contract_id: String,
    loop_contract_hash: String,
    policy_id: String,
    policy_version: String,
    policy_hash: String,
    acknowledgement_id: String,
    presentation: PolicyPresentationReference,
    presentation_acknowledgement_id: String,
    evidence_manifest_hash: String,
    change_summary_hash: String,
    reviewer_result_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ProjectionDescriptor {
    path: String,
    hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AcceptanceIntentProjection {
    acceptance: ProjectionDescriptor,
    knowledge: Option<ProjectionDescriptor>,
    candidate_title: Option<String>,
    candidate_body: Option<String>,
}

struct PreparedAcceptance {
    intent_id: AcceptanceWriteIntentId,
    acceptance_id: AcceptanceId,
    candidate_id: Option<KnowledgeCandidateId>,
    project_root: PathBuf,
    decision: AcceptanceIntentDecision,
    expected: AcceptanceExpectedState,
    projection: AcceptanceIntentProjection,
    acceptance_bytes: Vec<u8>,
    knowledge_bytes: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AcceptanceRecoveryReport {
    pub completed: usize,
    pub failed: usize,
    pub intent_integrity_issues: usize,
    pub integrity_issues: usize,
}

#[derive(Clone)]
pub struct AcceptanceService {
    db: Database,
}

impl AcceptanceService {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn decide(
        &self,
        run_id: &RunId,
        request: AcceptanceRequest,
    ) -> Result<AcceptanceRecord, AcceptanceServiceError> {
        let reason = normalized_reason(&request)?;
        if let Some(existing) =
            self.matching_committed_record(run_id, &request.decision, reason.as_deref())?
        {
            return Ok(existing);
        }

        let prepared = match self.load_intent(run_id)? {
            Some(prepared) => self.claim_matching_intent(prepared, &request.decision, &reason)?,
            None => match self.prepare_intent(run_id, &request.decision, reason.clone()) {
                Ok(prepared) => prepared,
                Err(error) => {
                    if let Some(existing) = self.matching_committed_record(
                        run_id,
                        &request.decision,
                        reason.as_deref(),
                    )? {
                        return Ok(existing);
                    }
                    let Some(prepared) = self.load_intent(run_id)? else {
                        return Err(error);
                    };
                    self.claim_matching_intent(prepared, &request.decision, &reason)?
                }
            },
        };
        let acceptance_path = prepared
            .project_root
            .join(&prepared.projection.acceptance.path);
        if let Err(error) = install_temp(
            &prepared.project_root,
            &acceptance_path,
            &prepared.acceptance_bytes,
        ) {
            let cleanup = self.remove_uncommitted_projections(&prepared);
            self.mark_intent_failed(&prepared.intent_id, &error.to_string())?;
            cleanup?;
            return Err(AcceptanceServiceError::Database(error));
        }
        if let (Some(descriptor), Some(bytes)) = (
            prepared.projection.knowledge.as_ref(),
            prepared.knowledge_bytes.as_ref(),
        ) {
            if let Err(error) = install_temp(
                &prepared.project_root,
                &prepared.project_root.join(&descriptor.path),
                bytes,
            ) {
                let cleanup = self.remove_uncommitted_projections(&prepared);
                self.mark_intent_failed(&prepared.intent_id, &error.to_string())?;
                cleanup?;
                return Err(AcceptanceServiceError::Database(error));
            }
        }
        if let Err(error) = self.commit_prepared(&prepared) {
            if let Some(existing) =
                self.matching_committed_record(run_id, &request.decision, reason.as_deref())?
            {
                return Ok(existing);
            }
            return Err(error);
        }
        AcceptanceReadRepository::new(self.db.clone())
            .find_for_run(run_id)?
            .ok_or(AcceptanceServiceError::NotFound)
    }

    fn matching_committed_record(
        &self,
        run_id: &RunId,
        decision: &AcceptanceDecisionRequest,
        reason: Option<&str>,
    ) -> Result<Option<AcceptanceRecord>, AcceptanceServiceError> {
        let Some(existing) = AcceptanceReadRepository::new(self.db.clone()).find_for_run(run_id)?
        else {
            return Ok(None);
        };
        if existing.decision != decision.as_domain() || existing.reason.as_deref() != reason {
            return Err(AcceptanceServiceError::Conflict(
                "a conflicting acceptance decision already exists for this run".to_string(),
            ));
        }
        if !self.committed_record_integrity(&existing)? {
            return Err(AcceptanceServiceError::Conflict(
                "the committed Acceptance artifacts failed integrity validation".to_string(),
            ));
        }
        Ok(Some(existing))
    }

    fn claim_matching_intent(
        &self,
        prepared: PreparedAcceptance,
        decision: &AcceptanceDecisionRequest,
        reason: &Option<String>,
    ) -> Result<PreparedAcceptance, AcceptanceServiceError> {
        if prepared.decision.decision != decision.as_str() || &prepared.decision.reason != reason {
            return Err(AcceptanceServiceError::Conflict(
                "a conflicting Acceptance write intent already exists for this run".to_string(),
            ));
        }
        self.reactivate_intent(&prepared.intent_id, &prepared.expected)?;
        Ok(prepared)
    }

    pub fn reconcile(&self) -> Result<AcceptanceRecoveryReport, AcceptanceServiceError> {
        let intents = self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, run_id FROM acceptance_write_intents
                 WHERE status = 'prepared' ORDER BY created_at, rowid",
            )?;
            let values = statement
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(values)
        })?;
        let mut report = AcceptanceRecoveryReport::default();
        for (intent_id, run_id) in intents {
            let prepared = match self.load_intent(&RunId::new(run_id)) {
                Ok(Some(prepared)) => prepared,
                Ok(None) => continue,
                Err(error) => {
                    self.mark_intent_failed_raw(&intent_id, &error.to_string())?;
                    report.failed += 1;
                    report.intent_integrity_issues += 1;
                    continue;
                }
            };
            let installed =
                verify_projection(&prepared.project_root, &prepared.projection.acceptance)
                    .and_then(|_| {
                        prepared
                            .projection
                            .knowledge
                            .as_ref()
                            .map(|projection| verify_projection(&prepared.project_root, projection))
                            .transpose()
                            .map(|_| ())
                    });
            if let Err(error) = installed {
                if self.remove_uncommitted_projections(&prepared).is_err() {
                    report.intent_integrity_issues += 1;
                }
                self.mark_intent_failed(&prepared.intent_id, &error.to_string())?;
                report.failed += 1;
                continue;
            }
            match self.commit_prepared(&prepared) {
                Ok(()) => report.completed += 1,
                Err(error) => {
                    if self.remove_uncommitted_projections(&prepared).is_err() {
                        report.intent_integrity_issues += 1;
                    }
                    self.mark_intent_failed(&prepared.intent_id, &error.to_string())?;
                    report.failed += 1;
                }
            }
        }
        report.integrity_issues = self.audit_committed_integrity()?;
        Ok(report)
    }

    fn load_intent(
        &self,
        run_id: &RunId,
    ) -> Result<Option<PreparedAcceptance>, AcceptanceServiceError> {
        let row = self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT id, acceptance_id, knowledge_candidate_id,
                            decision_json, expected_state_json, projection_json
                     FROM acceptance_write_intents WHERE run_id = ?1",
                    params![run_id.as_str()],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, Option<String>>(2)?,
                            row.get::<_, String>(3)?,
                            row.get::<_, String>(4)?,
                            row.get::<_, String>(5)?,
                        ))
                    },
                )
                .optional()
                .map_err(DbError::from)
        })?;
        let Some((intent_id, acceptance_id, candidate_id, decision, expected, projection)) = row
        else {
            return Ok(None);
        };
        let decision: AcceptanceIntentDecision =
            serde_json::from_str(&decision).map_err(DbError::from)?;
        let expected: AcceptanceExpectedState =
            serde_json::from_str(&expected).map_err(DbError::from)?;
        let projection: AcceptanceIntentProjection =
            serde_json::from_str(&projection).map_err(DbError::from)?;
        let acceptance_id = AcceptanceId::new(acceptance_id);
        let candidate_id = candidate_id.map(KnowledgeCandidateId::new);
        let (acceptance_bytes, knowledge_bytes) = render_prepared_bytes(
            &acceptance_id,
            candidate_id.as_ref(),
            &decision,
            &expected,
            &projection,
        );
        let prepared = PreparedAcceptance {
            intent_id: AcceptanceWriteIntentId::new(intent_id),
            acceptance_id,
            candidate_id,
            project_root: self.project_root(&expected.project_id)?,
            decision,
            expected,
            projection,
            acceptance_bytes,
            knowledge_bytes,
        };
        validate_prepared(&prepared)?;
        Ok(Some(prepared))
    }

    fn reactivate_intent(
        &self,
        intent_id: &AcceptanceWriteIntentId,
        expected: &AcceptanceExpectedState,
    ) -> Result<(), AcceptanceServiceError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            revalidate_in_transaction(&transaction, expected)?;
            let changed = transaction.execute(
                "UPDATE acceptance_write_intents
                 SET status = 'prepared', failure_reason = NULL,
                     updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?1 AND status IN ('prepared', 'failed')",
                params![intent_id.as_str()],
            )?;
            if changed != 1 {
                return Err(DbError::ContextMismatch);
            }
            transaction.commit()?;
            Ok(())
        })?;
        Ok(())
    }

    fn prepare_intent(
        &self,
        run_id: &RunId,
        decision: &AcceptanceDecisionRequest,
        reason: Option<String>,
    ) -> Result<PreparedAcceptance, AcceptanceServiceError> {
        let task_id = self.task_id_for_run(run_id)?;
        let evidence = EvidenceService::new(self.db.clone()).task_evidence(&task_id)?;
        validate_evidence(run_id, &evidence)?;
        let run = evidence.run.as_ref().ok_or_else(|| {
            AcceptanceServiceError::Conflict("the run does not exist".to_string())
        })?;
        let loop_contract_hash = evidence
            .bindings
            .loop_contract_hash
            .clone()
            .ok_or_else(|| {
                AcceptanceServiceError::Conflict("loop contract is missing".to_string())
            })?;
        let acknowledgement_id = evidence
            .acceptance_policy
            .acknowledgement_id
            .clone()
            .ok_or_else(|| {
                AcceptanceServiceError::Conflict(
                    "the exact Acceptance policy has not been acknowledged".to_string(),
                )
            })?;
        let presentation_acknowledgement_id = evidence
            .acceptance_policy
            .presentation_acknowledgement_id
            .clone()
            .ok_or_else(|| {
                AcceptanceServiceError::Conflict(
                    "the exact Chinese Acceptance policy presentation has not been acknowledged"
                        .to_string(),
                )
            })?;
        let manifest_hash = artifact_hash(&evidence, "evidence_manifest")?;
        let change_summary_hash = artifact_hash(&evidence, "change_summary")?;
        let reviewer_result_hash = artifact_hash(&evidence, "reviewer")?;
        let project_id = self.project_id_for_task(&task_id)?;
        let project_root = self.project_root(&project_id)?;
        let (change_summary, reviewer) = if matches!(decision, AcceptanceDecisionRequest::Accepted)
        {
            (
                Some(artifact_text(
                    &project_root,
                    &evidence,
                    "change_summary",
                    &format!(
                        ".ai-dev/changes/{}/{}/change-summary.md",
                        evidence.task.id, run.id
                    ),
                )?),
                Some(artifact_text(
                    &project_root,
                    &evidence,
                    "reviewer",
                    &format!(
                        ".ai-dev/evidence/{}/{}/reviewer.md",
                        evidence.task.id, run.id
                    ),
                )?),
            )
        } else {
            (None, None)
        };
        let created_at = self.database_timestamp()?;
        let acceptance_id = AcceptanceId::generate();
        let candidate_id = matches!(decision, AcceptanceDecisionRequest::Accepted)
            .then(KnowledgeCandidateId::generate);
        let expected = AcceptanceExpectedState {
            project_id,
            demand_id: evidence.demand.id.clone(),
            task_id: evidence.task.id.clone(),
            run_id: run.id.clone(),
            demand_status: "awaiting_acceptance".to_string(),
            task_status: "passed".to_string(),
            run_status: "passed".to_string(),
            source_snapshot_id: run.source_snapshot_id.clone(),
            source_snapshot_hash: run.source_snapshot_hash.clone(),
            task_context_hash: run.task_context_hash.clone(),
            loop_contract_id: run.loop_contract_id.clone(),
            loop_contract_hash,
            policy_id: evidence.acceptance_policy.policy_id.clone(),
            policy_version: evidence.acceptance_policy.version.clone(),
            policy_hash: evidence.acceptance_policy.content_hash.clone(),
            acknowledgement_id,
            presentation: evidence.acceptance_policy.presentation.clone(),
            presentation_acknowledgement_id,
            evidence_manifest_hash: manifest_hash,
            change_summary_hash,
            reviewer_result_hash,
        };
        let decision_payload = AcceptanceIntentDecision {
            decision: decision.as_str().to_string(),
            reason,
            created_at,
        };
        let acceptance_path = format!(
            ".ai-dev/acceptance/{}/{}.md",
            expected.demand_id, acceptance_id
        );
        let candidate_title = candidate_id
            .as_ref()
            .map(|_| format!("Accepted learning: {}", evidence.task.title));
        let candidate_body = candidate_id.as_ref().map(|_| {
            format!(
                "Accepted change summary:\n\n{}\n\nIndependent Checker review:\n\n{}\n\n## Evidence References\n\n- Manifest: `.ai-dev/evidence/{}/{}/manifest.json` (`{}`)\n- Change summary: `.ai-dev/changes/{}/{}/change-summary.md` (`{}`)\n- Reviewer result: `.ai-dev/evidence/{}/{}/reviewer.md` (`{}`)",
                change_summary.as_deref().unwrap_or_default().trim(),
                reviewer.as_deref().unwrap_or_default().trim(),
                expected.task_id,
                expected.run_id,
                expected.evidence_manifest_hash,
                expected.task_id,
                expected.run_id,
                expected.change_summary_hash,
                expected.task_id,
                expected.run_id,
                expected.reviewer_result_hash,
            )
        });
        let knowledge_path = candidate_id
            .as_ref()
            .map(|candidate_id| format!(".ai-dev/knowledge/candidates/{candidate_id}.md"));
        let acceptance_bytes = render_acceptance(&AcceptanceProjection {
            acceptance_id: acceptance_id.as_str(),
            project_id: &expected.project_id,
            demand_id: &expected.demand_id,
            task_id: &expected.task_id,
            run_id: &expected.run_id,
            decision: &decision_payload.decision,
            reason: decision_payload.reason.as_deref(),
            policy_id: &expected.policy_id,
            policy_version: &expected.policy_version,
            policy_hash: &expected.policy_hash,
            acknowledgement_id: &expected.acknowledgement_id,
            presentation: Some(&expected.presentation),
            presentation_acknowledgement_id: Some(&expected.presentation_acknowledgement_id),
            source_snapshot_id: &expected.source_snapshot_id,
            source_snapshot_hash: &expected.source_snapshot_hash,
            task_context_hash: &expected.task_context_hash,
            loop_contract_id: &expected.loop_contract_id,
            loop_contract_hash: &expected.loop_contract_hash,
            evidence_manifest_hash: &expected.evidence_manifest_hash,
            change_summary_hash: &expected.change_summary_hash,
            reviewer_result_hash: &expected.reviewer_result_hash,
            knowledge_candidate_id: candidate_id.as_ref().map(|id| id.as_str()),
            created_at: &decision_payload.created_at,
        });
        let knowledge_bytes = match (
            candidate_id.as_ref(),
            candidate_title.as_deref(),
            candidate_body.as_deref(),
        ) {
            (Some(candidate_id), Some(title), Some(body)) => {
                Some(render_knowledge(&KnowledgeProjection {
                    candidate_id: candidate_id.as_str(),
                    acceptance_id: acceptance_id.as_str(),
                    project_id: &expected.project_id,
                    demand_id: &expected.demand_id,
                    task_id: &expected.task_id,
                    run_id: &expected.run_id,
                    title,
                    body,
                    created_at: &decision_payload.created_at,
                }))
            }
            _ => None,
        };
        let projection = AcceptanceIntentProjection {
            acceptance: ProjectionDescriptor {
                path: acceptance_path,
                hash: sha256(&acceptance_bytes),
            },
            knowledge: knowledge_path
                .zip(knowledge_bytes.as_ref())
                .map(|(path, bytes)| ProjectionDescriptor {
                    path,
                    hash: sha256(bytes),
                }),
            candidate_title,
            candidate_body,
        };
        let intent_id = AcceptanceWriteIntentId::generate();
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            revalidate_in_transaction(&transaction, &expected)?;
            transaction.execute(
                "INSERT INTO acceptance_write_intents
                 (id, acceptance_id, knowledge_candidate_id, run_id, decision_json,
                  expected_state_json, projection_json, status)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'prepared')",
                params![
                    intent_id.as_str(),
                    acceptance_id.as_str(),
                    candidate_id.as_ref().map(|id| id.as_str()),
                    run_id.as_str(),
                    serde_json::to_string(&decision_payload)?,
                    serde_json::to_string(&expected)?,
                    serde_json::to_string(&projection)?,
                ],
            )?;
            transaction.commit()?;
            Ok(())
        })?;
        Ok(PreparedAcceptance {
            intent_id,
            acceptance_id,
            candidate_id,
            project_root,
            decision: decision_payload,
            expected,
            projection,
            acceptance_bytes,
            knowledge_bytes,
        })
    }

    fn commit_prepared(&self, prepared: &PreparedAcceptance) -> Result<(), AcceptanceServiceError> {
        verify_projection(&prepared.project_root, &prepared.projection.acceptance)?;
        if let Some(projection) = &prepared.projection.knowledge {
            verify_projection(&prepared.project_root, projection)?;
        }
        self.revalidate_evidence_hashes(prepared)?;
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            verify_projection(&prepared.project_root, &prepared.projection.acceptance)
                .map_err(acceptance_error_as_db)?;
            if let Some(projection) = &prepared.projection.knowledge {
                verify_projection(&prepared.project_root, projection)
                    .map_err(acceptance_error_as_db)?;
            }
            revalidate_in_transaction(&transaction, &prepared.expected)?;
            let intent_exists = transaction.query_row(
                "SELECT EXISTS(SELECT 1 FROM acceptance_write_intents
                  WHERE id = ?1 AND status = 'prepared')",
                params![prepared.intent_id.as_str()],
                |row| row.get::<_, bool>(0),
            )?;
            if !intent_exists {
                return Err(DbError::ContextMismatch);
            }
            if let Some(candidate_id) = &prepared.candidate_id {
                transaction.execute(
                    "INSERT INTO knowledge_candidates
                     (id, project_id, demand_id, task_id, title, body, status,
                      source_kind, metadata_json, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'suggested', 'acceptance', ?7, ?8)",
                    params![
                        candidate_id.as_str(),
                        prepared.expected.project_id,
                        prepared.expected.demand_id,
                        prepared.expected.task_id,
                        prepared.projection.candidate_title,
                        prepared.projection.candidate_body,
                        serde_json::to_string(&json!({
                            "run_id": prepared.expected.run_id,
                            "acceptance_id": prepared.acceptance_id,
                            "record_path": prepared.projection.knowledge.as_ref().map(|p| &p.path),
                            "record_hash": prepared.projection.knowledge.as_ref().map(|p| &p.hash),
                        }))?,
                        prepared.decision.created_at,
                    ],
                )?;
            }
            transaction.execute(
                "INSERT INTO acceptance_records
                 (id, project_id, demand_id, task_id, run_id, policy_id, policy_version,
                  policy_hash, policy_acknowledgement_id, presentation_locale,
                  presentation_version, presentation_hash, presentation_acknowledgement_id,
                  decision, reason,
                  source_snapshot_id, source_snapshot_hash, task_context_hash,
                  loop_contract_id, loop_contract_hash, evidence_manifest_hash,
                  change_summary_hash, reviewer_result_hash, knowledge_candidate_id,
                  record_path, record_hash, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13,
                         ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25,
                         ?26, ?27)",
                params![
                    prepared.acceptance_id.as_str(),
                    prepared.expected.project_id,
                    prepared.expected.demand_id,
                    prepared.expected.task_id,
                    prepared.expected.run_id,
                    prepared.expected.policy_id,
                    prepared.expected.policy_version,
                    prepared.expected.policy_hash,
                    prepared.expected.acknowledgement_id,
                    prepared.expected.presentation.locale,
                    prepared.expected.presentation.presentation_version,
                    prepared.expected.presentation.presentation_hash,
                    prepared.expected.presentation_acknowledgement_id,
                    prepared.decision.decision,
                    prepared.decision.reason,
                    prepared.expected.source_snapshot_id,
                    prepared.expected.source_snapshot_hash,
                    prepared.expected.task_context_hash,
                    prepared.expected.loop_contract_id,
                    prepared.expected.loop_contract_hash,
                    prepared.expected.evidence_manifest_hash,
                    prepared.expected.change_summary_hash,
                    prepared.expected.reviewer_result_hash,
                    prepared.candidate_id.as_ref().map(|id| id.as_str()),
                    prepared.projection.acceptance.path,
                    prepared.projection.acceptance.hash,
                    prepared.decision.created_at,
                ],
            )?;
            let demand_next = if prepared.decision.decision == "accepted" {
                "accepted"
            } else {
                "change_requested"
            };
            let demand_changed = transaction.execute(
                "UPDATE demands SET status = ?1, updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?2 AND status = 'awaiting_acceptance'",
                params![demand_next, prepared.expected.demand_id],
            )?;
            if demand_changed != 1 {
                return Err(DbError::InvalidStateTransition);
            }
            if prepared.decision.decision == "change_requested" {
                let task_changed = transaction.execute(
                    "UPDATE internal_tasks SET status = 'change_requested',
                     updated_at = CURRENT_TIMESTAMP
                     WHERE id = ?1 AND status = 'passed'",
                    params![prepared.expected.task_id],
                )?;
                if task_changed != 1 {
                    return Err(DbError::InvalidStateTransition);
                }
            }
            transaction.execute(
                "DELETE FROM acceptance_write_intents WHERE id = ?1",
                params![prepared.intent_id.as_str()],
            )?;
            transaction.commit()?;
            Ok(())
        })?;
        Ok(())
    }

    fn revalidate_evidence_hashes(
        &self,
        prepared: &PreparedAcceptance,
    ) -> Result<(), AcceptanceServiceError> {
        let task_id = TaskId::new(&prepared.expected.task_id);
        let run_id = RunId::new(&prepared.expected.run_id);
        let evidence = EvidenceService::new(self.db.clone()).task_evidence(&task_id)?;
        validate_evidence(&run_id, &evidence)?;
        let run = evidence.run.as_ref().ok_or_else(|| {
            AcceptanceServiceError::Conflict("the run is not available".to_string())
        })?;
        let unchanged = run.source_snapshot_id == prepared.expected.source_snapshot_id
            && run.source_snapshot_hash == prepared.expected.source_snapshot_hash
            && run.task_context_hash == prepared.expected.task_context_hash
            && run.loop_contract_id == prepared.expected.loop_contract_id
            && evidence.bindings.loop_contract_hash.as_deref()
                == Some(prepared.expected.loop_contract_hash.as_str())
            && evidence.acceptance_policy.policy_id == prepared.expected.policy_id
            && evidence.acceptance_policy.version == prepared.expected.policy_version
            && evidence.acceptance_policy.content_hash == prepared.expected.policy_hash
            && evidence.acceptance_policy.acknowledgement_id.as_deref()
                == Some(prepared.expected.acknowledgement_id.as_str())
            && evidence.acceptance_policy.presentation == prepared.expected.presentation
            && evidence
                .acceptance_policy
                .presentation_acknowledgement_id
                .as_deref()
                == Some(prepared.expected.presentation_acknowledgement_id.as_str())
            && artifact_hash(&evidence, "evidence_manifest")?
                == prepared.expected.evidence_manifest_hash
            && artifact_hash(&evidence, "change_summary")? == prepared.expected.change_summary_hash
            && artifact_hash(&evidence, "reviewer")? == prepared.expected.reviewer_result_hash;
        if !unchanged {
            return Err(AcceptanceServiceError::Conflict(
                "the source evidence changed after Acceptance intent preparation".to_string(),
            ));
        }
        Ok(())
    }

    fn remove_uncommitted_projections(
        &self,
        prepared: &PreparedAcceptance,
    ) -> Result<(), AcceptanceServiceError> {
        validate_prepared(prepared)?;
        let (acceptance_committed, candidate_committed) =
            self.db.with_connection(|connection| {
                connection
                    .query_row(
                        "SELECT
                       EXISTS(SELECT 1 FROM acceptance_records WHERE id = ?1),
                       EXISTS(SELECT 1 FROM knowledge_candidates WHERE id = ?2)",
                        params![
                            prepared.acceptance_id.as_str(),
                            prepared.candidate_id.as_ref().map(|id| id.as_str())
                        ],
                        |row| Ok((row.get::<_, bool>(0)?, row.get::<_, bool>(1)?)),
                    )
                    .map_err(DbError::from)
            })?;
        if !acceptance_committed {
            remove(
                &prepared.project_root,
                &prepared
                    .project_root
                    .join(&prepared.projection.acceptance.path),
            )?;
        }
        if !candidate_committed {
            if let Some(projection) = &prepared.projection.knowledge {
                remove(
                    &prepared.project_root,
                    &prepared.project_root.join(&projection.path),
                )?;
            }
        }
        Ok(())
    }

    fn task_id_for_run(&self, run_id: &RunId) -> Result<TaskId, AcceptanceServiceError> {
        self.db
            .with_connection(|connection| {
                connection
                    .query_row(
                        "SELECT task_id FROM runs WHERE id = ?1",
                        params![run_id.as_str()],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()?
                    .map(TaskId::new)
                    .ok_or(DbError::NotFound)
            })
            .map_err(|error| match error {
                DbError::NotFound => AcceptanceServiceError::NotFound,
                error => AcceptanceServiceError::Database(error),
            })
    }

    fn project_id_for_task(&self, task_id: &TaskId) -> Result<String, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT project_id FROM internal_tasks WHERE id = ?1",
                    params![task_id.as_str()],
                    |row| row.get(0),
                )
                .map_err(DbError::from)
        })
    }

    fn project_root(&self, project_id: &str) -> Result<PathBuf, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT root_path FROM projects WHERE id = ?1",
                    params![project_id],
                    |row| row.get::<_, String>(0),
                )
                .map(PathBuf::from)
                .map_err(DbError::from)
        })
    }

    fn database_timestamp(&self) -> Result<String, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row("SELECT CURRENT_TIMESTAMP", [], |row| row.get(0))
                .map_err(DbError::from)
        })
    }

    fn mark_intent_failed(
        &self,
        intent_id: &AcceptanceWriteIntentId,
        reason: &str,
    ) -> Result<(), DbError> {
        self.mark_intent_failed_raw(intent_id.as_str(), reason)
    }

    fn mark_intent_failed_raw(&self, intent_id: &str, reason: &str) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            connection.execute(
                "UPDATE acceptance_write_intents
                 SET status = 'failed', failure_reason = ?1, updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?2 AND status = 'prepared'",
                params![reason, intent_id],
            )?;
            Ok(())
        })
    }

    fn audit_committed_integrity(&self) -> Result<usize, AcceptanceServiceError> {
        let mut issues = 0;
        for record in AcceptanceReadRepository::new(self.db.clone()).list_all()? {
            if !self.committed_record_integrity(&record)? {
                issues += 1;
            }
        }
        Ok(issues)
    }

    fn committed_record_integrity(
        &self,
        record: &AcceptanceRecord,
    ) -> Result<bool, AcceptanceServiceError> {
        let Some(root) = self.committed_record_root_if_bound(record)? else {
            return Ok(false);
        };
        let completion = match EvidenceService::new(self.db.clone()).integrity_check(&record.run_id)
        {
            Ok(completion) => completion,
            Err(_) => return Ok(false),
        };
        if completion.manifest_hash != record.evidence_manifest_hash {
            return Ok(false);
        }
        let manifest_bytes = match read(&root, &root.join(&completion.manifest_path)) {
            Ok(bytes) => bytes,
            Err(_) => return Ok(false),
        };
        if sha256(&manifest_bytes) != record.evidence_manifest_hash {
            return Ok(false);
        }
        let manifest: CompletionManifest = match serde_json::from_slice(&manifest_bytes) {
            Ok(manifest) => manifest,
            Err(_) => return Ok(false),
        };
        if manifest.run_id != record.run_id.as_str()
            || manifest.task_id != record.task_id.as_str()
            || manifest.source_snapshot_id != record.source_snapshot_id.as_str()
            || manifest.source_snapshot_hash != record.source_snapshot_hash
            || manifest.task_context_hash != record.task_context_hash
            || manifest.loop_contract_id != record.loop_contract_id.as_str()
            || manifest.loop_contract_hash != record.loop_contract_hash
        {
            return Ok(false);
        }
        let mut change_summary_valid = false;
        let mut reviewer_valid = false;
        for artifact in &manifest.artifacts {
            let bytes = match read(&root, &root.join(&artifact.path)) {
                Ok(bytes) => bytes,
                Err(_) => return Ok(false),
            };
            let actual_hash = sha256(&bytes);
            if actual_hash != artifact.sha256 {
                return Ok(false);
            }
            match artifact.kind.as_str() {
                "change_summary" => {
                    change_summary_valid = actual_hash == record.change_summary_hash;
                }
                "reviewer" => {
                    reviewer_valid = actual_hash == record.reviewer_result_hash;
                }
                _ => {}
            }
        }
        if !change_summary_valid || !reviewer_valid {
            return Ok(false);
        }
        let expected_record_path =
            format!(".ai-dev/acceptance/{}/{}.md", record.demand_id, record.id);
        let rendered_record = render_acceptance(&AcceptanceProjection {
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
        if record.record_path != expected_record_path
            || sha256(&rendered_record) != record.record_hash
            || verify_projection(
                &root,
                &ProjectionDescriptor {
                    path: record.record_path.clone(),
                    hash: record.record_hash.clone(),
                },
            )
            .is_err()
        {
            return Ok(false);
        }
        match (&record.decision, &record.knowledge_candidate_id) {
            (AcceptanceDecision::Accepted, Some(candidate_id)) => {
                let Some(candidate) =
                    KnowledgeReadRepository::new(self.db.clone()).find_candidate(candidate_id)?
                else {
                    return Ok(false);
                };
                let feedback =
                    KnowledgeReadRepository::new(self.db.clone()).find_feedback(candidate_id)?;
                Ok(committed_candidate_integrity(
                    &self.db,
                    &root,
                    record,
                    &candidate,
                    feedback.as_ref(),
                ))
            }
            (AcceptanceDecision::ChangeRequested, None) => Ok(record
                .reason
                .as_deref()
                .is_some_and(|reason| !reason.trim().is_empty())),
            _ => Ok(false),
        }
    }

    fn committed_record_root_if_bound(
        &self,
        record: &AcceptanceRecord,
    ) -> Result<Option<PathBuf>, AcceptanceServiceError> {
        self.db
            .with_connection(|connection| {
                connection
                    .query_row(
                        "SELECT p.root_path
                         FROM runs r
                         JOIN internal_tasks t ON t.id = r.task_id
                         JOIN projects p ON p.id = t.project_id
                         JOIN project_policy_acknowledgements a ON a.id = ?1
                         LEFT JOIN project_policy_presentation_acknowledgements pa
                           ON pa.id = ?13
                         WHERE r.id = ?2 AND r.task_id = ?3 AND r.status = 'passed'
                           AND t.project_id = ?4 AND t.demand_id = ?5
                           AND r.source_snapshot_id = ?6 AND r.source_snapshot_hash = ?7
                           AND r.task_context_hash = ?8 AND r.loop_contract_id = ?9
                           AND a.project_id = ?4 AND a.policy_id = ?10
                           AND a.policy_version = ?11 AND a.policy_hash = ?12
                           AND (
                             (?13 IS NULL AND ?14 IS NULL AND ?15 IS NULL AND ?16 IS NULL)
                             OR (
                               pa.project_id = ?4 AND pa.policy_id = ?10
                               AND pa.policy_version = ?11 AND pa.policy_hash = ?12
                               AND pa.locale = ?14 AND pa.presentation_version = ?15
                               AND pa.presentation_hash = ?16
                             )
                           )",
                        params![
                            record.policy_acknowledgement_id.as_str(),
                            record.run_id.as_str(),
                            record.task_id.as_str(),
                            record.project_id.as_str(),
                            record.demand_id.as_str(),
                            record.source_snapshot_id.as_str(),
                            record.source_snapshot_hash,
                            record.task_context_hash,
                            record.loop_contract_id.as_str(),
                            record.policy.policy_id,
                            record.policy.version,
                            record.policy.content_hash,
                            record
                                .presentation_acknowledgement_id
                                .as_ref()
                                .map(|id| id.as_str()),
                            record
                                .presentation
                                .as_ref()
                                .map(|value| value.locale.as_str()),
                            record
                                .presentation
                                .as_ref()
                                .map(|value| value.presentation_version.as_str()),
                            record
                                .presentation
                                .as_ref()
                                .map(|value| value.presentation_hash.as_str()),
                        ],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()
                    .map(|root| root.map(PathBuf::from))
                    .map_err(DbError::from)
            })
            .map_err(AcceptanceServiceError::from)
    }
}

fn committed_candidate_integrity(
    db: &Database,
    root: &Path,
    record: &AcceptanceRecord,
    candidate: &KnowledgeCandidateRecord,
    feedback: Option<&crate::db::repositories::KnowledgeFeedbackRecord>,
) -> bool {
    let expected_path = format!(".ai-dev/knowledge/candidates/{}.md", candidate.id);
    let path = candidate
        .metadata
        .get("record_path")
        .and_then(|value| value.as_str());
    let hash = candidate
        .metadata
        .get("record_hash")
        .and_then(|value| value.as_str());
    candidate.project_id == record.project_id
        && candidate.demand_id.as_ref() == Some(&record.demand_id)
        && candidate.task_id.as_ref() == Some(&record.task_id)
        && candidate.source_kind == "acceptance"
        && candidate
            .metadata
            .get("run_id")
            .and_then(|value| value.as_str())
            == Some(record.run_id.as_str())
        && candidate
            .metadata
            .get("acceptance_id")
            .and_then(|value| value.as_str())
            == Some(record.id.as_str())
        && path == Some(expected_path.as_str())
        && hash.is_some_and(|hash| {
            projection_integrity(db, candidate, feedback).unwrap_or(false)
                && verify_projection(
                    root,
                    &ProjectionDescriptor {
                        path: expected_path,
                        hash: hash.to_string(),
                    },
                )
                .is_ok()
        })
}

fn render_prepared_bytes(
    acceptance_id: &AcceptanceId,
    candidate_id: Option<&KnowledgeCandidateId>,
    decision: &AcceptanceIntentDecision,
    expected: &AcceptanceExpectedState,
    projection: &AcceptanceIntentProjection,
) -> (Vec<u8>, Option<Vec<u8>>) {
    let acceptance_bytes = render_acceptance(&AcceptanceProjection {
        acceptance_id: acceptance_id.as_str(),
        project_id: &expected.project_id,
        demand_id: &expected.demand_id,
        task_id: &expected.task_id,
        run_id: &expected.run_id,
        decision: &decision.decision,
        reason: decision.reason.as_deref(),
        policy_id: &expected.policy_id,
        policy_version: &expected.policy_version,
        policy_hash: &expected.policy_hash,
        acknowledgement_id: &expected.acknowledgement_id,
        presentation: Some(&expected.presentation),
        presentation_acknowledgement_id: Some(&expected.presentation_acknowledgement_id),
        source_snapshot_id: &expected.source_snapshot_id,
        source_snapshot_hash: &expected.source_snapshot_hash,
        task_context_hash: &expected.task_context_hash,
        loop_contract_id: &expected.loop_contract_id,
        loop_contract_hash: &expected.loop_contract_hash,
        evidence_manifest_hash: &expected.evidence_manifest_hash,
        change_summary_hash: &expected.change_summary_hash,
        reviewer_result_hash: &expected.reviewer_result_hash,
        knowledge_candidate_id: candidate_id.map(|id| id.as_str()),
        created_at: &decision.created_at,
    });
    let knowledge_bytes = match (
        candidate_id,
        projection.candidate_title.as_deref(),
        projection.candidate_body.as_deref(),
    ) {
        (Some(candidate_id), Some(title), Some(body)) => {
            Some(render_knowledge(&KnowledgeProjection {
                candidate_id: candidate_id.as_str(),
                acceptance_id: acceptance_id.as_str(),
                project_id: &expected.project_id,
                demand_id: &expected.demand_id,
                task_id: &expected.task_id,
                run_id: &expected.run_id,
                title,
                body,
                created_at: &decision.created_at,
            }))
        }
        _ => None,
    };
    (acceptance_bytes, knowledge_bytes)
}

fn validate_prepared(prepared: &PreparedAcceptance) -> Result<(), AcceptanceServiceError> {
    for component in [
        prepared.acceptance_id.as_str(),
        prepared.expected.demand_id.as_str(),
        prepared.expected.project_id.as_str(),
        prepared.expected.task_id.as_str(),
        prepared.expected.run_id.as_str(),
    ] {
        validate_path_component(component)?;
    }
    let expected_acceptance_path = format!(
        ".ai-dev/acceptance/{}/{}.md",
        prepared.expected.demand_id, prepared.acceptance_id
    );
    if prepared.projection.acceptance.path != expected_acceptance_path
        || prepared.projection.acceptance.hash != sha256(&prepared.acceptance_bytes)
    {
        return Err(AcceptanceServiceError::Conflict(
            "the prepared Acceptance projection descriptor is invalid".to_string(),
        ));
    }
    match prepared.decision.decision.as_str() {
        "accepted"
            if prepared.candidate_id.is_some()
                && prepared.projection.candidate_title.is_some()
                && prepared.projection.candidate_body.is_some() => {}
        "change_requested"
            if prepared.candidate_id.is_none()
                && prepared.projection.candidate_title.is_none()
                && prepared.projection.candidate_body.is_none()
                && prepared
                    .decision
                    .reason
                    .as_deref()
                    .is_some_and(|reason| !reason.trim().is_empty()) => {}
        _ => {
            return Err(AcceptanceServiceError::Conflict(
                "the prepared Acceptance decision payload is inconsistent".to_string(),
            ));
        }
    }
    match (
        prepared.candidate_id.as_ref(),
        prepared.projection.knowledge.as_ref(),
        prepared.knowledge_bytes.as_ref(),
    ) {
        (Some(candidate_id), Some(projection), Some(bytes)) => {
            validate_path_component(candidate_id.as_str())?;
            let expected_path =
                format!(".ai-dev/knowledge/candidates/{}.md", candidate_id.as_str());
            if projection.path != expected_path || projection.hash != sha256(bytes) {
                return Err(AcceptanceServiceError::Conflict(
                    "the prepared knowledge projection descriptor is invalid".to_string(),
                ));
            }
        }
        (None, None, None) => {}
        _ => {
            return Err(AcceptanceServiceError::Conflict(
                "the prepared knowledge projection is inconsistent".to_string(),
            ));
        }
    }
    Ok(())
}

fn validate_path_component(component: &str) -> Result<(), AcceptanceServiceError> {
    let mut components = Path::new(component).components();
    if component.is_empty()
        || component.contains('\\')
        || !matches!(components.next(), Some(std::path::Component::Normal(_)))
        || components.next().is_some()
    {
        return Err(AcceptanceServiceError::Conflict(
            "the prepared Acceptance intent contains an invalid identifier".to_string(),
        ));
    }
    Ok(())
}

fn normalized_reason(
    request: &AcceptanceRequest,
) -> Result<Option<String>, AcceptanceServiceError> {
    let reason = request
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|reason| !reason.is_empty())
        .map(ToString::to_string);
    if matches!(request.decision, AcceptanceDecisionRequest::ChangeRequested) && reason.is_none() {
        return Err(AcceptanceServiceError::Unprocessable(
            "change_requested requires a non-empty reason".to_string(),
        ));
    }
    Ok(reason)
}

fn validate_evidence(
    run_id: &RunId,
    evidence: &TaskEvidence,
) -> Result<(), AcceptanceServiceError> {
    let run = evidence
        .run
        .as_ref()
        .ok_or_else(|| AcceptanceServiceError::Conflict("the run is not available".to_string()))?;
    if run.id != run_id.as_str()
        || run.status != "passed"
        || evidence.task.status != "passed"
        || evidence.demand.status != "awaiting_acceptance"
        || !evidence.bindings.current
        || evidence.completion_integrity.status != "valid"
    {
        return Err(AcceptanceServiceError::Conflict(
            "the latest passed evidence chain is not acceptance-ready".to_string(),
        ));
    }
    if !evidence.acceptance_policy.acknowledged {
        return Err(AcceptanceServiceError::Conflict(
            "the exact Acceptance policy has not been acknowledged".to_string(),
        ));
    }
    if !evidence.acceptance_policy.presentation_acknowledged {
        return Err(AcceptanceServiceError::Conflict(
            "the exact Chinese Acceptance policy presentation has not been acknowledged"
                .to_string(),
        ));
    }
    Ok(())
}

fn artifact_hash(evidence: &TaskEvidence, kind: &str) -> Result<String, AcceptanceServiceError> {
    evidence
        .artifacts
        .iter()
        .find(|artifact| artifact.kind == kind && artifact.integrity == "valid")
        .and_then(|artifact| artifact.actual_hash.clone())
        .ok_or_else(|| {
            AcceptanceServiceError::Conflict(format!("required {kind} artifact is incomplete"))
        })
}

fn artifact_text(
    project_root: &Path,
    evidence: &TaskEvidence,
    kind: &str,
    expected_path: &str,
) -> Result<String, AcceptanceServiceError> {
    let artifact = evidence
        .artifacts
        .iter()
        .find(|artifact| {
            artifact.kind == kind && artifact.path == expected_path && artifact.integrity == "valid"
        })
        .ok_or_else(|| {
            AcceptanceServiceError::Conflict(format!("required {kind} artifact is incomplete"))
        })?;
    let bytes = read(project_root, &project_root.join(&artifact.path))?;
    if artifact.actual_hash.as_deref() != Some(sha256(&bytes).as_str()) {
        return Err(AcceptanceServiceError::Conflict(format!(
            "required {kind} artifact changed while Acceptance was prepared"
        )));
    }
    String::from_utf8(bytes).map_err(|_| {
        AcceptanceServiceError::Conflict(format!("required {kind} artifact is not UTF-8"))
    })
}

fn revalidate_in_transaction(
    transaction: &Transaction<'_>,
    expected: &AcceptanceExpectedState,
) -> Result<(), DbError> {
    let valid = transaction.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM runs r
           JOIN internal_tasks t ON t.id = r.task_id
           JOIN demands d ON d.id = t.demand_id
           JOIN source_of_truth_snapshots s ON s.id = r.source_snapshot_id
           JOIN loop_contracts c ON c.id = r.loop_contract_id
           JOIN project_policy_acknowledgements a ON a.project_id = t.project_id
           JOIN project_policy_presentation_acknowledgements pa
             ON pa.project_id = t.project_id
           WHERE r.id = ?1 AND r.task_id = ?2 AND t.project_id = ?3 AND t.demand_id = ?4
             AND r.status = ?5 AND t.status = ?6 AND d.status = ?7
             AND r.source_snapshot_id = ?8 AND r.source_snapshot_hash = ?9
             AND r.task_context_hash = ?10 AND r.loop_contract_id = ?11
             AND s.status = 'current' AND s.content_hash = ?9
             AND c.status = 'confirmed' AND c.source_snapshot_id = ?8
             AND c.source_snapshot_hash = ?9 AND c.task_context_hash = ?10
             AND t.loop_contract_id = c.id AND t.source_snapshot_id = s.id
             AND t.task_context_hash = ?10
             AND a.id = ?12 AND a.policy_id = ?13
             AND a.policy_version = ?14 AND a.policy_hash = ?15
             AND pa.id = ?16 AND pa.policy_id = ?13
             AND pa.policy_version = ?14 AND pa.policy_hash = ?15
             AND pa.locale = ?17 AND pa.presentation_version = ?18
             AND pa.presentation_hash = ?19
             AND NOT EXISTS (
               SELECT 1 FROM runs later WHERE later.task_id = r.task_id
                 AND (later.attempt > r.attempt OR
                      (later.attempt = r.attempt AND later.rowid > r.rowid))
             )
         )",
        params![
            expected.run_id,
            expected.task_id,
            expected.project_id,
            expected.demand_id,
            expected.run_status,
            expected.task_status,
            expected.demand_status,
            expected.source_snapshot_id,
            expected.source_snapshot_hash,
            expected.task_context_hash,
            expected.loop_contract_id,
            expected.acknowledgement_id,
            expected.policy_id,
            expected.policy_version,
            expected.policy_hash,
            expected.presentation_acknowledgement_id,
            expected.presentation.locale,
            expected.presentation.presentation_version,
            expected.presentation.presentation_hash,
        ],
        |row| row.get::<_, bool>(0),
    )?;
    if !valid {
        return Err(DbError::ContextMismatch);
    }
    Ok(())
}

fn verify_projection(
    project_root: &Path,
    projection: &ProjectionDescriptor,
) -> Result<(), AcceptanceServiceError> {
    let path = project_root.join(&projection.path);
    let bytes = read(project_root, &path)?;
    if sha256(&bytes) != projection.hash {
        return Err(AcceptanceServiceError::Conflict(
            "prepared Acceptance projection hash does not match".to_string(),
        ));
    }
    Ok(())
}

fn acceptance_error_as_db(error: AcceptanceServiceError) -> DbError {
    match error {
        AcceptanceServiceError::Database(error) => error,
        AcceptanceServiceError::FileSystem(error) => DbError::FileSystem(error),
        _ => DbError::ContextMismatch,
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AcceptanceServiceError {
    #[error("acceptance record was not found")]
    NotFound,
    #[error("acceptance request is invalid: {0}")]
    Unprocessable(String),
    #[error("acceptance precondition failed: {0}")]
    Conflict(String),
    #[error(transparent)]
    Database(#[from] DbError),
    #[error(transparent)]
    Evidence(#[from] EvidenceServiceError),
    #[error(transparent)]
    FileSystem(#[from] std::io::Error),
}
