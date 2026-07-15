use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::ai_dev_fs::completion_evidence::{
    canonical_manifest_bytes, render_change_summary, render_file_changes, render_reviewer, sha256,
    CompletionArtifact, CompletionManifest, ReviewerProjection,
};
use crate::ai_dev_fs::execution_context::confirmed_execution_authority_matches;
use crate::ai_dev_fs::file_transaction::{capture, install_temp, restore_all};
use crate::ai_dev_fs::snapshot::{current_projection_matches, verify_snapshot};
use crate::db::repositories::{
    AcceptanceReadRepository, DeliveryPlanRepository, KnowledgeCandidateRecord,
    KnowledgeFeedbackRecord, KnowledgeReadRepository, RunEventRepository, SourceOfTruthRepository,
};
use crate::db::{Database, DbError};
use crate::domain::acceptance::AcceptanceRecord;
use crate::domain::acceptance::ReviewerFindingSeverity;
use crate::domain::ids::{EvidenceId, RunId, SourceOfTruthSnapshotId, TaskId};
use crate::domain::policy::PolicyPresentationReference;
use crate::policies::acceptance;
use crate::policies::presentation::bundled_presentation;
use crate::services::knowledge_service::projection_integrity;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionEvidenceResult {
    pub manifest_path: String,
    pub manifest_hash: String,
    pub change_summary_path: String,
    pub reviewer_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PassedRunIntegrityIssue {
    pub run_id: RunId,
    pub reason: String,
}

#[derive(Debug, thiserror::Error)]
pub enum EvidenceServiceError {
    #[error(transparent)]
    Database(#[from] DbError),
    #[error(transparent)]
    FileSystem(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("completion evidence integrity check failed: {0}")]
    Integrity(String),
    #[error("run is not an evidence-finalizable passed candidate")]
    CandidateNotFinalizable,
    #[error("task was not found")]
    TaskNotFound,
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskEvidence {
    pub task: TaskEvidenceTask,
    pub demand: TaskEvidenceDemand,
    pub run: Option<TaskEvidenceRun>,
    pub bindings: TaskEvidenceBindings,
    pub completion_integrity: CompletionIntegrity,
    pub iterations: Vec<TaskEvidenceIteration>,
    pub evidence_items: Vec<TaskEvidenceItem>,
    pub artifacts: Vec<TaskEvidenceArtifact>,
    pub acceptance_policy: AcceptancePolicyEvidence,
    pub acceptance: Option<AcceptanceRecord>,
    pub acceptance_integrity: RecordIntegrity,
    pub knowledge_candidate: Option<KnowledgeCandidateRecord>,
    pub knowledge_candidate_integrity: RecordIntegrity,
    pub feedback: Option<KnowledgeFeedbackRecord>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskEvidenceTask {
    pub id: String,
    pub title: String,
    pub body: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskEvidenceDemand {
    pub id: String,
    pub title: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskEvidenceRun {
    pub id: String,
    pub status: String,
    pub attempt: i64,
    pub adapter_kind: String,
    pub loop_contract_id: String,
    pub source_snapshot_id: String,
    pub source_snapshot_hash: String,
    pub task_context_hash: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub stop_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskEvidenceBindings {
    pub current: bool,
    pub source_of_truth_integrity: bool,
    pub execution_authority_integrity: bool,
    pub snapshot_id: String,
    pub snapshot_hash: String,
    pub snapshot_hash_matches: bool,
    pub loop_contract_id: Option<String>,
    pub loop_contract_hash: Option<String>,
    pub contract_binding_matches: bool,
    pub run_binding_matches: bool,
    pub task_context_hash: String,
    pub task_context_matches: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CompletionIntegrity {
    pub status: String,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskEvidenceIteration {
    pub id: String,
    pub sequence: i64,
    pub status: String,
    pub observed_state_hash: String,
    pub result: Option<Value>,
    pub verification: Option<Value>,
    pub reviewer: Option<Value>,
    pub disposition: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskEvidenceItem {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub status: String,
    pub command: Option<String>,
    pub artifact_path: Option<String>,
    pub summary: String,
    pub metadata: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskEvidenceArtifact {
    pub kind: String,
    pub path: String,
    pub expected_hash: Option<String>,
    pub actual_hash: Option<String>,
    pub integrity: String,
    pub content: Option<String>,
    pub content_truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecordIntegrity {
    pub status: String,
    pub reason: Option<String>,
    pub artifact: Option<TaskEvidenceArtifact>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AcceptancePolicyEvidence {
    pub policy_id: String,
    pub version: String,
    pub content_hash: String,
    pub acknowledged: bool,
    pub acknowledgement_id: Option<String>,
    pub presentation: PolicyPresentationReference,
    pub presentation_acknowledged: bool,
    pub presentation_acknowledgement_id: Option<String>,
}

#[derive(Clone)]
pub struct EvidenceService {
    db: Database,
}

impl EvidenceService {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn task_evidence(&self, task_id: &TaskId) -> Result<TaskEvidence, EvidenceServiceError> {
        let base = self.load_task_evidence_base(task_id)?;
        let run = self.load_latest_run(task_id)?;
        let iterations = match &run {
            Some(run) => self.load_iterations(&run.id)?,
            None => Vec::new(),
        };
        let evidence_items = match &run {
            Some(run) => self.load_evidence_items(&run.id)?,
            None => Vec::new(),
        };
        let artifacts = inspect_task_artifacts(&base.project_root, &evidence_items);
        let completion_integrity = self.completion_integrity(run.as_ref(), &artifacts);
        let acceptance_policy = self.load_acceptance_policy(&base.project_id)?;
        let acceptance = match &run {
            Some(run) => {
                AcceptanceReadRepository::new(self.db.clone()).find_for_run(&RunId::new(&run.id))?
            }
            None => None,
        };
        let knowledge_repository = KnowledgeReadRepository::new(self.db.clone());
        let knowledge_candidate = acceptance
            .as_ref()
            .and_then(|record| record.knowledge_candidate_id.as_ref())
            .map(|candidate_id| knowledge_repository.find_candidate(candidate_id))
            .transpose()?
            .flatten();
        let feedback = knowledge_candidate
            .as_ref()
            .map(|candidate| knowledge_repository.find_feedback(&candidate.id))
            .transpose()?
            .flatten();
        let run_binding_matches = run.as_ref().is_none_or(|run| {
            base.contract_id.as_deref() == Some(run.loop_contract_id.as_str())
                && base.snapshot_id == run.source_snapshot_id
                && base.snapshot_hash == run.source_snapshot_hash
                && base.task_context_hash == run.task_context_hash
        });
        let snapshot_hash_matches =
            base.contract_snapshot_hash.as_deref() == Some(base.snapshot_hash.as_str());
        let contract_binding_matches = base.contract_id.is_some()
            && base.contract_id == base.assigned_contract_id
            && base.contract_task_id.as_deref() == Some(base.task.id.as_str())
            && base.contract_project_id.as_deref() == Some(base.project_id.as_str())
            && base.contract_demand_id.as_deref() == Some(base.demand.id.as_str())
            && base.contract_snapshot_id.as_deref() == Some(base.snapshot_id.as_str());
        let task_context_matches =
            base.contract_task_context_hash.as_deref() == Some(base.task_context_hash.as_str());
        let source_of_truth_integrity = self.source_of_truth_integrity(&base)?;
        let execution_authority_integrity = self.execution_authority_integrity(&base)?;
        let loop_contract_hash = base
            .contract_id
            .as_deref()
            .map(|contract_id| contract_hash_for_database(&self.db, contract_id))
            .transpose()?;
        let current = base.snapshot_status == "current"
            && base.contract_status.as_deref() == Some("confirmed")
            && source_of_truth_integrity
            && execution_authority_integrity
            && run_binding_matches
            && snapshot_hash_matches
            && contract_binding_matches
            && task_context_matches;
        let acceptance_integrity = acceptance_integrity(
            &base,
            run.as_ref(),
            &acceptance_policy,
            loop_contract_hash.as_deref(),
            acceptance.as_ref(),
            &artifacts,
        );
        let knowledge_candidate_integrity = knowledge_candidate_integrity(
            &self.db,
            &base,
            run.as_ref(),
            acceptance.as_ref(),
            knowledge_candidate.as_ref(),
            feedback.as_ref(),
        );
        Ok(TaskEvidence {
            task: base.task,
            demand: base.demand,
            run,
            bindings: TaskEvidenceBindings {
                current,
                source_of_truth_integrity,
                execution_authority_integrity,
                snapshot_id: base.snapshot_id,
                snapshot_hash: base.snapshot_hash,
                snapshot_hash_matches,
                loop_contract_id: base.contract_id.clone(),
                loop_contract_hash,
                contract_binding_matches,
                run_binding_matches,
                task_context_hash: base.task_context_hash,
                task_context_matches,
            },
            completion_integrity,
            iterations,
            evidence_items,
            artifacts,
            acceptance_policy,
            acceptance_integrity,
            acceptance,
            knowledge_candidate_integrity,
            knowledge_candidate,
            feedback,
        })
    }

    fn source_of_truth_integrity(
        &self,
        base: &TaskEvidenceBase,
    ) -> Result<bool, EvidenceServiceError> {
        let snapshot = SourceOfTruthRepository::new(self.db.clone())
            .find(&SourceOfTruthSnapshotId::new(&base.snapshot_id))?;
        let Some(snapshot) = snapshot else {
            return Ok(false);
        };
        Ok(
            verify_snapshot(&base.project_root, &snapshot).unwrap_or(false)
                && current_projection_matches(&base.project_root, &snapshot).unwrap_or(false),
        )
    }

    fn execution_authority_integrity(
        &self,
        base: &TaskEvidenceBase,
    ) -> Result<bool, EvidenceServiceError> {
        let bundle = DeliveryPlanRepository::new(self.db.clone())
            .execution_artifact_for_task(&TaskId::new(&base.task.id));
        let Ok(Some(bundle)) = bundle else {
            return Ok(false);
        };
        Ok(confirmed_execution_authority_matches(&base.project_root, &bundle).unwrap_or(false))
    }

    fn load_task_evidence_base(
        &self,
        task_id: &TaskId,
    ) -> Result<TaskEvidenceBase, EvidenceServiceError> {
        self.db
            .with_connection(|connection| {
                connection
                    .query_row(
                        "SELECT p.root_path, p.id,
                                t.id, t.title, t.body, t.status,
                                d.id, d.title, d.status,
                                t.source_snapshot_id, t.task_context_hash, t.loop_contract_id,
                                s.status, s.content_hash,
                                c.id, c.project_id, c.demand_id, c.task_id,
                                c.source_snapshot_id, c.source_snapshot_hash,
                                c.task_context_hash, c.status
                         FROM internal_tasks t
                         JOIN projects p ON p.id = t.project_id
                         JOIN demands d ON d.id = t.demand_id
                         JOIN source_of_truth_snapshots s ON s.id = t.source_snapshot_id
                         LEFT JOIN loop_contracts c ON c.id = t.loop_contract_id
                         WHERE t.id = ?1",
                        params![task_id.as_str()],
                        |row| {
                            Ok(TaskEvidenceBase {
                                project_root: PathBuf::from(row.get::<_, String>(0)?),
                                project_id: row.get(1)?,
                                task: TaskEvidenceTask {
                                    id: row.get(2)?,
                                    title: row.get(3)?,
                                    body: row.get(4)?,
                                    status: row.get(5)?,
                                },
                                demand: TaskEvidenceDemand {
                                    id: row.get(6)?,
                                    title: row.get(7)?,
                                    status: row.get(8)?,
                                },
                                snapshot_id: row.get(9)?,
                                task_context_hash: row.get(10)?,
                                assigned_contract_id: row.get(11)?,
                                snapshot_status: row.get(12)?,
                                snapshot_hash: row.get(13)?,
                                contract_id: row.get(14)?,
                                contract_project_id: row.get(15)?,
                                contract_demand_id: row.get(16)?,
                                contract_task_id: row.get(17)?,
                                contract_snapshot_id: row.get(18)?,
                                contract_snapshot_hash: row.get(19)?,
                                contract_task_context_hash: row.get(20)?,
                                contract_status: row.get(21)?,
                            })
                        },
                    )
                    .optional()?
                    .ok_or(DbError::NotFound)
            })
            .map_err(|error| match error {
                DbError::NotFound => EvidenceServiceError::TaskNotFound,
                error => EvidenceServiceError::Database(error),
            })
    }

    fn load_latest_run(
        &self,
        task_id: &TaskId,
    ) -> Result<Option<TaskEvidenceRun>, EvidenceServiceError> {
        Ok(self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT id, status, attempt, adapter_kind, loop_contract_id,
                            source_snapshot_id, source_snapshot_hash, task_context_hash,
                            started_at, finished_at, stop_reason
                     FROM runs WHERE task_id = ?1
                     ORDER BY attempt DESC, rowid DESC LIMIT 1",
                    params![task_id.as_str()],
                    |row| {
                        Ok(TaskEvidenceRun {
                            id: row.get(0)?,
                            status: row.get(1)?,
                            attempt: row.get(2)?,
                            adapter_kind: row.get(3)?,
                            loop_contract_id: row.get(4)?,
                            source_snapshot_id: row.get(5)?,
                            source_snapshot_hash: row.get(6)?,
                            task_context_hash: row.get(7)?,
                            started_at: row.get(8)?,
                            finished_at: row.get(9)?,
                            stop_reason: row.get(10)?,
                        })
                    },
                )
                .optional()
                .map_err(DbError::from)
        })?)
    }

    fn load_iterations(
        &self,
        run_id: &str,
    ) -> Result<Vec<TaskEvidenceIteration>, EvidenceServiceError> {
        self.db
            .with_connection(|connection| {
                let mut statement = connection.prepare(
                    "SELECT i.id, i.sequence, i.status, i.observed_state_hash,
                            ir.status, ir.observed_state_hash, ir.changed_files_json,
                            ir.summary, ir.change_summary, ir.completion_recommended,
                            ir.metadata_json,
                            vr.status, vr.failure_class, vr.summary, vr.evidence_json,
                            rr.status, rr.findings_json, rr.finding_details_json, rr.summary,
                            rr.criterion_results_json, rr.evidence_results_json,
                            rr.criterion_evidence_refs_json, rr.evidence_evidence_refs_json,
                            cd.disposition
                     FROM run_iterations i
                     LEFT JOIN iteration_results ir ON ir.iteration_id = i.id
                     LEFT JOIN verification_results vr ON vr.iteration_id = i.id
                     LEFT JOIN reviewer_results rr ON rr.iteration_id = i.id
                     LEFT JOIN coordinator_dispositions cd ON cd.iteration_id = i.id
                     WHERE i.run_id = ?1 ORDER BY i.sequence",
                )?;
                let mut rows = statement.query(params![run_id])?;
                let mut iterations = Vec::new();
                while let Some(row) = rows.next()? {
                    let result_status = row.get::<_, Option<String>>(4)?;
                    let verification_status = row.get::<_, Option<String>>(11)?;
                    let reviewer_status = row.get::<_, Option<String>>(15)?;
                    iterations.push(TaskEvidenceIteration {
                        id: row.get(0)?,
                        sequence: row.get(1)?,
                        status: row.get(2)?,
                        observed_state_hash: row.get(3)?,
                        result: result_status
                            .map(|status| {
                                Ok::<Value, DbError>(json!({
                                    "status": status,
                                    "observed_state_hash": row.get::<_, String>(5)?,
                                    "changed_files": parse_json(&row.get::<_, String>(6)?)?,
                                    "summary": row.get::<_, String>(7)?,
                                    "change_summary": row.get::<_, String>(8)?,
                                    "completion_recommended": row.get::<_, bool>(9)?,
                                    "metadata": parse_json(&row.get::<_, String>(10)?)?,
                                }))
                            })
                            .transpose()?,
                        verification: verification_status
                            .map(|status| {
                                Ok::<Value, DbError>(json!({
                                    "status": status,
                                    "failure_class": row.get::<_, Option<String>>(12)?,
                                    "summary": row.get::<_, String>(13)?,
                                    "evidence": parse_json(&row.get::<_, String>(14)?)?,
                                }))
                            })
                            .transpose()?,
                        reviewer: reviewer_status
                            .map(|status| {
                                Ok::<Value, DbError>(json!({
                                    "status": status,
                                    "findings": parse_json(&row.get::<_, String>(16)?)?,
                                    "finding_details": parse_json(&row.get::<_, String>(17)?)?,
                                    "summary": row.get::<_, String>(18)?,
                                    "criterion_results": parse_json(&row.get::<_, String>(19)?)?,
                                    "evidence_results": parse_json(&row.get::<_, String>(20)?)?,
                                    "criterion_evidence_refs": parse_json(&row.get::<_, String>(21)?)?,
                                    "evidence_evidence_refs": parse_json(&row.get::<_, String>(22)?)?,
                                }))
                            })
                            .transpose()?,
                        disposition: row.get(23)?,
                    });
                }
                Ok(iterations)
            })
            .map_err(EvidenceServiceError::from)
    }

    fn load_evidence_items(
        &self,
        run_id: &str,
    ) -> Result<Vec<TaskEvidenceItem>, EvidenceServiceError> {
        self.db
            .with_connection(|connection| {
                let mut statement = connection.prepare(
                    "SELECT id, kind, title, status, command, artifact_path,
                            COALESCE(summary, ''), metadata_json
                     FROM evidence_items WHERE run_id = ?1 ORDER BY created_at, rowid",
                )?;
                let rows = statement.query_map(params![run_id], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, Option<String>>(5)?,
                        row.get::<_, String>(6)?,
                        row.get::<_, String>(7)?,
                    ))
                })?;
                rows.map(|row| {
                    let (id, kind, title, status, command, artifact_path, summary, metadata) = row?;
                    Ok(TaskEvidenceItem {
                        id,
                        kind,
                        title,
                        status,
                        command,
                        artifact_path,
                        summary,
                        metadata: serde_json::from_str(&metadata)?,
                    })
                })
                .collect()
            })
            .map_err(EvidenceServiceError::from)
    }

    fn load_acceptance_policy(
        &self,
        project_id: &str,
    ) -> Result<AcceptancePolicyEvidence, EvidenceServiceError> {
        let policy = acceptance::bundled_policy().map_err(|error| {
            EvidenceServiceError::Integrity(format!("acceptance policy is invalid: {error}"))
        })?;
        let presentation = bundled_presentation(&policy.policy_id, &policy.version, "zh-CN")
            .map_err(|error| {
                EvidenceServiceError::Integrity(format!(
                    "acceptance policy presentation is invalid: {error}"
                ))
            })?
            .ok_or_else(|| {
                EvidenceServiceError::Integrity(
                    "acceptance policy presentation is missing".to_string(),
                )
            })?;
        let acknowledgement_id = self.db.with_connection(|connection| {
            connection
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
                    |row| row.get::<_, String>(0),
                )
                .optional()
                .map_err(DbError::from)
        })?;
        let presentation_acknowledgement_id = self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT id FROM project_policy_presentation_acknowledgements
                     WHERE project_id = ?1 AND policy_id = ?2 AND policy_version = ?3
                       AND policy_hash = ?4 AND locale = ?5
                       AND presentation_version = ?6 AND presentation_hash = ?7",
                    params![
                        project_id,
                        presentation.reference.policy_id,
                        presentation.reference.policy_version,
                        presentation.reference.policy_hash,
                        presentation.reference.locale,
                        presentation.reference.presentation_version,
                        presentation.reference.presentation_hash,
                    ],
                    |row| row.get::<_, String>(0),
                )
                .optional()
                .map_err(DbError::from)
        })?;
        Ok(AcceptancePolicyEvidence {
            policy_id: policy.policy_id,
            version: policy.version,
            content_hash: policy.content_hash,
            acknowledged: acknowledgement_id.is_some(),
            acknowledgement_id,
            presentation: presentation.reference,
            presentation_acknowledged: presentation_acknowledgement_id.is_some(),
            presentation_acknowledgement_id,
        })
    }

    fn completion_integrity(
        &self,
        run: Option<&TaskEvidenceRun>,
        artifacts: &[TaskEvidenceArtifact],
    ) -> CompletionIntegrity {
        let Some(run) = run else {
            return CompletionIntegrity {
                status: "not_available".to_string(),
                reason: None,
            };
        };
        if run.status != "passed" {
            return CompletionIntegrity {
                status: "not_available".to_string(),
                reason: None,
            };
        }
        if let Err(error) = self.integrity_check(&RunId::new(&run.id)) {
            return CompletionIntegrity {
                status: "invalid".to_string(),
                reason: Some(error.to_string()),
            };
        }
        let invalid = artifacts
            .iter()
            .find(|artifact| artifact.integrity != "valid");
        CompletionIntegrity {
            status: if invalid.is_some() {
                "invalid"
            } else {
                "valid"
            }
            .to_string(),
            reason: invalid.map(|artifact| {
                format!(
                    "{} artifact has {} integrity",
                    artifact.kind, artifact.integrity
                )
            }),
        }
    }

    pub fn finalize(
        &self,
        run_id: &RunId,
        final_iteration_id: &str,
    ) -> Result<CompletionEvidenceResult, EvidenceServiceError> {
        self.validate_existing_manifest_binding(run_id, final_iteration_id)?;
        if let Some(status) = self.run_status(run_id)? {
            if status == "passed" {
                return self.integrity_check(run_id);
            }
        }
        let input = self.load_input(run_id, final_iteration_id)?;
        let root = input.project_root.canonicalize()?;
        validate_component(&input.task_id)?;
        validate_component(run_id.as_str())?;
        let evidence_dir = root
            .join(".ai-dev/evidence")
            .join(&input.task_id)
            .join(run_id.as_str());
        let changes_dir = root
            .join(".ai-dev/changes")
            .join(&input.task_id)
            .join(run_id.as_str());
        let reviewer_path = evidence_dir.join("reviewer.md");
        let manifest_path = evidence_dir.join("manifest.json");
        let change_summary_path = changes_dir.join("change-summary.md");
        let file_changes_path = changes_dir.join("file-changes.md");
        let snapshots = [
            capture(&root, &reviewer_path)?,
            capture(&root, &manifest_path)?,
            capture(&root, &change_summary_path)?,
            capture(&root, &file_changes_path)?,
        ];
        let reviewer_bytes = render_reviewer(&input.reviewer)?;
        let change_summary_bytes = render_change_summary(&input.change_summaries);
        let file_changes_bytes = render_file_changes(&input.changed_files);
        let write_result = (|| {
            install_temp(&root, &reviewer_path, &reviewer_bytes)?;
            install_temp(&root, &change_summary_path, &change_summary_bytes)?;
            install_temp(&root, &file_changes_path, &file_changes_bytes)?;

            let mut artifacts = vec![
                artifact(&root, "reviewer", &reviewer_path)?,
                artifact(&root, "change_summary", &change_summary_path)?,
                artifact(&root, "file_changes", &file_changes_path)?,
            ];
            for (kind, path) in [
                ("verification", evidence_dir.join("evidence.md")),
                ("test_output", evidence_dir.join("test-output.md")),
                ("browser_check", evidence_dir.join("browser-check.md")),
            ] {
                artifacts.push(artifact(&root, kind, &path)?);
            }
            artifacts.sort_by(|left, right| left.path.cmp(&right.path));
            let manifest = CompletionManifest {
                schema_version: 1,
                run_id: run_id.to_string(),
                task_id: input.task_id.clone(),
                final_iteration_id: final_iteration_id.to_string(),
                final_iteration_sequence: input.final_iteration_sequence,
                source_snapshot_id: input.source_snapshot_id.clone(),
                source_snapshot_hash: input.source_snapshot_hash.clone(),
                loop_contract_id: input.loop_contract_id.clone(),
                loop_contract_hash: input.loop_contract_hash.clone(),
                task_context_hash: input.task_context_hash.clone(),
                generated_at: input.generated_at.clone(),
                evidence_ids: input.evidence_ids.clone(),
                artifacts,
            };
            let manifest_bytes = canonical_manifest_bytes(&manifest)?;
            install_temp(&root, &manifest_path, &manifest_bytes)?;
            verify_manifest(&root, &manifest_path, Some(&manifest_bytes))?;
            Ok::<_, EvidenceServiceError>((manifest, manifest_bytes))
        })();
        let (manifest, manifest_bytes) = match write_result {
            Ok(value) => value,
            Err(error) => {
                restore_all(&root, &snapshots)?;
                return Err(error);
            }
        };
        let manifest_hash = sha256(&manifest_bytes);
        let result = CompletionEvidenceResult {
            manifest_path: relative_path(&root, &manifest_path)?,
            manifest_hash: manifest_hash.clone(),
            change_summary_path: relative_path(&root, &change_summary_path)?,
            reviewer_path: relative_path(&root, &reviewer_path)?,
        };
        if let Err(error) = self.persist_records(
            &input,
            &manifest,
            &result,
            final_iteration_id,
            &manifest_hash,
        ) {
            restore_all(&root, &snapshots)?;
            return Err(error);
        }
        Ok(result)
    }

    pub fn integrity_check(
        &self,
        run_id: &RunId,
    ) -> Result<CompletionEvidenceResult, EvidenceServiceError> {
        let records = self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT p.root_path, e.artifact_path, e.metadata_json,
                            r.task_id, r.source_snapshot_id, r.source_snapshot_hash,
                            r.loop_contract_id, r.task_context_hash
                     FROM evidence_items e
                     JOIN projects p ON p.id = e.project_id
                     JOIN runs r ON r.id = e.run_id
                     WHERE e.run_id = ?1 AND e.kind = 'evidence_manifest'
                     ORDER BY e.created_at, e.rowid",
            )?;
            let records = statement
                .query_map(params![run_id.as_str()], |row| {
                    Ok((
                        PathBuf::from(row.get::<_, String>(0)?),
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, String>(6)?,
                        row.get::<_, String>(7)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(records)
        })?;
        if records.len() > 1 {
            return Err(EvidenceServiceError::Integrity(
                "multiple evidence manifest records exist for the run".to_string(),
            ));
        }
        let Some((
            root,
            manifest_path,
            metadata,
            task_id,
            source_snapshot_id,
            source_snapshot_hash,
            loop_contract_id,
            task_context_hash,
        )) = records.into_iter().next()
        else {
            return Err(EvidenceServiceError::Integrity(
                "evidence manifest record is missing".to_string(),
            ));
        };
        let root = root.canonicalize()?;
        let manifest_relative = manifest_path.ok_or_else(|| {
            EvidenceServiceError::Integrity("evidence manifest path is missing".to_string())
        })?;
        let manifest_path = root.join(&manifest_relative);
        let bytes = read_artifact(&root, &manifest_path)?;
        let metadata: Value = serde_json::from_str(&metadata)?;
        let expected_hash = metadata
            .get("manifest_hash")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                EvidenceServiceError::Integrity("manifest hash metadata is missing".to_string())
            })?;
        if sha256(&bytes) != expected_hash {
            return Err(EvidenceServiceError::Integrity(
                "manifest hash does not match exact bytes".to_string(),
            ));
        }
        let manifest = verify_manifest(&root, &manifest_path, Some(&bytes))?;
        if manifest.run_id != run_id.as_str()
            || manifest.task_id != task_id
            || manifest.source_snapshot_id != source_snapshot_id
            || manifest.source_snapshot_hash != source_snapshot_hash
            || manifest.loop_contract_id != loop_contract_id
            || manifest.task_context_hash != task_context_hash
        {
            return Err(EvidenceServiceError::Integrity(
                "manifest bindings do not match the persisted run".to_string(),
            ));
        }
        let expected_manifest_path = format!(
            ".ai-dev/evidence/{}/{}/manifest.json",
            manifest.task_id, manifest.run_id
        );
        if manifest_relative != expected_manifest_path {
            return Err(EvidenceServiceError::Integrity(
                "manifest record path does not match the persisted run".to_string(),
            ));
        }
        validate_manifest_artifacts(&manifest)?;
        validate_manifest_metadata(&metadata, &manifest, expected_hash)?;
        let (current_contract_hash, final_iteration_matches, evidence_ids) =
            self.db.with_connection(|connection| {
                let current_contract_hash = contract_hash(connection, &loop_contract_id)?;
                let final_iteration_matches = connection.query_row(
                    "SELECT EXISTS(
                       SELECT 1 FROM run_iterations i
                       JOIN coordinator_dispositions d ON d.iteration_id = i.id
                       WHERE i.id = ?1 AND i.run_id = ?2 AND i.sequence = ?3
                         AND i.status = 'completed' AND d.disposition = 'passed'
                     )",
                    params![
                        manifest.final_iteration_id,
                        run_id.as_str(),
                        manifest.final_iteration_sequence
                    ],
                    |row| row.get::<_, bool>(0),
                )?;
                let mut statement = connection.prepare(
                    "SELECT id FROM evidence_items
                     WHERE run_id = ?1 AND kind <> 'evidence_manifest'
                     ORDER BY created_at, rowid",
                )?;
                let evidence_ids = statement
                    .query_map(params![run_id.as_str()], |row| row.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok((current_contract_hash, final_iteration_matches, evidence_ids))
            })?;
        if manifest.loop_contract_hash != current_contract_hash {
            return Err(EvidenceServiceError::Integrity(
                "manifest contract hash does not match the persisted contract".to_string(),
            ));
        }
        if !final_iteration_matches {
            return Err(EvidenceServiceError::Integrity(
                "manifest final iteration does not match the persisted passed disposition"
                    .to_string(),
            ));
        }
        if manifest.evidence_ids != evidence_ids {
            return Err(EvidenceServiceError::Integrity(
                "manifest evidence ids do not match the persisted evidence records".to_string(),
            ));
        }
        Ok(CompletionEvidenceResult {
            manifest_path: manifest_relative,
            manifest_hash: expected_hash.to_string(),
            change_summary_path: manifest
                .artifacts
                .iter()
                .find(|artifact| artifact.kind == "change_summary")
                .map(|artifact| artifact.path.clone())
                .ok_or_else(|| {
                    EvidenceServiceError::Integrity(
                        "change summary is missing from manifest".to_string(),
                    )
                })?,
            reviewer_path: manifest
                .artifacts
                .iter()
                .find(|artifact| artifact.kind == "reviewer")
                .map(|artifact| artifact.path.clone())
                .ok_or_else(|| {
                    EvidenceServiceError::Integrity(
                        "reviewer projection is missing from manifest".to_string(),
                    )
                })?,
        })
    }

    pub fn audit_passed_runs(&self) -> Result<Vec<PassedRunIntegrityIssue>, EvidenceServiceError> {
        let run_ids = self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id FROM runs WHERE status = 'passed' ORDER BY finished_at, rowid",
            )?;
            let values = statement
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(values)
        })?;
        let mut issues = Vec::new();
        for run_id in run_ids {
            let run_id = RunId::new(run_id);
            if let Err(error) = self.integrity_check(&run_id) {
                let reason = error.to_string();
                self.record_integrity_issue(&run_id, &reason)?;
                issues.push(PassedRunIntegrityIssue { run_id, reason });
            }
        }
        Ok(issues)
    }

    fn validate_existing_manifest_binding(
        &self,
        run_id: &RunId,
        final_iteration_id: &str,
    ) -> Result<(), EvidenceServiceError> {
        let records = self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT metadata_json FROM evidence_items
                 WHERE run_id = ?1 AND kind = 'evidence_manifest'
                 ORDER BY created_at, rowid",
            )?;
            let records = statement
                .query_map(params![run_id.as_str()], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(DbError::from)?;
            Ok(records)
        })?;
        if records.len() > 1 {
            return Err(EvidenceServiceError::Integrity(
                "multiple evidence manifest records exist for the run".to_string(),
            ));
        }
        let Some(metadata) = records.first() else {
            return Ok(());
        };
        let metadata: Value = serde_json::from_str(metadata)?;
        let existing_iteration = metadata
            .get("final_iteration_id")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                EvidenceServiceError::Integrity(
                    "evidence manifest final iteration binding is missing".to_string(),
                )
            })?;
        if existing_iteration != final_iteration_id {
            return Err(EvidenceServiceError::Integrity(
                "evidence manifest is bound to a different final iteration".to_string(),
            ));
        }
        Ok(())
    }

    fn record_integrity_issue(
        &self,
        run_id: &RunId,
        reason: &str,
    ) -> Result<(), EvidenceServiceError> {
        let events = RunEventRepository::new(self.db.clone());
        self.db.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
            let exists = transaction.query_row(
                "SELECT EXISTS(
                   SELECT 1 FROM run_events
                   WHERE run_id = ?1
                     AND event_type = 'completion_evidence_integrity_failed'
                     AND json_extract(payload_json, '$.reason') = ?2
                 )",
                params![run_id.as_str(), reason],
                |row| row.get::<_, bool>(0),
            )?;
            if !exists {
                events.append_in_transaction(
                    &transaction,
                    run_id,
                    "completion_evidence_integrity_failed",
                    &json!({"reason": reason}),
                )?;
            }
            transaction.commit()?;
            Ok(())
        })?;
        Ok(())
    }

    fn run_status(&self, run_id: &RunId) -> Result<Option<String>, EvidenceServiceError> {
        Ok(self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT status FROM runs WHERE id = ?1",
                    params![run_id.as_str()],
                    |row| row.get(0),
                )
                .optional()
                .map_err(DbError::from)
        })?)
    }

    fn load_input(
        &self,
        run_id: &RunId,
        final_iteration_id: &str,
    ) -> Result<FinalizationInput, EvidenceServiceError> {
        self.db
            .with_connection(|connection| {
                let binding = connection
                    .query_row(
                        "SELECT p.root_path, t.project_id, t.demand_id, t.id,
                        r.loop_contract_id, r.source_snapshot_id, r.source_snapshot_hash,
                        r.task_context_hash, i.sequence, i.finished_at
                 FROM runs r
                 JOIN internal_tasks t ON t.id = r.task_id
                 JOIN projects p ON p.id = t.project_id
                 JOIN run_iterations i ON i.run_id = r.id
                 JOIN coordinator_dispositions d ON d.iteration_id = i.id
                 JOIN iteration_results ir ON ir.iteration_id = i.id
                 JOIN verification_results vr ON vr.iteration_id = i.id
                 JOIN reviewer_results rr ON rr.iteration_id = i.id
                 JOIN demands demand ON demand.id = t.demand_id
                 WHERE r.id = ?1 AND i.id = ?2 AND i.status = 'completed'
                   AND r.status = 'reviewing' AND t.status = 'verifying'
                   AND demand.status = 'executing'
                   AND d.disposition = 'passed' AND ir.status = 'changed'
                   AND ir.completion_recommended = 1
                   AND ir.change_summary <> '' AND ir.changed_files_json <> '[]'
                   AND vr.status = 'passed' AND vr.evidence_json <> '{}'
                   AND rr.status = 'approved'
                   AND rr.source_snapshot_id = r.source_snapshot_id
                   AND rr.source_snapshot_hash = r.source_snapshot_hash
                   AND NOT EXISTS (
                     SELECT 1 FROM run_iterations later
                     WHERE later.run_id = r.id AND later.sequence > i.sequence
                   )",
                        params![run_id.as_str(), final_iteration_id],
                        |row| {
                            Ok((
                                PathBuf::from(row.get::<_, String>(0)?),
                                row.get::<_, String>(1)?,
                                row.get::<_, String>(2)?,
                                row.get::<_, String>(3)?,
                                row.get::<_, String>(4)?,
                                row.get::<_, String>(5)?,
                                row.get::<_, String>(6)?,
                                row.get::<_, String>(7)?,
                                row.get::<_, i64>(8)?,
                                row.get::<_, String>(9)?,
                            ))
                        },
                    )
                    .optional()?;
                let binding = binding.ok_or(DbError::NotFound)?;
                let reviewer = connection.query_row(
                    "SELECT rr.status, rr.summary, rr.findings_json, rr.finding_details_json,
                        rr.criterion_results_json, rr.evidence_results_json,
                        rr.criterion_evidence_refs_json, rr.evidence_evidence_refs_json
                 FROM reviewer_results rr WHERE rr.iteration_id = ?1",
                    params![final_iteration_id],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                            row.get::<_, String>(4)?,
                            row.get::<_, String>(5)?,
                            row.get::<_, String>(6)?,
                            row.get::<_, String>(7)?,
                        ))
                    },
                )?;
                let reviewer = ReviewerProjection {
                    status: reviewer.0,
                    summary: reviewer.1,
                    findings: serde_json::from_str(&reviewer.2)?,
                    finding_details: serde_json::from_str(&reviewer.3)?,
                    criterion_results: serde_json::from_str(&reviewer.4)?,
                    evidence_results: serde_json::from_str(&reviewer.5)?,
                    criterion_evidence_refs: serde_json::from_str(&reviewer.6)?,
                    evidence_evidence_refs: serde_json::from_str(&reviewer.7)?,
                };
                let expected_coverage = connection.query_row(
                    "SELECT success_criteria_json, evidence_required_json
                     FROM loop_contracts WHERE id = ?1",
                    params![binding.4],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                )?;
                let mut statement = connection.prepare(
                    "SELECT i.sequence, r.change_summary, r.changed_files_json
                 FROM run_iterations i
                 JOIN iteration_results r ON r.iteration_id = i.id
                 WHERE i.run_id = ?1 AND i.status = 'completed' AND i.sequence <= ?2
                 ORDER BY i.sequence",
                )?;
                let rows = statement.query_map(params![run_id.as_str(), binding.8], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                })?;
                let mut change_summaries = Vec::new();
                let mut changed_files = Vec::new();
                for row in rows {
                    let (sequence, summary, files) = row?;
                    if !summary.trim().is_empty() {
                        change_summaries.push((sequence, summary));
                    }
                    let mut files = serde_json::from_str::<Vec<String>>(&files)?;
                    files.sort();
                    files.dedup();
                    changed_files.push((sequence, files));
                }
                let evidence_ids = {
                    let mut statement = connection.prepare(
                        "SELECT id FROM evidence_items
                     WHERE run_id = ?1 AND kind <> 'evidence_manifest'
                     ORDER BY created_at, rowid",
                    )?;
                    let values = statement
                        .query_map(params![run_id.as_str()], |row| row.get::<_, String>(0))?
                        .collect::<Result<Vec<_>, _>>()?;
                    values
                };
                let verification_evidence = connection.query_row(
                    "SELECT evidence_json FROM verification_results WHERE iteration_id = ?1",
                    params![final_iteration_id],
                    |row| row.get::<_, String>(0),
                )?;
                let mut allowed_refs = changed_files
                    .iter()
                    .find(|(sequence, _)| *sequence == binding.8)
                    .into_iter()
                    .flat_map(|(_, files)| files.iter().cloned())
                    .collect::<BTreeSet<_>>();
                collect_verification_evidence_refs(
                    &serde_json::from_str(&verification_evidence)?,
                    None,
                    &mut allowed_refs,
                );
                let expected_criteria: Vec<String> = serde_json::from_str(&expected_coverage.0)?;
                let expected_evidence: Vec<String> = serde_json::from_str(&expected_coverage.1)?;
                validate_reviewer_projection(
                    &reviewer,
                    &expected_criteria,
                    &expected_evidence,
                    &allowed_refs,
                )?;
                let contract_hash = contract_hash(connection, &binding.4)?;
                Ok(FinalizationInput {
                    project_root: binding.0,
                    project_id: binding.1,
                    demand_id: binding.2,
                    task_id: binding.3,
                    loop_contract_id: binding.4,
                    source_snapshot_id: binding.5,
                    source_snapshot_hash: binding.6,
                    task_context_hash: binding.7,
                    final_iteration_sequence: binding.8,
                    generated_at: binding.9,
                    loop_contract_hash: contract_hash,
                    reviewer,
                    change_summaries,
                    changed_files,
                    evidence_ids,
                })
            })
            .map_err(|error| match error {
                DbError::NotFound => EvidenceServiceError::CandidateNotFinalizable,
                error => EvidenceServiceError::from(error),
            })
    }

    fn persist_records(
        &self,
        input: &FinalizationInput,
        manifest: &CompletionManifest,
        result: &CompletionEvidenceResult,
        final_iteration_id: &str,
        manifest_hash: &str,
    ) -> Result<(), EvidenceServiceError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            transaction.execute(
                "INSERT INTO change_summaries (id, task_id, run_id, summary_path, status)
                 VALUES (?1, ?2, ?3, ?4, 'ready')
                 ON CONFLICT(run_id) DO UPDATE SET
                   summary_path = excluded.summary_path, status = excluded.status",
                params![
                    format!("change_summary_{}", manifest.run_id),
                    input.task_id,
                    manifest.run_id,
                    result.change_summary_path,
                ],
            )?;
            let existing = transaction
                .query_row(
                    "SELECT id FROM evidence_items
                     WHERE run_id = ?1 AND kind = 'evidence_manifest'
                     ORDER BY created_at, rowid LIMIT 1",
                    params![manifest.run_id],
                    |row| row.get::<_, String>(0),
                )
                .optional()?;
            let metadata = serde_json::to_string(&json!({
                "final_iteration_id": final_iteration_id,
                "final_iteration_sequence": manifest.final_iteration_sequence,
                "manifest_hash": manifest_hash,
                "source_snapshot_id": manifest.source_snapshot_id,
                "source_snapshot_hash": manifest.source_snapshot_hash,
                "loop_contract_id": manifest.loop_contract_id,
                "loop_contract_hash": manifest.loop_contract_hash,
                "task_context_hash": manifest.task_context_hash,
            }))?;
            if let Some(id) = existing {
                transaction.execute(
                    "UPDATE evidence_items SET artifact_path = ?1, summary = ?2,
                            metadata_json = ?3, status = 'passed'
                     WHERE id = ?4",
                    params![
                        result.manifest_path,
                        "Final completion evidence manifest",
                        metadata,
                        id,
                    ],
                )?;
            } else {
                transaction.execute(
                    "INSERT INTO evidence_items
                     (id, project_id, demand_id, task_id, run_id, kind, title, status,
                      artifact_path, summary, metadata_json)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'evidence_manifest',
                             'Completion evidence manifest', 'passed', ?6, ?7, ?8)",
                    params![
                        EvidenceId::generate().as_str(),
                        input.project_id,
                        input.demand_id,
                        input.task_id,
                        manifest.run_id,
                        result.manifest_path,
                        "Final completion evidence manifest",
                        metadata,
                    ],
                )?;
            }
            transaction.commit()?;
            Ok(())
        })?;
        Ok(())
    }
}

struct FinalizationInput {
    project_root: PathBuf,
    project_id: String,
    demand_id: String,
    task_id: String,
    loop_contract_id: String,
    source_snapshot_id: String,
    source_snapshot_hash: String,
    task_context_hash: String,
    final_iteration_sequence: i64,
    generated_at: String,
    loop_contract_hash: String,
    reviewer: ReviewerProjection,
    change_summaries: Vec<(i64, String)>,
    changed_files: Vec<(i64, Vec<String>)>,
    evidence_ids: Vec<String>,
}

struct TaskEvidenceBase {
    project_root: PathBuf,
    project_id: String,
    task: TaskEvidenceTask,
    demand: TaskEvidenceDemand,
    snapshot_id: String,
    task_context_hash: String,
    assigned_contract_id: Option<String>,
    snapshot_status: String,
    snapshot_hash: String,
    contract_id: Option<String>,
    contract_project_id: Option<String>,
    contract_demand_id: Option<String>,
    contract_task_id: Option<String>,
    contract_snapshot_id: Option<String>,
    contract_snapshot_hash: Option<String>,
    contract_task_context_hash: Option<String>,
    contract_status: Option<String>,
}

fn parse_json(value: &str) -> Result<Value, DbError> {
    serde_json::from_str(value).map_err(DbError::from)
}

fn contract_hash_for_database(db: &Database, contract_id: &str) -> Result<String, DbError> {
    db.with_connection(|connection| contract_hash(connection, contract_id))
}

fn acceptance_integrity(
    base: &TaskEvidenceBase,
    run: Option<&TaskEvidenceRun>,
    policy: &AcceptancePolicyEvidence,
    loop_contract_hash: Option<&str>,
    acceptance: Option<&AcceptanceRecord>,
    artifacts: &[TaskEvidenceArtifact],
) -> RecordIntegrity {
    let Some(record) = acceptance else {
        return unavailable_record_integrity();
    };
    let artifact = inspect_record_artifact(
        &base.project_root,
        "acceptance_record",
        &record.record_path,
        Some(&record.record_hash),
    );
    let manifest_hash = artifacts
        .iter()
        .find(|artifact| artifact.kind == "evidence_manifest")
        .and_then(|artifact| artifact.expected_hash.as_deref());
    let change_summary_hash = artifact_hash(artifacts, "change_summary");
    let reviewer_hash = artifact_hash(artifacts, "reviewer");
    let binding_matches = run.is_some_and(|run| {
        record.project_id.as_str() == base.project_id
            && record.demand_id.as_str() == base.demand.id
            && record.task_id.as_str() == base.task.id
            && record.run_id.as_str() == run.id
            && record.policy.policy_id == policy.policy_id
            && record.policy.version == policy.version
            && record.policy.content_hash == policy.content_hash
            && policy.acknowledgement_id.as_deref()
                == Some(record.policy_acknowledgement_id.as_str())
            && match (
                record.presentation.as_ref(),
                record.presentation_acknowledgement_id.as_ref(),
            ) {
                (Some(record_presentation), Some(record_acknowledgement_id)) => {
                    record_presentation == &policy.presentation
                        && policy.presentation_acknowledgement_id.as_deref()
                            == Some(record_acknowledgement_id.as_str())
                }
                (None, None) => true,
                _ => false,
            }
            && record.source_snapshot_id.as_str() == run.source_snapshot_id
            && record.source_snapshot_hash == run.source_snapshot_hash
            && record.task_context_hash == run.task_context_hash
            && record.loop_contract_id.as_str() == run.loop_contract_id
            && loop_contract_hash == Some(record.loop_contract_hash.as_str())
            && manifest_hash == Some(record.evidence_manifest_hash.as_str())
            && change_summary_hash == Some(record.change_summary_hash.as_str())
            && reviewer_hash == Some(record.reviewer_result_hash.as_str())
    });
    record_integrity(binding_matches, artifact)
}

fn knowledge_candidate_integrity(
    db: &Database,
    base: &TaskEvidenceBase,
    run: Option<&TaskEvidenceRun>,
    acceptance: Option<&AcceptanceRecord>,
    candidate: Option<&KnowledgeCandidateRecord>,
    feedback: Option<&KnowledgeFeedbackRecord>,
) -> RecordIntegrity {
    let Some(candidate) = candidate else {
        return unavailable_record_integrity();
    };
    let path = candidate
        .metadata
        .get("record_path")
        .and_then(Value::as_str);
    let hash = candidate
        .metadata
        .get("record_hash")
        .and_then(Value::as_str);
    let artifact = path
        .map(|path| inspect_record_artifact(&base.project_root, "knowledge_candidate", path, hash));
    let binding_matches = run.is_some_and(|run| {
        acceptance.is_some_and(|acceptance| {
            acceptance.knowledge_candidate_id.as_ref() == Some(&candidate.id)
                && candidate.project_id.as_str() == base.project_id
                && candidate.demand_id.as_ref().map(|id| id.as_str())
                    == Some(base.demand.id.as_str())
                && candidate.task_id.as_ref().map(|id| id.as_str()) == Some(base.task.id.as_str())
                && candidate.metadata.get("run_id").and_then(Value::as_str) == Some(run.id.as_str())
                && candidate
                    .metadata
                    .get("acceptance_id")
                    .and_then(Value::as_str)
                    == Some(acceptance.id.as_str())
                && projection_integrity(db, candidate, feedback).unwrap_or(false)
        })
    });
    record_integrity(
        binding_matches,
        artifact
            .unwrap_or_else(|| invalid_record_artifact("knowledge_candidate", "", "invalid_path")),
    )
}

fn record_integrity(binding_matches: bool, artifact: TaskEvidenceArtifact) -> RecordIntegrity {
    let valid = binding_matches && artifact.integrity == "valid";
    RecordIntegrity {
        status: if valid { "valid" } else { "invalid" }.to_string(),
        reason: (!valid).then(|| {
            if !binding_matches {
                "record binding does not match the reviewed evidence chain".to_string()
            } else {
                format!("record projection has {} integrity", artifact.integrity)
            }
        }),
        artifact: Some(artifact),
    }
}

fn unavailable_record_integrity() -> RecordIntegrity {
    RecordIntegrity {
        status: "not_available".to_string(),
        reason: None,
        artifact: None,
    }
}

fn artifact_hash<'a>(artifacts: &'a [TaskEvidenceArtifact], kind: &str) -> Option<&'a str> {
    artifacts
        .iter()
        .find(|artifact| artifact.kind == kind)
        .and_then(|artifact| artifact.actual_hash.as_deref())
}

fn inspect_record_artifact(
    root: &Path,
    kind: &str,
    path: &str,
    expected_hash: Option<&str>,
) -> TaskEvidenceArtifact {
    let inspected = read_allowed_artifact(root, path, expected_hash);
    TaskEvidenceArtifact {
        kind: kind.to_string(),
        path: path.to_string(),
        expected_hash: expected_hash.map(ToString::to_string),
        actual_hash: inspected.actual_hash,
        integrity: inspected.integrity,
        content: inspected.content,
        content_truncated: inspected.content_truncated,
    }
}

fn invalid_record_artifact(kind: &str, path: &str, integrity: &str) -> TaskEvidenceArtifact {
    TaskEvidenceArtifact {
        kind: kind.to_string(),
        path: path.to_string(),
        expected_hash: None,
        actual_hash: None,
        integrity: integrity.to_string(),
        content: None,
        content_truncated: false,
    }
}

fn inspect_task_artifacts(root: &Path, items: &[TaskEvidenceItem]) -> Vec<TaskEvidenceArtifact> {
    let manifest_item = items.iter().find(|item| item.kind == "evidence_manifest");
    let manifest = manifest_item.and_then(|item| {
        item.artifact_path
            .as_deref()
            .and_then(|path| read_allowed_artifact(root, path, None).content)
            .and_then(|content| serde_json::from_str::<CompletionManifest>(&content).ok())
    });
    let manifest_hash = manifest_item.and_then(|item| {
        item.metadata
            .get("manifest_hash")
            .and_then(Value::as_str)
            .map(ToString::to_string)
    });
    let mut requests = Vec::<(String, String, Option<String>)>::new();
    if let Some(item) = manifest_item {
        if let Some(path) = &item.artifact_path {
            requests.push(("evidence_manifest".to_string(), path.clone(), manifest_hash));
        }
    }
    if let Some(manifest) = manifest {
        for artifact in manifest.artifacts {
            requests.push((artifact.kind, artifact.path, Some(artifact.sha256)));
        }
    }
    for item in items {
        let Some(path) = &item.artifact_path else {
            continue;
        };
        let kind = match item.kind.as_str() {
            "verification_summary" => "verification",
            "verification_command" => "test_output",
            "browser_verification" => "browser_check",
            "evidence_manifest" => continue,
            kind => kind,
        };
        let duplicate = requests
            .iter()
            .any(|(request_kind, request_path, _)| request_kind == kind && request_path == path);
        if !duplicate {
            requests.push((kind.to_string(), path.clone(), None));
        }
    }
    requests.sort_by(|left, right| (&left.0, &left.1).cmp(&(&right.0, &right.1)));
    requests
        .into_iter()
        .map(|(kind, path, expected_hash)| {
            let inspected = read_allowed_artifact(root, &path, expected_hash.as_deref());
            TaskEvidenceArtifact {
                kind,
                path,
                expected_hash,
                actual_hash: inspected.actual_hash,
                integrity: inspected.integrity,
                content: inspected.content,
                content_truncated: inspected.content_truncated,
            }
        })
        .collect()
}

struct InspectedArtifact {
    actual_hash: Option<String>,
    integrity: String,
    content: Option<String>,
    content_truncated: bool,
}

const ARTIFACT_PREVIEW_LIMIT: usize = 256 * 1024;

fn read_allowed_artifact(
    root: &Path,
    stored_path: &str,
    expected_hash: Option<&str>,
) -> InspectedArtifact {
    let relative = Path::new(stored_path);
    if !is_allowed_relative_artifact_path(relative) {
        return invalid_artifact("invalid_path");
    }
    let root = match root.canonicalize() {
        Ok(root) => root,
        Err(_) => return invalid_artifact("invalid_path"),
    };
    let path = root.join(relative);
    let canonical = match path.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return invalid_artifact("missing")
        }
        Err(_) => return invalid_artifact("invalid_path"),
    };
    if !canonical.is_file() || !canonical_is_allowed(&root, &canonical) {
        return invalid_artifact("invalid_path");
    }
    let mut file = match File::open(canonical) {
        Ok(file) => file,
        Err(_) => return invalid_artifact("missing"),
    };
    let mut hasher = Sha256::new();
    let mut preview = Vec::with_capacity(ARTIFACT_PREVIEW_LIMIT);
    let mut buffer = [0_u8; 16 * 1024];
    let mut total = 0_usize;
    loop {
        let read = match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(_) => return invalid_artifact("missing"),
        };
        hasher.update(&buffer[..read]);
        total += read;
        let remaining = ARTIFACT_PREVIEW_LIMIT.saturating_sub(preview.len());
        preview.extend_from_slice(&buffer[..read.min(remaining)]);
    }
    let actual_hash = format!("{:x}", hasher.finalize());
    let integrity = if expected_hash.is_some_and(|expected| expected != actual_hash) {
        "hash_mismatch"
    } else {
        "valid"
    };
    InspectedArtifact {
        actual_hash: Some(actual_hash),
        integrity: integrity.to_string(),
        content: Some(String::from_utf8_lossy(&preview).into_owned()),
        content_truncated: total > preview.len(),
    }
}

fn invalid_artifact(integrity: &str) -> InspectedArtifact {
    InspectedArtifact {
        actual_hash: None,
        integrity: integrity.to_string(),
        content: None,
        content_truncated: false,
    }
}

fn canonical_is_allowed(root: &Path, canonical: &Path) -> bool {
    ["evidence", "changes", "acceptance", "knowledge"]
        .into_iter()
        .any(|directory| canonical.starts_with(root.join(".ai-dev").join(directory)))
}

fn is_allowed_relative_artifact_path(path: &Path) -> bool {
    if path.is_absolute()
        || path
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return false;
    }
    let mut components = path.components();
    matches!(components.next(), Some(Component::Normal(value)) if value == ".ai-dev")
        && matches!(
            components.next(),
            Some(Component::Normal(value))
                if matches!(value.to_str(), Some("evidence" | "changes" | "acceptance" | "knowledge"))
        )
}

fn artifact(
    root: &Path,
    kind: &str,
    path: &Path,
) -> Result<CompletionArtifact, EvidenceServiceError> {
    let relative = relative_path(root, path)?;
    let bytes = read_artifact(root, path)?;
    Ok(CompletionArtifact {
        kind: kind.to_string(),
        path: relative,
        sha256: sha256(&bytes),
    })
}

fn verify_manifest(
    root: &Path,
    manifest_path: &Path,
    expected_bytes: Option<&[u8]>,
) -> Result<CompletionManifest, EvidenceServiceError> {
    let bytes = read_artifact(root, manifest_path)?;
    if expected_bytes.is_some_and(|expected| expected != bytes) {
        return Err(EvidenceServiceError::Integrity(
            "manifest bytes changed after installation".to_string(),
        ));
    }
    let manifest: CompletionManifest = serde_json::from_slice(&bytes).map_err(DbError::from)?;
    for artifact in &manifest.artifacts {
        let path = root.join(&artifact.path);
        let actual = sha256(&read_artifact(root, &path)?);
        if actual != artifact.sha256 {
            return Err(EvidenceServiceError::Integrity(format!(
                "artifact hash mismatch: {}",
                artifact.path
            )));
        }
    }
    Ok(manifest)
}

fn read_artifact(root: &Path, path: &Path) -> Result<Vec<u8>, EvidenceServiceError> {
    let root = root.canonicalize()?;
    let canonical = path.canonicalize().map_err(|error| {
        EvidenceServiceError::Integrity(format!("artifact is missing: {error}"))
    })?;
    if !canonical.starts_with(&root) || !canonical.is_file() {
        return Err(EvidenceServiceError::Integrity(
            "artifact path escaped the project root".to_string(),
        ));
    }
    Ok(fs::read(canonical)?)
}

fn relative_path(root: &Path, path: &Path) -> Result<String, DbError> {
    Ok(path
        .strip_prefix(root)
        .map_err(|_| DbError::ContextMismatch)?
        .components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/"))
}

fn validate_component(value: &str) -> Result<(), DbError> {
    if value.is_empty()
        || !value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
    {
        return Err(DbError::ContextMismatch);
    }
    Ok(())
}

fn validate_manifest_metadata(
    metadata: &Value,
    manifest: &CompletionManifest,
    expected_hash: &str,
) -> Result<(), EvidenceServiceError> {
    for (key, expected) in [
        ("manifest_hash", expected_hash),
        ("final_iteration_id", manifest.final_iteration_id.as_str()),
        ("source_snapshot_id", manifest.source_snapshot_id.as_str()),
        (
            "source_snapshot_hash",
            manifest.source_snapshot_hash.as_str(),
        ),
        ("loop_contract_id", manifest.loop_contract_id.as_str()),
        ("loop_contract_hash", manifest.loop_contract_hash.as_str()),
        ("task_context_hash", manifest.task_context_hash.as_str()),
    ] {
        if metadata.get(key).and_then(Value::as_str) != Some(expected) {
            return Err(EvidenceServiceError::Integrity(format!(
                "manifest metadata binding is invalid: {key}"
            )));
        }
    }
    if metadata
        .get("final_iteration_sequence")
        .and_then(Value::as_i64)
        != Some(manifest.final_iteration_sequence)
    {
        return Err(EvidenceServiceError::Integrity(
            "manifest metadata binding is invalid: final_iteration_sequence".to_string(),
        ));
    }
    Ok(())
}

fn validate_manifest_artifacts(manifest: &CompletionManifest) -> Result<(), EvidenceServiceError> {
    let evidence_dir = format!(".ai-dev/evidence/{}/{}", manifest.task_id, manifest.run_id);
    let changes_dir = format!(".ai-dev/changes/{}/{}", manifest.task_id, manifest.run_id);
    let expected = [
        ("verification", format!("{evidence_dir}/evidence.md")),
        ("test_output", format!("{evidence_dir}/test-output.md")),
        ("browser_check", format!("{evidence_dir}/browser-check.md")),
        ("reviewer", format!("{evidence_dir}/reviewer.md")),
        ("change_summary", format!("{changes_dir}/change-summary.md")),
        ("file_changes", format!("{changes_dir}/file-changes.md")),
    ]
    .into_iter()
    .map(|(kind, path)| (kind.to_string(), path))
    .collect::<BTreeSet<_>>();
    let actual = manifest
        .artifacts
        .iter()
        .map(|artifact| (artifact.kind.clone(), artifact.path.clone()))
        .collect::<BTreeSet<_>>();
    if manifest.artifacts.len() != expected.len() || actual != expected {
        return Err(EvidenceServiceError::Integrity(
            "manifest artifact set is incomplete or unexpected".to_string(),
        ));
    }
    Ok(())
}

fn validate_reviewer_projection(
    reviewer: &ReviewerProjection,
    expected_criteria: &[String],
    expected_evidence: &[String],
    allowed_refs: &BTreeSet<String>,
) -> Result<(), DbError> {
    if expected_criteria.is_empty() || expected_evidence.is_empty() {
        return Err(DbError::ContextMismatch);
    }
    validate_coverage(
        expected_criteria,
        &reviewer.criterion_results,
        &reviewer.criterion_evidence_refs,
        allowed_refs,
    )?;
    validate_coverage(
        expected_evidence,
        &reviewer.evidence_results,
        &reviewer.evidence_evidence_refs,
        allowed_refs,
    )?;
    if reviewer
        .finding_details
        .iter()
        .any(|finding| finding.severity == ReviewerFindingSeverity::Blocking)
    {
        return Err(DbError::ContextMismatch);
    }
    Ok(())
}

fn validate_coverage(
    expected: &[String],
    results: &std::collections::BTreeMap<String, bool>,
    references: &std::collections::BTreeMap<String, Vec<String>>,
    allowed_refs: &BTreeSet<String>,
) -> Result<(), DbError> {
    let expected = expected.iter().collect::<BTreeSet<_>>();
    if expected.len() != results.len()
        || expected.len() != references.len()
        || results.keys().collect::<BTreeSet<_>>() != expected
        || references.keys().collect::<BTreeSet<_>>() != expected
        || results.values().any(|satisfied| !satisfied)
        || references.values().any(|refs| {
            refs.is_empty()
                || refs
                    .iter()
                    .any(|reference| !allowed_refs.contains(reference))
        })
    {
        return Err(DbError::ContextMismatch);
    }
    Ok(())
}

fn collect_verification_evidence_refs(
    value: &Value,
    key: Option<&str>,
    references: &mut BTreeSet<String>,
) {
    match value {
        Value::Object(values) => {
            for (key, value) in values {
                collect_verification_evidence_refs(value, Some(key), references);
            }
        }
        Value::Array(values) => {
            for value in values {
                collect_verification_evidence_refs(value, key, references);
            }
        }
        Value::String(value)
            if key.is_some_and(|key| {
                key == "id"
                    || key.ends_with("_id")
                    || key == "artifact_path"
                    || key == "evidence"
                    || key == "test_output"
                    || key == "browser_check"
            }) =>
        {
            references.insert(value.clone());
        }
        _ => {}
    }
}

fn contract_hash(connection: &rusqlite::Connection, contract_id: &str) -> Result<String, DbError> {
    let json = connection.query_row(
        "SELECT json_object(
           'id', id, 'project_id', project_id, 'demand_id', demand_id, 'task_id', task_id,
           'source_snapshot_id', source_snapshot_id, 'source_snapshot_hash', source_snapshot_hash,
           'task_context_hash', task_context_hash, 'version', version, 'status',
           CASE WHEN status = 'superseded' THEN 'confirmed' ELSE status END,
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
        params![contract_id],
        |row| row.get::<_, String>(0),
    )?;
    let value: Value = serde_json::from_str(&json)?;
    Ok(sha256(&serde_json::to_vec(&value)?))
}
