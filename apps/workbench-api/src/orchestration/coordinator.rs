use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::agent::adapter::{
    AdapterAvailabilityStatus, AgentAdapter, AgentAdapterError, AgentEventSink, AgentProposal,
    IterationResult,
};
use crate::agent::events::AgentEvent;
use crate::agent::task_context::{
    IterationContext, ReviewContext, SourceOfTruthDocument, VerificationContext,
};
use crate::ai_dev_fs::layout::SOURCE_OF_TRUTH_FILES;
use crate::ai_dev_fs::path_security::{read_file_within_root, PathAccessError};
use crate::db::repositories::{InternalTaskRepository, RunRepository};
use crate::db::{Database, DbError};
use crate::domain::ids::{RunId, TaskId};
use crate::domain::run::Run;
use crate::domain::task::TaskStatus;

use super::disposition::CoordinatorDisposition;
use super::progress::{evaluate_progress, ProgressEvaluation, ProgressStatus};
use super::reviewer::{
    ChangeReviewer, ReviewError, ReviewerResult, ReviewerStatus, VerificationResult,
    VerificationRunner, VerificationStatus,
};
use super::task_guard::{BudgetUsage, GuardDecision, GuardStatus, GuardedTask, TaskGuard};
use super::workspace::{WorkspaceSnapshot, WorkspaceSnapshotError};

#[derive(Clone)]
pub struct LoopCoordinator {
    db: Database,
    runs: RunRepository,
    tasks: InternalTaskRepository,
    guard: TaskGuard,
    fail_after_iteration_persist: Arc<AtomicBool>,
}

struct SqliteRunEventSink {
    db: Database,
    run_id: RunId,
}

impl AgentEventSink for SqliteRunEventSink {
    fn emit(&self, event: AgentEvent) -> Result<(), AgentAdapterError> {
        let event = event.redacted();
        self.db
            .with_connection(|connection| {
                let next_seq = connection.query_row(
                    "SELECT COALESCE(MAX(seq), 0) + 1 FROM run_events WHERE run_id = ?1",
                    params![self.run_id.as_str()],
                    |row| row.get::<_, i64>(0),
                )?;
                connection.execute(
                    "INSERT INTO run_events (run_id, seq, event_type, payload_json)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![
                        self.run_id.as_str(),
                        next_seq,
                        event.event_type,
                        serde_json::to_string(&event.payload)?,
                    ],
                )?;
                Ok(())
            })
            .map_err(|error| AgentAdapterError::Runtime(error.to_string()))
    }
}

impl LoopCoordinator {
    pub fn new(db: Database) -> Self {
        Self {
            runs: RunRepository::new(db.clone()),
            tasks: InternalTaskRepository::new(db.clone()),
            guard: TaskGuard::new(db.clone()),
            fail_after_iteration_persist: Arc::new(AtomicBool::new(false)),
            db,
        }
    }

    pub fn run_task(
        &self,
        task_id: &TaskId,
        adapter: &mut impl AgentAdapter,
        verifier: &mut impl VerificationRunner,
        reviewer: &mut impl ChangeReviewer,
    ) -> Result<CoordinatorOutcome, CoordinatorError> {
        loop {
            let outcome = self.run_next_iteration(task_id, adapter, verifier, reviewer)?;
            if outcome.disposition.is_terminal() {
                return Ok(outcome);
            }
        }
    }

    pub fn run_next_iteration(
        &self,
        task_id: &TaskId,
        adapter: &mut impl AgentAdapter,
        verifier: &mut impl VerificationRunner,
        reviewer: &mut impl ChangeReviewer,
    ) -> Result<CoordinatorOutcome, CoordinatorError> {
        if let Some((run_id, sequence)) = self.interrupted_iteration_for_task(task_id)? {
            self.block_interrupted_iteration(task_id, &run_id, sequence)?;
            return Err(CoordinatorError::InterruptedIteration { run_id, sequence });
        }
        let active_run = self.runs.active_for_task(task_id)?;
        let initial_guarded = match self
            .guard
            .validate_task(task_id, active_run.as_ref().map(|run| &run.id))
        {
            Ok(guarded) => guarded,
            Err(error) => {
                if let Some(run) = &active_run {
                    self.block_run_for_guard_failure(task_id, &run.id, &error.to_string())?;
                }
                return Err(error.into());
            }
        };
        if let Some(run) = &active_run {
            if run.adapter_kind != adapter.kind() {
                return Err(CoordinatorError::AdapterKindMismatch);
            }
        }
        let availability = adapter.check_available()?;
        if availability.status != AdapterAvailabilityStatus::Available {
            return Err(CoordinatorError::AdapterUnavailable {
                kind: availability.kind,
                reason: availability
                    .reason
                    .unwrap_or_else(|| "required adapter capabilities are unavailable".to_string()),
            });
        }
        let run = match active_run {
            Some(run) => run,
            None => self.runs.start_execution(task_id, adapter.kind())?,
        };
        let guarded = match self.guard.validate_task(task_id, Some(&run.id)) {
            Ok(guarded) => guarded,
            Err(error) => {
                self.fail_run_before_execution(&initial_guarded, &run, &error.to_string())?;
                return Err(error.into());
            }
        };
        let history = self.load_history(&run.id)?;
        if let Some(disposition) = history.last_disposition.filter(|value| value.is_terminal()) {
            return Ok(CoordinatorOutcome {
                run,
                disposition,
                iterations: history.usage.iterations,
            });
        }

        let sequence = history.usage.iterations + 1;
        let context = IterationContext {
            run_id: run.id.clone(),
            task_id: guarded.task.id.clone(),
            sequence,
            project_root: guarded.project.root_path.clone(),
            source_snapshot_id: guarded.contract.source_snapshot_id.clone(),
            source_snapshot_hash: guarded.contract.source_snapshot_hash.clone(),
            task_context_hash: guarded.task.task_context_hash.clone(),
            task_title: guarded.task.title.clone(),
            task_body: guarded.task.body.clone(),
            contract: guarded.contract.terms.clone(),
            previous_state_hash: history.last_state_hash.clone(),
            previous_failure_class: history.last_failure_class.clone(),
        };
        let event_sink: Arc<dyn AgentEventSink> = Arc::new(SqliteRunEventSink {
            db: self.db.clone(),
            run_id: run.id.clone(),
        });
        let proposal = match adapter.propose_streaming(&context, event_sink.clone()) {
            Ok(proposal) => proposal,
            Err(error) => {
                self.fail_run_before_execution(&initial_guarded, &run, &error.to_string())?;
                return Err(error.into());
            }
        };
        let guard = self.guard.authorize(&guarded, &proposal, history.usage);
        if let Err(error) = self.prepare_iteration(&run, sequence, &proposal, &guard) {
            self.fail_run_before_execution(&guarded, &run, &error.to_string())?;
            return Err(error);
        }

        let (result, verification, review, progress, disposition, post_guard_reason) =
            if guard.status == GuardStatus::Authorized {
                let before = match WorkspaceSnapshot::capture(&guarded.project.root_path) {
                    Ok(snapshot) => snapshot,
                    Err(error) => {
                        self.block_interrupted_iteration(task_id, &run.id, sequence)?;
                        return Err(error.into());
                    }
                };
                let mut result = match adapter.execute_streaming(
                    &context,
                    &proposal,
                    &guard.authorized_actions,
                    event_sink,
                ) {
                    Ok(result) => result,
                    Err(error) => {
                        self.block_interrupted_iteration(task_id, &run.id, sequence)?;
                        return Err(error.into());
                    }
                };
                let after = match WorkspaceSnapshot::capture(&guarded.project.root_path) {
                    Ok(snapshot) => snapshot,
                    Err(error) => {
                        self.block_interrupted_iteration(task_id, &run.id, sequence)?;
                        return Err(error.into());
                    }
                };
                let actual_changed_files = before.changed_files(&after);
                let adapter_state_hash = result.observed_state_hash.clone();
                let adapter_changed_files = result.changed_files.clone();
                let adapter_runtime = result.metadata.clone();
                result.observed_state_hash = after.state_hash();
                result.changed_files = actual_changed_files.clone();
                result.metadata = json!({
                    "adapter_runtime": adapter_runtime,
                    "adapter_observed_state_hash": adapter_state_hash,
                    "adapter_reported_changed_files": adapter_changed_files,
                    "workspace_observed_changed_files": actual_changed_files,
                });
                let post_guard =
                    self.guard
                        .inspect_result(&guarded, &run.id, &guard, &result.changed_files);
                if let Err(error) = post_guard {
                    let reason = error.to_string();
                    (
                        result,
                        VerificationResult::not_run(
                            "verification was not run because post-execution guard failed",
                        ),
                        ReviewerResult::blocked(
                            "review was not run because post-execution guard failed",
                        ),
                        ProgressEvaluation {
                            status: ProgressStatus::NoProgress,
                            signals: Vec::new(),
                            no_progress_class: Some("post_execution_guard".to_string()),
                        },
                        CoordinatorDisposition::Escalated,
                        Some(reason),
                    )
                } else {
                    let verification_context = VerificationContext {
                        iteration: context.clone(),
                        authorized_commands: guard
                            .authorized_actions
                            .iter()
                            .filter(|action| {
                                action.class == crate::agent::adapter::ActionClass::RunVerification
                            })
                            .map(|action| action.target.clone())
                            .collect(),
                    };
                    let verification = match verifier.verify(&verification_context, &result) {
                        Ok(verification) => verification,
                        Err(error) => {
                            self.block_interrupted_iteration(task_id, &run.id, sequence)?;
                            return Err(error.into());
                        }
                    };
                    let review_context = match self.review_context(&guarded, &context) {
                        Ok(context) => context,
                        Err(error) => {
                            self.block_interrupted_iteration(task_id, &run.id, sequence)?;
                            return Err(error);
                        }
                    };
                    let review = match reviewer.review(&review_context, &result, &verification) {
                        Ok(review) => review,
                        Err(error) => {
                            self.block_interrupted_iteration(task_id, &run.id, sequence)?;
                            return Err(error.into());
                        }
                    };
                    let progress = evaluate_progress(
                        history.last_state_hash.as_deref(),
                        history.last_failure_class.as_deref(),
                        &result,
                        &verification,
                        &review,
                    );
                    match self.guard.validate_task(task_id, Some(&run.id)) {
                        Ok(_) => {
                            let disposition = decide(
                                &guarded,
                                history.usage,
                                history.consecutive_no_progress,
                                &result,
                                &verification,
                                &review,
                                &progress,
                            );
                            (result, verification, review, progress, disposition, None)
                        }
                        Err(error) => (
                            result,
                            verification,
                            review,
                            progress,
                            CoordinatorDisposition::Escalated,
                            Some(error.to_string()),
                        ),
                    }
                }
            } else {
                let result = IterationResult::no_change(
                    history
                        .last_state_hash
                        .clone()
                        .unwrap_or_else(|| guarded.task.task_context_hash.clone()),
                )
                .with_summary("Task Guard rejected the proposal before execution");
                let verification = VerificationResult::not_run(
                    "verification was not run because execution was not authorized",
                );
                let review = ReviewerResult::blocked(
                    "review was not run because execution was not authorized",
                );
                let progress = ProgressEvaluation {
                    status: ProgressStatus::NoProgress,
                    signals: Vec::new(),
                    no_progress_class: Some("guard_rejection".to_string()),
                };
                let disposition = match guard.status {
                    GuardStatus::ApprovalRequired => CoordinatorDisposition::Paused,
                    GuardStatus::Forbidden => CoordinatorDisposition::Escalated,
                    GuardStatus::Authorized => unreachable!(),
                };
                (result, verification, review, progress, disposition, None)
            };

        self.finish_iteration(PersistIteration {
            guarded: &guarded,
            run: &run,
            sequence,
            guard: &guard,
            result: &result,
            verification: &verification,
            review: &review,
            progress: &progress,
            prior_usage: history.usage,
            post_guard_reason: post_guard_reason.as_deref(),
            disposition,
        })?;

        Ok(CoordinatorOutcome {
            run: self.runs.find(&run.id)?.ok_or(DbError::NotFound)?,
            disposition,
            iterations: sequence,
        })
    }

    pub fn task_status(&self, task_id: &TaskId) -> Result<TaskStatus, CoordinatorError> {
        Ok(self.tasks.find(task_id)?.ok_or(DbError::NotFound)?.status)
    }

    pub fn active_run(&self, task_id: &TaskId) -> Result<Option<Run>, CoordinatorError> {
        Ok(self.runs.active_for_task(task_id)?)
    }

    pub fn latest_run(&self, task_id: &TaskId) -> Result<Option<Run>, CoordinatorError> {
        self.db
            .with_connection(|connection| {
                connection
                    .query_row(
                        "SELECT id, task_id, loop_contract_id, source_snapshot_id,
                                source_snapshot_hash, task_context_hash, adapter_kind, status, attempt
                         FROM runs WHERE task_id = ?1 ORDER BY attempt DESC LIMIT 1",
                        params![task_id.as_str()],
                        |row| {
                            Ok(Run {
                                id: RunId::new(row.get::<_, String>(0)?),
                                task_id: TaskId::new(row.get::<_, String>(1)?),
                                loop_contract_id: crate::domain::ids::LoopContractId::new(
                                    row.get::<_, String>(2)?,
                                ),
                                source_snapshot_id:
                                    crate::domain::ids::SourceOfTruthSnapshotId::new(
                                        row.get::<_, String>(3)?,
                                    ),
                                source_snapshot_hash: row.get(4)?,
                                task_context_hash: row.get(5)?,
                                adapter_kind: row.get(6)?,
                                status: parse_run_status(&row.get::<_, String>(7)?),
                                attempt: row.get(8)?,
                            })
                        },
                    )
                    .optional()
                    .map_err(DbError::from)
            })
            .map_err(CoordinatorError::from)
    }

    pub fn run_events(&self, run_id: &RunId) -> Result<Vec<RunEventRecord>, CoordinatorError> {
        self.db
            .with_connection(|connection| {
                let mut statement = connection.prepare(
                    "SELECT seq, event_type, payload_json
                     FROM run_events WHERE run_id = ?1 ORDER BY seq, id",
                )?;
                let rows = statement.query_map(params![run_id.as_str()], |row| {
                    let payload: String = row.get(2)?;
                    Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, payload))
                })?;
                rows.map(|row| {
                    let (seq, event_type, payload) = row?;
                    Ok(RunEventRecord {
                        seq,
                        event_type,
                        payload: serde_json::from_str(&payload)?,
                    })
                })
                .collect()
            })
            .map_err(CoordinatorError::from)
    }

    pub fn iteration_result_metadata(
        &self,
        run_id: &RunId,
        sequence: i64,
    ) -> Result<serde_json::Value, CoordinatorError> {
        self.db
            .with_connection(|connection| {
                let metadata = connection.query_row(
                    "SELECT r.metadata_json FROM iteration_results r
                     JOIN run_iterations i ON i.id = r.iteration_id
                     WHERE i.run_id = ?1 AND i.sequence = ?2",
                    params![run_id.as_str(), sequence],
                    |row| row.get::<_, String>(0),
                )?;
                Ok(serde_json::from_str(&metadata)?)
            })
            .map_err(CoordinatorError::from)
    }

    pub fn iteration_count_for_task(&self, task_id: &TaskId) -> Result<i64, CoordinatorError> {
        self.db
            .with_connection(|connection| {
                connection
                    .query_row(
                        "SELECT COUNT(i.id) FROM run_iterations i
                         JOIN runs r ON r.id = i.run_id WHERE r.task_id = ?1",
                        params![task_id.as_str()],
                        |row| row.get(0),
                    )
                    .map_err(DbError::from)
            })
            .map_err(CoordinatorError::from)
    }

    pub fn run_count_for_task(&self, task_id: &TaskId) -> Result<i64, CoordinatorError> {
        self.db
            .with_connection(|connection| {
                connection
                    .query_row(
                        "SELECT COUNT(*) FROM runs WHERE task_id = ?1",
                        params![task_id.as_str()],
                        |row| row.get(0),
                    )
                    .map_err(DbError::from)
            })
            .map_err(CoordinatorError::from)
    }

    #[doc(hidden)]
    pub fn fail_after_iteration_persist_for_test(&self) {
        self.fail_after_iteration_persist
            .store(true, Ordering::SeqCst);
    }

    pub fn audit_run(&self, run_id: &RunId) -> Result<RunAudit, CoordinatorError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT i.sequence,
                        EXISTS(SELECT 1 FROM agent_proposals p WHERE p.iteration_id = i.id),
                        EXISTS(SELECT 1 FROM guard_decisions g WHERE g.iteration_id = i.id),
                        EXISTS(SELECT 1 FROM iteration_results r WHERE r.iteration_id = i.id),
                        EXISTS(SELECT 1 FROM verification_results v WHERE v.iteration_id = i.id),
                        EXISTS(SELECT 1 FROM reviewer_results rr WHERE rr.iteration_id = i.id),
                        EXISTS(SELECT 1 FROM progress_evaluations pe WHERE pe.iteration_id = i.id),
                        EXISTS(SELECT 1 FROM coordinator_dispositions cd WHERE cd.iteration_id = i.id),
                        (SELECT COUNT(*) FROM material_agent_decisions md WHERE md.iteration_id = i.id),
                        COALESCE(cd.disposition, 'escalated')
                 FROM run_iterations i
                 LEFT JOIN coordinator_dispositions cd ON cd.iteration_id = i.id
                 WHERE i.run_id = ?1 ORDER BY i.sequence",
            )?;
            let rows = statement.query_map(params![run_id.as_str()], |row| {
                Ok(IterationAudit {
                    sequence: row.get(0)?,
                    proposal_persisted: row.get(1)?,
                    guard_persisted: row.get(2)?,
                    result_persisted: row.get(3)?,
                    verification_persisted: row.get(4)?,
                    review_persisted: row.get(5)?,
                    progress_persisted: row.get(6)?,
                    disposition_persisted: row.get(7)?,
                    material_decisions_persisted: row.get(8)?,
                    disposition: parse_disposition(&row.get::<_, String>(9)?),
                })
            })?;
            Ok(RunAudit {
                iterations: rows.collect::<Result<Vec<_>, _>>()?,
            })
        })
        .map_err(CoordinatorError::from)
    }

    pub fn open_escalation(
        &self,
        task_id: &TaskId,
    ) -> Result<Option<HumanEscalation>, CoordinatorError> {
        self.db
            .with_connection(|connection| {
                connection
                    .query_row(
                        "SELECT reason, options_json FROM decisions
                         WHERE task_id = ?1 AND status = 'open'
                         ORDER BY created_at DESC, rowid DESC LIMIT 1",
                        params![task_id.as_str()],
                        |row| {
                            let reason: String = row.get(0)?;
                            let packet_json: String = row.get(1)?;
                            Ok((reason, packet_json))
                        },
                    )
                    .optional()?
                    .map(|(reason, packet_json)| {
                        let packet: EscalationPacket = serde_json::from_str(&packet_json)?;
                        Ok(HumanEscalation {
                            reason,
                            affected_boundary: packet.affected_boundary,
                            evidence: packet.evidence,
                            options: packet.options,
                            recommendation: packet.recommendation,
                            resumes_after: packet.resumes_after,
                        })
                    })
                    .transpose()
            })
            .map_err(CoordinatorError::from)
    }

    pub fn resolve_escalation_for_retry(
        &self,
        task_id: &TaskId,
        resolution: &str,
    ) -> Result<(), CoordinatorError> {
        if resolution.trim().is_empty() {
            return Err(CoordinatorError::EmptyResolution);
        }
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let task = transaction
                .query_row(
                    "SELECT demand_id, status FROM internal_tasks WHERE id = ?1",
                    params![task_id.as_str()],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                )
                .optional()?
                .ok_or(DbError::NotFound)?;
            if task.1 != "blocked" {
                return Err(DbError::InvalidTaskStatus);
            }
            let changed = transaction.execute(
                "UPDATE decisions
                 SET status = 'resolved', resolution = ?1, resolved_at = CURRENT_TIMESTAMP
                 WHERE id = (
                   SELECT id FROM decisions
                   WHERE task_id = ?2 AND status = 'open'
                   ORDER BY created_at DESC, rowid DESC LIMIT 1
                 )",
                params![resolution, task_id.as_str()],
            )?;
            if changed == 0 {
                return Err(DbError::NotFound);
            }
            transaction.execute(
                "UPDATE internal_tasks SET status = 'ready', updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?1",
                params![task_id.as_str()],
            )?;
            transaction.execute(
                "UPDATE demands SET status = 'planned', updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?1",
                params![task.0],
            )?;
            transaction.commit()?;
            Ok(())
        })?;
        Ok(())
    }

    fn interrupted_iteration_for_task(
        &self,
        task_id: &TaskId,
    ) -> Result<Option<(RunId, i64)>, CoordinatorError> {
        self.db
            .with_connection(|connection| {
                connection
                    .query_row(
                        "SELECT r.id, i.sequence FROM run_iterations i
                         JOIN runs r ON r.id = i.run_id
                         WHERE r.task_id = ?1
                           AND (
                             i.status = 'prepared'
                             OR (
                               i.status = 'interrupted'
                               AND EXISTS (
                                 SELECT 1 FROM decisions d
                                 WHERE d.run_id = r.id AND d.status = 'open'
                               )
                             )
                           )
                         ORDER BY r.attempt DESC, i.sequence DESC LIMIT 1",
                        params![task_id.as_str()],
                        |row| Ok((RunId::new(row.get::<_, String>(0)?), row.get(1)?)),
                    )
                    .optional()
                    .map_err(DbError::from)
            })
            .map_err(CoordinatorError::from)
    }

    fn prepare_iteration(
        &self,
        run: &Run,
        sequence: i64,
        proposal: &AgentProposal,
        guard: &GuardDecision,
    ) -> Result<(), CoordinatorError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let iteration_id = id("iteration");
            transaction.execute(
                "INSERT INTO run_iterations
                 (id, run_id, sequence, status, observed_state_hash)
                 VALUES (?1, ?2, ?3, 'prepared', '')",
                params![iteration_id, run.id.as_str(), sequence],
            )?;
            persist_proposal_and_guard(&transaction, &iteration_id, proposal, guard)?;
            let next_event_seq = transaction.query_row(
                "SELECT COALESCE(MAX(seq), 0) + 1 FROM run_events WHERE run_id = ?1",
                params![run.id.as_str()],
                |row| row.get::<_, i64>(0),
            )?;
            transaction.execute(
                "INSERT INTO run_events (run_id, seq, event_type, payload_json)
                 VALUES (?1, ?2, 'iteration_prepared', ?3)",
                params![
                    run.id.as_str(),
                    next_event_seq,
                    json_text(&json!({ "sequence": sequence }))?,
                ],
            )?;
            transaction.commit()?;
            Ok(())
        })?;
        Ok(())
    }

    fn block_interrupted_iteration(
        &self,
        task_id: &TaskId,
        run_id: &RunId,
        sequence: i64,
    ) -> Result<(), CoordinatorError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let demand_id = transaction.query_row(
                "SELECT demand_id FROM internal_tasks WHERE id = ?1",
                params![task_id.as_str()],
                |row| row.get::<_, String>(0),
            )?;
            transaction.execute(
                "UPDATE runs SET status = 'blocked', finished_at = CURRENT_TIMESTAMP,
                                 stop_reason = 'interrupted iteration requires review'
                 WHERE id = ?1",
                params![run_id.as_str()],
            )?;
            transaction.execute(
                "UPDATE run_iterations SET status = 'interrupted', finished_at = CURRENT_TIMESTAMP
                 WHERE run_id = ?1 AND sequence = ?2 AND status = 'prepared'",
                params![run_id.as_str(), sequence],
            )?;
            transaction.execute(
                "UPDATE internal_tasks SET status = 'blocked', updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?1",
                params![task_id.as_str()],
            )?;
            transaction.execute(
                "UPDATE demands SET status = 'blocked', updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?1",
                params![demand_id],
            )?;
            let existing = transaction.query_row(
                "SELECT COUNT(*) FROM decisions
                 WHERE task_id = ?1 AND run_id = ?2 AND status = 'open'",
                params![task_id.as_str(), run_id.as_str()],
                |row| row.get::<_, i64>(0),
            )?;
            if existing == 0 {
                let packet = EscalationPacket {
                    affected_boundary: "runtime_recovery".to_string(),
                    evidence: vec![format!(
                        "Iteration {sequence} was durably prepared but did not reach an atomic completion record"
                    )],
                    options: vec![
                        "Inspect the workspace and authorize a fresh attempt".to_string(),
                        "Restore the workspace manually and cancel the task".to_string(),
                    ],
                    recommendation: "Inspect the partial workspace before authorizing any retry".to_string(),
                    resumes_after: "A user resolves the recovery decision after checking the workspace.".to_string(),
                };
                transaction.execute(
                    "INSERT INTO decisions
                     (id, project_id, demand_id, task_id, run_id, status, reason,
                      question, options_json)
                     SELECT ?1, project_id, demand_id, id, ?2, 'open', ?3, ?4, ?5
                     FROM internal_tasks WHERE id = ?6",
                    params![
                        id("decision"),
                        run_id.as_str(),
                        "An interrupted iteration may have partially changed the workspace",
                        "Review the partial workspace before choosing whether to retry.",
                        json_text(&packet)?,
                        task_id.as_str(),
                    ],
                )?;
            }
            transaction.commit()?;
            Ok(())
        })?;
        Ok(())
    }

    fn fail_run_before_execution(
        &self,
        guarded: &GuardedTask,
        run: &Run,
        reason: &str,
    ) -> Result<(), CoordinatorError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            transaction.execute(
                "UPDATE runs SET status = 'failed', finished_at = CURRENT_TIMESTAMP,
                                 stop_reason = ?1 WHERE id = ?2",
                params![reason, run.id.as_str()],
            )?;
            transaction.execute(
                "UPDATE internal_tasks SET status = 'ready', updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?1",
                params![guarded.task.id.as_str()],
            )?;
            transaction.execute(
                "UPDATE demands SET status = 'planned', updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?1",
                params![guarded.task.demand_id.as_str()],
            )?;
            transaction.commit()?;
            Ok(())
        })?;
        Ok(())
    }

    fn block_run_for_guard_failure(
        &self,
        task_id: &TaskId,
        run_id: &RunId,
        reason: &str,
    ) -> Result<(), CoordinatorError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let (project_id, demand_id) = transaction.query_row(
                "SELECT project_id, demand_id FROM internal_tasks WHERE id = ?1",
                params![task_id.as_str()],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )?;
            transaction.execute(
                "UPDATE runs SET status = 'blocked', finished_at = CURRENT_TIMESTAMP,
                                 stop_reason = ?1 WHERE id = ?2",
                params![reason, run_id.as_str()],
            )?;
            transaction.execute(
                "UPDATE internal_tasks SET status = 'blocked', updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?1",
                params![task_id.as_str()],
            )?;
            transaction.execute(
                "UPDATE demands SET status = 'blocked', updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?1",
                params![demand_id],
            )?;
            let packet = EscalationPacket {
                affected_boundary: "execution_authority".to_string(),
                evidence: vec![reason.to_string()],
                options: vec![
                    "Restore the confirmed execution-authority files and retry".to_string(),
                    "Create and confirm a replacement contract".to_string(),
                    "Cancel the task".to_string(),
                ],
                recommendation:
                    "Restore or replace the stale authority before authorizing another run"
                        .to_string(),
                resumes_after:
                    "A user resolves this decision after the authority is current again."
                        .to_string(),
            };
            transaction.execute(
                "INSERT INTO decisions
                 (id, project_id, demand_id, task_id, run_id, status, reason,
                  question, options_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'open', ?6, ?7, ?8)",
                params![
                    id("decision"),
                    project_id,
                    demand_id,
                    task_id.as_str(),
                    run_id.as_str(),
                    reason,
                    "Resolve the stale execution authority before retrying this task.",
                    json_text(&packet)?,
                ],
            )?;
            transaction.commit()?;
            Ok(())
        })?;
        Ok(())
    }

    fn load_history(&self, run_id: &RunId) -> Result<RunHistory, CoordinatorError> {
        self.db
            .with_connection(|connection| {
                let usage = connection.query_row(
                    "SELECT COUNT(i.id), COALESCE(SUM(r.output_bytes), 0),
                            COALESCE(SUM(r.agent_turns), 0),
                            COALESCE(SUM(r.wall_clock_seconds), 0),
                            COALESCE(MAX(r.max_command_seconds), 0)
                     FROM run_iterations i
                     LEFT JOIN iteration_results r ON r.iteration_id = i.id
                     WHERE i.run_id = ?1",
                    params![run_id.as_str()],
                    |row| {
                        Ok(BudgetUsage {
                            iterations: row.get(0)?,
                            output_bytes: row.get(1)?,
                            agent_turns: row.get(2)?,
                            wall_clock_seconds: row.get(3)?,
                            max_command_seconds: row.get(4)?,
                        })
                    },
                )?;
                let latest = connection
                    .query_row(
                        "SELECT r.observed_state_hash, v.failure_class, d.disposition
                         FROM run_iterations i
                         JOIN iteration_results r ON r.iteration_id = i.id
                         JOIN verification_results v ON v.iteration_id = i.id
                         JOIN coordinator_dispositions d ON d.iteration_id = i.id
                         WHERE i.run_id = ?1 ORDER BY i.sequence DESC LIMIT 1",
                        params![run_id.as_str()],
                        |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, Option<String>>(1)?,
                                parse_disposition(&row.get::<_, String>(2)?),
                            ))
                        },
                    )
                    .optional()?;
                let consecutive_no_progress = connection.query_row(
                    "SELECT COUNT(*) FROM progress_evaluations pe
                     JOIN run_iterations i ON i.id = pe.iteration_id
                     WHERE i.run_id = ?1 AND pe.progress_status = 'no_progress'
                       AND i.sequence > COALESCE((
                         SELECT MAX(i2.sequence) FROM progress_evaluations pe2
                         JOIN run_iterations i2 ON i2.id = pe2.iteration_id
                         WHERE i2.run_id = ?1 AND pe2.progress_status = 'progress'
                       ), 0)",
                    params![run_id.as_str()],
                    |row| row.get::<_, i64>(0),
                )?;
                Ok(RunHistory {
                    usage,
                    last_state_hash: latest.as_ref().map(|value| value.0.clone()),
                    last_failure_class: latest.as_ref().and_then(|value| value.1.clone()),
                    last_disposition: latest.map(|value| value.2),
                    consecutive_no_progress,
                })
            })
            .map_err(CoordinatorError::from)
    }

    fn review_context(
        &self,
        guarded: &GuardedTask,
        iteration: &IterationContext,
    ) -> Result<ReviewContext, CoordinatorError> {
        let snapshot = crate::db::repositories::SourceOfTruthRepository::new(self.db.clone())
            .find(&guarded.contract.source_snapshot_id)?
            .ok_or(DbError::NotFound)?;
        let snapshot_dir = snapshot
            .manifest_path
            .parent()
            .ok_or_else(|| CoordinatorError::InvalidSnapshotPath(snapshot.manifest_path.clone()))?;
        let source_of_truth = SOURCE_OF_TRUTH_FILES
            .iter()
            .map(|name| {
                let path = snapshot_dir.join(name);
                let bytes = read_file_within_root(&guarded.project.root_path, &path)?;
                let content = String::from_utf8(bytes)
                    .map_err(|_| CoordinatorError::InvalidSourceOfTruthUtf8(path))?;
                Ok(SourceOfTruthDocument {
                    name: (*name).to_string(),
                    content,
                })
            })
            .collect::<Result<Vec<_>, CoordinatorError>>()?;
        Ok(ReviewContext {
            iteration: iteration.clone(),
            source_of_truth,
        })
    }

    fn finish_iteration(&self, record: PersistIteration<'_>) -> Result<(), CoordinatorError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let iteration_id = transaction.query_row(
                "SELECT id FROM run_iterations
                 WHERE run_id = ?1 AND sequence = ?2 AND status = 'prepared'",
                params![record.run.id.as_str(), record.sequence],
                |row| row.get::<_, String>(0),
            )?;
            transaction.execute(
                "INSERT INTO iteration_results
                 (id, iteration_id, status, observed_state_hash, changed_files_json,
                  summary, change_summary, completion_recommended, output_bytes, agent_turns,
                  wall_clock_seconds, max_command_seconds, metadata_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    id("result"),
                    iteration_id,
                    enum_json(&record.result.status)?,
                    record.result.observed_state_hash,
                    json_text(&record.result.changed_files)?,
                    record.result.summary,
                    record.result.change_summary,
                    record.result.completion_recommended,
                    record.result.output_bytes,
                    record.result.agent_turns,
                    record.result.wall_clock_seconds,
                    record.result.max_command_seconds,
                    json_text(&record.result.metadata)?,
                ],
            )?;
            transaction.execute(
                "INSERT INTO verification_results
                 (id, iteration_id, status, failure_class, summary, evidence_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    id("verification"),
                    iteration_id,
                    enum_json(&record.verification.status)?,
                    record.verification.failure_class,
                    record.verification.summary,
                    json_text(&record.verification.evidence)?,
                ],
            )?;
            transaction.execute(
                "INSERT INTO reviewer_results
                 (id, iteration_id, status, findings_json, finding_details_json, summary,
                  criterion_results_json, evidence_results_json,
                  source_snapshot_id, source_snapshot_hash)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    id("review"),
                    iteration_id,
                    enum_json(&record.review.status)?,
                    json_text(&record.review.findings)?,
                    json_text(&record.review.finding_details)?,
                    record.review.summary,
                    json_text(&record.review.criterion_results)?,
                    json_text(&record.review.evidence_results)?,
                    record.guarded.contract.source_snapshot_id.as_str(),
                    record.guarded.contract.source_snapshot_hash,
                ],
            )?;
            transaction.execute(
                "INSERT INTO progress_evaluations
                 (id, iteration_id, progress_status, signals_json, no_progress_class)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    id("progress"),
                    iteration_id,
                    enum_json(&record.progress.status)?,
                    json_text(&record.progress.signals)?,
                    record.progress.no_progress_class,
                ],
            )?;
            transaction.execute(
                "INSERT INTO coordinator_dispositions
                 (id, iteration_id, disposition, reason_json)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    id("disposition"),
                    iteration_id,
                    record.disposition.as_str(),
                    json_text(&json!({
                        "guard": record.guard.reasons,
                        "verification": record.verification.summary,
                        "review": record.review.summary,
                        "progress": record.progress.signals,
                    }))?,
                ],
            )?;
            transaction.execute(
                "UPDATE run_iterations
                 SET status = 'completed', observed_state_hash = ?1,
                     finished_at = CURRENT_TIMESTAMP
                 WHERE id = ?2",
                params![record.result.observed_state_hash, iteration_id],
            )?;
            let next_event_seq = transaction.query_row(
                "SELECT COALESCE(MAX(seq), 0) + 1 FROM run_events WHERE run_id = ?1",
                params![record.run.id.as_str()],
                |row| row.get::<_, i64>(0),
            )?;
            transaction.execute(
                "INSERT INTO run_events (run_id, seq, event_type, payload_json)
                 VALUES (?1, ?2, 'iteration_persisted', ?3)",
                params![
                    record.run.id.as_str(),
                    next_event_seq,
                    json_text(&json!({
                        "sequence": record.sequence,
                        "disposition": record.disposition,
                    }))?,
                ],
            )?;
            if matches!(
                record.disposition,
                CoordinatorDisposition::Paused | CoordinatorDisposition::Escalated
            ) {
                let reason = disposition_reasons(&record);
                let packet = EscalationPacket {
                    affected_boundary: affected_boundary(record.guard),
                    evidence: vec![
                        record.verification.summary.clone(),
                        record.review.summary.clone(),
                    ],
                    options: vec![
                        "Approve a narrowly scoped contract change".to_string(),
                        "Keep the current boundary and revise the task".to_string(),
                        "Cancel this task run".to_string(),
                    ],
                    recommendation: recommendation(record.guard.status),
                    resumes_after: "A user resolves this decision and a current confirmed contract authorizes the next iteration.".to_string(),
                };
                transaction.execute(
                    "INSERT INTO decisions
                     (id, project_id, demand_id, task_id, run_id, status, reason,
                      question, options_json)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'open', ?6, ?7, ?8)",
                    params![
                        id("decision"),
                        record.guarded.task.project_id.as_str(),
                        record.guarded.task.demand_id.as_str(),
                        record.guarded.task.id.as_str(),
                        record.run.id.as_str(),
                        reason,
                        "Choose the smallest boundary-safe way to resume this task.",
                        json_text(&packet)?,
                    ],
                )?;
            }
            persist_workflow_statuses(&transaction, &record)?;
            if self
                .fail_after_iteration_persist
                .swap(false, Ordering::SeqCst)
            {
                return Err(DbError::InjectedPersistenceFailure);
            }
            transaction.commit()?;
            Ok(())
        })?;
        Ok(())
    }
}

fn persist_proposal_and_guard(
    transaction: &rusqlite::Transaction<'_>,
    iteration_id: &str,
    proposal: &AgentProposal,
    guard: &GuardDecision,
) -> Result<(), DbError> {
    transaction.execute(
        "INSERT INTO agent_proposals
         (id, iteration_id, goal, understanding_json, planned_steps_json,
          expected_files_json, requested_actions_json, verification_intent_json,
          uncertainty_json, contract_clauses_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            id("proposal"),
            iteration_id,
            proposal.goal,
            json_text(&proposal.current_understanding)?,
            json_text(&proposal.planned_steps)?,
            json_text(&proposal.expected_files)?,
            json_text(&proposal.requested_actions)?,
            json_text(&proposal.verification_intent)?,
            json_text(&proposal.known_uncertainty)?,
            json_text(&proposal.contract_clauses)?,
        ],
    )?;
    transaction.execute(
        "INSERT INTO guard_decisions
         (id, iteration_id, status, authorized_actions_json,
          rejected_actions_json, reason_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            id("guard"),
            iteration_id,
            guard.status.as_str(),
            json_text(&guard.authorized_actions)?,
            json_text(&guard.rejected_actions)?,
            json_text(&guard.reasons)?,
        ],
    )?;
    for decision in &proposal.material_decisions {
        transaction.execute(
            "INSERT INTO material_agent_decisions
             (id, iteration_id, decision_class, category, decision, rationale,
              authority_source)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                id("material_decision"),
                iteration_id,
                enum_json(&decision.decision_class)?,
                decision.category,
                decision.decision,
                decision.rationale,
                decision.authority_source,
            ],
        )?;
    }
    Ok(())
}

fn persist_workflow_statuses(
    transaction: &rusqlite::Transaction<'_>,
    record: &PersistIteration<'_>,
) -> Result<(), DbError> {
    let statuses = match record.disposition {
        CoordinatorDisposition::Continue | CoordinatorDisposition::Retry => return Ok(()),
        CoordinatorDisposition::Passed => ("passed", "passed", "awaiting_acceptance"),
        CoordinatorDisposition::Paused | CoordinatorDisposition::Escalated => {
            ("blocked", "blocked", "blocked")
        }
        CoordinatorDisposition::Failed => ("failed", "failed", "blocked"),
    };
    transaction.execute(
        "UPDATE internal_tasks SET status = ?1, updated_at = CURRENT_TIMESTAMP WHERE id = ?2",
        params![statuses.0, record.guarded.task.id.as_str()],
    )?;
    transaction.execute(
        "UPDATE runs SET status = ?1, finished_at = CURRENT_TIMESTAMP WHERE id = ?2",
        params![statuses.1, record.run.id.as_str()],
    )?;
    transaction.execute(
        "UPDATE demands SET status = ?1, updated_at = CURRENT_TIMESTAMP WHERE id = ?2",
        params![statuses.2, record.guarded.task.demand_id.as_str()],
    )?;
    Ok(())
}

fn decide(
    guarded: &GuardedTask,
    usage: BudgetUsage,
    consecutive_no_progress: i64,
    result: &IterationResult,
    verification: &VerificationResult,
    review: &ReviewerResult,
    progress: &ProgressEvaluation,
) -> CoordinatorDisposition {
    if current_budget_violation(guarded, usage, result).is_some() {
        return CoordinatorDisposition::Paused;
    }
    if result.completion_recommended
        && !result.change_summary.trim().is_empty()
        && !result.changed_files.is_empty()
        && verification.status == VerificationStatus::Passed
        && evidence_is_nonempty(&verification.evidence)
        && review.status == ReviewerStatus::Approved
        && !guarded.contract.terms.success_criteria.is_empty()
        && guarded
            .contract
            .terms
            .success_criteria
            .iter()
            .all(|criterion| review.criterion_results.get(criterion) == Some(&true))
        && !guarded.contract.terms.evidence_required.is_empty()
        && guarded
            .contract
            .terms
            .evidence_required
            .iter()
            .all(|evidence| review.evidence_results.get(evidence) == Some(&true))
    {
        return CoordinatorDisposition::Passed;
    }
    let no_progress = if progress.status == ProgressStatus::NoProgress {
        consecutive_no_progress + 1
    } else {
        0
    };
    if no_progress >= guarded.contract.terms.budgets.no_progress_attempts {
        return CoordinatorDisposition::Paused;
    }
    if usage.iterations + 1 >= guarded.contract.terms.budgets.max_attempts {
        return CoordinatorDisposition::Paused;
    }
    if review.status == ReviewerStatus::Blocked {
        return CoordinatorDisposition::Paused;
    }
    if verification.status == VerificationStatus::Failed
        || review.status == ReviewerStatus::ChangesRequested
    {
        CoordinatorDisposition::Retry
    } else {
        CoordinatorDisposition::Continue
    }
}

fn evidence_is_nonempty(evidence: &serde_json::Value) -> bool {
    match evidence {
        serde_json::Value::Null => false,
        serde_json::Value::Bool(_) | serde_json::Value::Number(_) => true,
        serde_json::Value::String(value) => !value.trim().is_empty(),
        serde_json::Value::Array(values) => !values.is_empty(),
        serde_json::Value::Object(values) => !values.is_empty(),
    }
}

fn current_budget_violation(
    guarded: &GuardedTask,
    usage: BudgetUsage,
    result: &IterationResult,
) -> Option<String> {
    let budgets = &guarded.contract.terms.budgets;
    if usage.output_bytes + result.output_bytes > budgets.max_output_bytes {
        return Some("output budget exceeded during the current iteration".to_string());
    }
    if usage.agent_turns + result.agent_turns > budgets.max_agent_turns {
        return Some("agent turn budget exceeded during the current iteration".to_string());
    }
    if usage.wall_clock_seconds + result.wall_clock_seconds > budgets.max_wall_clock_seconds {
        return Some("wall-clock budget exceeded during the current iteration".to_string());
    }
    if result.max_command_seconds > budgets.command_timeout_seconds {
        return Some("command timeout budget exceeded during the current iteration".to_string());
    }
    None
}

fn id(prefix: &str) -> String {
    format!("{}_{}", prefix, Uuid::new_v4().simple())
}

fn json_text(value: &impl Serialize) -> Result<String, serde_json::Error> {
    serde_json::to_string(value)
}

fn enum_json(value: &impl Serialize) -> Result<String, serde_json::Error> {
    Ok(serde_json::to_value(value)?
        .as_str()
        .unwrap_or_default()
        .to_string())
}

fn parse_disposition(value: &str) -> CoordinatorDisposition {
    match value {
        "continue" => CoordinatorDisposition::Continue,
        "retry" => CoordinatorDisposition::Retry,
        "passed" => CoordinatorDisposition::Passed,
        "paused" => CoordinatorDisposition::Paused,
        "failed" => CoordinatorDisposition::Failed,
        _ => CoordinatorDisposition::Escalated,
    }
}

fn parse_run_status(value: &str) -> crate::domain::run::RunStatus {
    match value {
        "preparing" => crate::domain::run::RunStatus::Preparing,
        "running" => crate::domain::run::RunStatus::Running,
        "verifying" => crate::domain::run::RunStatus::Verifying,
        "reviewing" => crate::domain::run::RunStatus::Reviewing,
        "passed" => crate::domain::run::RunStatus::Passed,
        "failed" => crate::domain::run::RunStatus::Failed,
        "cancelled" => crate::domain::run::RunStatus::Cancelled,
        "blocked" => crate::domain::run::RunStatus::Blocked,
        "policy_violation" => crate::domain::run::RunStatus::PolicyViolation,
        _ => crate::domain::run::RunStatus::Queued,
    }
}

fn disposition_reasons(record: &PersistIteration<'_>) -> String {
    let mut reasons = record.guard.reasons.clone();
    if let Some(reason) = record.post_guard_reason {
        reasons.push(reason.to_string());
    }
    if let Some(reason) =
        current_budget_violation(record.guarded, record.prior_usage, record.result)
    {
        reasons.push(reason);
    }
    if record.verification.status == VerificationStatus::Failed {
        reasons.push(record.verification.summary.clone());
    }
    if record.review.status != ReviewerStatus::Approved {
        reasons.push(record.review.summary.clone());
    }
    if record.progress.status == ProgressStatus::NoProgress {
        reasons.push(format!(
            "no observable progress: {}",
            record
                .progress
                .no_progress_class
                .as_deref()
                .unwrap_or("unknown")
        ));
    }
    reasons.retain(|reason| !reason.is_empty());
    if reasons.is_empty() {
        "The coordinator reached a configured stop condition.".to_string()
    } else {
        reasons.join("; ")
    }
}

fn affected_boundary(guard: &GuardDecision) -> String {
    guard
        .rejected_actions
        .first()
        .map(|action| format!("{:?}: {}", action.class, action.target))
        .unwrap_or_else(|| "execution budget or progress threshold".to_string())
}

fn recommendation(status: GuardStatus) -> String {
    match status {
        GuardStatus::Forbidden => {
            "Keep the forbidden action blocked and revise the implementation path inside the existing contract.".to_string()
        }
        GuardStatus::ApprovalRequired => {
            "Approve only the smallest explicit boundary change needed to continue.".to_string()
        }
        GuardStatus::Authorized => {
            "Review the accumulated evidence before increasing budgets or changing the task.".to_string()
        }
    }
}

struct RunHistory {
    usage: BudgetUsage,
    last_state_hash: Option<String>,
    last_failure_class: Option<String>,
    last_disposition: Option<CoordinatorDisposition>,
    consecutive_no_progress: i64,
}

struct PersistIteration<'a> {
    guarded: &'a GuardedTask,
    run: &'a Run,
    sequence: i64,
    guard: &'a GuardDecision,
    result: &'a IterationResult,
    verification: &'a VerificationResult,
    review: &'a ReviewerResult,
    progress: &'a ProgressEvaluation,
    prior_usage: BudgetUsage,
    post_guard_reason: Option<&'a str>,
    disposition: CoordinatorDisposition,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct EscalationPacket {
    affected_boundary: String,
    evidence: Vec<String>,
    options: Vec<String>,
    recommendation: String,
    resumes_after: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanEscalation {
    pub reason: String,
    pub affected_boundary: String,
    pub evidence: Vec<String>,
    pub options: Vec<String>,
    pub recommendation: String,
    pub resumes_after: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoordinatorOutcome {
    pub run: Run,
    pub disposition: CoordinatorDisposition,
    pub iterations: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunAudit {
    pub iterations: Vec<IterationAudit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IterationAudit {
    pub sequence: i64,
    pub proposal_persisted: bool,
    pub guard_persisted: bool,
    pub result_persisted: bool,
    pub verification_persisted: bool,
    pub review_persisted: bool,
    pub progress_persisted: bool,
    pub disposition_persisted: bool,
    pub material_decisions_persisted: i64,
    pub disposition: CoordinatorDisposition,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunEventRecord {
    pub seq: i64,
    pub event_type: String,
    pub payload: serde_json::Value,
}

#[derive(Debug, thiserror::Error)]
pub enum CoordinatorError {
    #[error(transparent)]
    Database(#[from] DbError),
    #[error(transparent)]
    Guard(#[from] super::task_guard::TaskGuardError),
    #[error(transparent)]
    Adapter(#[from] AgentAdapterError),
    #[error(transparent)]
    Review(#[from] ReviewError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("the active run uses a different adapter kind")]
    AdapterKindMismatch,
    #[error("adapter '{kind}' is unavailable: {reason}")]
    AdapterUnavailable { kind: String, reason: String },
    #[error(transparent)]
    PathAccess(#[from] PathAccessError),
    #[error("invalid Source of Truth snapshot path: {0}")]
    InvalidSnapshotPath(std::path::PathBuf),
    #[error("Source of Truth file is not valid UTF-8: {0}")]
    InvalidSourceOfTruthUtf8(std::path::PathBuf),
    #[error(transparent)]
    Workspace(#[from] WorkspaceSnapshotError),
    #[error(
        "run {run_id} contains interrupted iteration {sequence}; review is required before retry"
    )]
    InterruptedIteration { run_id: RunId, sequence: i64 },
    #[error("an escalation resolution must not be empty")]
    EmptyResolution,
}
