use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::agent::adapter::{
    AdapterAvailabilityStatus, AgentAdapter, AgentAdapterError, AgentEventSink, AgentProposal,
    IterationResult, IterationResultStatus,
};
use crate::agent::codex_runtime::sanitized_source_state_hash;
use crate::agent::events::AgentEvent;
use crate::agent::task_context::{
    IterationContext, ReviewContext, SourceOfTruthDocument, VerificationContext,
};
use crate::ai_dev_fs::execution_context::confirmed_execution_authority_matches;
use crate::ai_dev_fs::layout::SOURCE_OF_TRUTH_FILES;
use crate::ai_dev_fs::path_security::{read_file_within_root, PathAccessError};
use crate::ai_dev_fs::snapshot::{current_projection_matches, verify_snapshot};
pub use crate::db::repositories::RunEventRecord;

use crate::db::repositories::{
    DemandRepository, InternalTaskRepository, RunEventRepository, RunRepository,
};
use crate::db::{Database, DbError};
use crate::domain::demand::DemandStatus;
use crate::domain::ids::{DemandId, RunId, TaskId};
use crate::domain::run::{Run, RunStatus};
use crate::domain::task::TaskStatus;
use crate::services::evidence_service::{EvidenceService, EvidenceServiceError};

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
    run_events: RunEventRepository,
    tasks: InternalTaskRepository,
    guard: TaskGuard,
    fail_after_iteration_persist: Arc<AtomicBool>,
}

struct SqliteRunEventSink {
    run_events: RunEventRepository,
    run_id: RunId,
}

impl AgentEventSink for SqliteRunEventSink {
    fn emit(&self, event: AgentEvent) -> Result<(), AgentAdapterError> {
        let event = event.redacted();
        self.run_events
            .append(&self.run_id, &event.event_type, event.payload)
            .map(|_| ())
            .map_err(|error| AgentAdapterError::Runtime(error.to_string()))
    }
}

impl LoopCoordinator {
    pub fn new(db: Database) -> Self {
        Self {
            runs: RunRepository::new(db.clone()),
            run_events: RunEventRepository::new(db.clone()),
            tasks: InternalTaskRepository::new(db.clone()),
            guard: TaskGuard::new(db.clone()),
            fail_after_iteration_persist: Arc::new(AtomicBool::new(false)),
            db,
        }
    }

    pub fn run_task(
        &self,
        task_id: &TaskId,
        adapter: &mut dyn AgentAdapter,
        verifier: &mut dyn VerificationRunner,
        reviewer: &mut dyn ChangeReviewer,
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
        adapter: &mut dyn AgentAdapter,
        verifier: &mut dyn VerificationRunner,
        reviewer: &mut dyn ChangeReviewer,
    ) -> Result<CoordinatorOutcome, CoordinatorError> {
        self.run_next_iteration_for(None, task_id, adapter, verifier, reviewer)
    }

    pub fn prepare_run(
        &self,
        task_id: &TaskId,
        adapter_kind: &str,
    ) -> Result<Run, CoordinatorError> {
        self.guard.validate_task(task_id, None)?;
        Ok(self.runs.prepare_execution(task_id, adapter_kind)?)
    }

    pub fn execute_prepared_run(
        &self,
        run_id: &RunId,
        task_id: &TaskId,
        maker: &mut dyn AgentAdapter,
        verifier: &mut dyn VerificationRunner,
        checker: &mut dyn ChangeReviewer,
    ) -> Result<CoordinatorOutcome, CoordinatorError> {
        loop {
            let outcome =
                self.run_next_iteration_for(Some(run_id), task_id, maker, verifier, checker)?;
            if outcome.disposition.is_terminal() {
                return Ok(outcome);
            }
        }
    }

    fn run_next_iteration_for(
        &self,
        expected_run_id: Option<&RunId>,
        task_id: &TaskId,
        adapter: &mut dyn AgentAdapter,
        verifier: &mut dyn VerificationRunner,
        reviewer: &mut dyn ChangeReviewer,
    ) -> Result<CoordinatorOutcome, CoordinatorError> {
        if let Some((run_id, sequence, needs_blocking)) =
            self.interrupted_iteration_for_task(task_id)?
        {
            if needs_blocking {
                self.block_interrupted_iteration(task_id, &run_id, sequence)?;
            }
            return Err(CoordinatorError::InterruptedIteration { run_id, sequence });
        }
        let active_run = self.runs.active_for_task(task_id)?;
        if expected_run_id.is_some_and(|expected| {
            active_run
                .as_ref()
                .is_none_or(|active| active.id != *expected)
        }) {
            return Err(CoordinatorError::PreparedRunMismatch);
        }
        if let Some(run) = &active_run {
            if self.cancellation_requested(&run.id)? {
                return self.cancel_active_run(task_id, run);
            }
        }
        if let Some(run) = &active_run {
            let history = self.load_history(&run.id)?;
            if history.last_disposition == Some(CoordinatorDisposition::Passed) {
                let (iteration_id, sequence) = self.final_passed_iteration(&run.id)?;
                self.complete_passed_candidate(task_id, run, &iteration_id, sequence)?;
                return Ok(CoordinatorOutcome {
                    run: self.runs.find(&run.id)?.ok_or(DbError::NotFound)?,
                    disposition: CoordinatorDisposition::Passed,
                    iterations: history.usage.iterations,
                });
            }
        }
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
            None => self.runs.prepare_execution(task_id, adapter.kind())?,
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
            if disposition == CoordinatorDisposition::Passed {
                let (iteration_id, sequence) = self.final_passed_iteration(&run.id)?;
                self.complete_passed_candidate(task_id, &run, &iteration_id, sequence)?;
            }
            return Ok(CoordinatorOutcome {
                run: self.runs.find(&run.id)?.ok_or(DbError::NotFound)?,
                disposition,
                iterations: history.usage.iterations,
            });
        }

        let sequence = history.usage.iterations + 1;
        self.begin_planning(&run, sequence)?;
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
            run_events: self.run_events.clone(),
            run_id: run.id.clone(),
        });
        let proposal = match adapter.propose_streaming(&context, event_sink.clone()) {
            Ok(proposal) => proposal,
            Err(error) => {
                if self.cancellation_requested(&run.id)? {
                    return self.cancel_active_run(task_id, &run);
                }
                self.fail_run_before_execution(&initial_guarded, &run, &error.to_string())?;
                return Err(error.into());
            }
        };
        if self.cancellation_requested(&run.id)? {
            return self.cancel_active_run(task_id, &run);
        }
        let guard = self.guard.authorize(&guarded, &proposal, history.usage);
        if let Err(error) = self.prepare_iteration(&run, sequence, &proposal, &guard) {
            self.fail_run_before_execution(&guarded, &run, &error.to_string())?;
            return Err(error);
        }

        let (result, verification, review, progress, disposition, post_guard_reason) = if guard
            .status
            == GuardStatus::Authorized
        {
            let before = match WorkspaceSnapshot::capture(&guarded.project.root_path) {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    self.block_interrupted_iteration(task_id, &run.id, sequence)?;
                    return Err(error.into());
                }
            };
            self.mark_execution_started(&run, sequence)?;
            let mut result = match adapter.execute_streaming(
                &context,
                &proposal,
                &guard.authorized_actions,
                event_sink.clone(),
            ) {
                Ok(result) => result,
                Err(error) => {
                    if self.cancellation_requested(&run.id)? {
                        return self.cancel_active_run(task_id, &run);
                    }
                    self.block_interrupted_iteration(task_id, &run.id, sequence)?;
                    return Err(error.into());
                }
            };
            if self.cancellation_requested(&run.id)? {
                return self.cancel_active_run(task_id, &run);
            }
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
            self.mark_execution_completed(&run, sequence)?;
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
                let review_workspace_state_hash =
                    match sanitized_source_state_hash(&guarded.project.root_path) {
                        Ok(hash) => hash,
                        Err(error) => {
                            self.block_interrupted_iteration(task_id, &run.id, sequence)?;
                            return Err(error.into());
                        }
                    };
                self.mark_verification_started(&run, &guarded, sequence)?;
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
                        if self.cancellation_requested(&run.id)? {
                            return self.cancel_active_run(task_id, &run);
                        }
                        self.block_interrupted_iteration(task_id, &run.id, sequence)?;
                        return Err(error.into());
                    }
                };
                if self.cancellation_requested(&run.id)? {
                    return self.cancel_active_run(task_id, &run);
                }
                self.mark_verification_completed(&run, sequence)?;
                let review_context =
                    match self.review_context(&guarded, &context, review_workspace_state_hash) {
                        Ok(context) => context,
                        Err(error) => {
                            self.block_interrupted_iteration(task_id, &run.id, sequence)?;
                            return Err(error);
                        }
                    };
                let review = match reviewer.review_streaming(
                    &review_context,
                    &result,
                    &verification,
                    event_sink,
                ) {
                    Ok(review) => review,
                    Err(error) => {
                        if self.cancellation_requested(&run.id)? {
                            return self.cancel_active_run(task_id, &run);
                        }
                        self.block_interrupted_iteration(task_id, &run.id, sequence)?;
                        return Err(error.into());
                    }
                };
                if self.cancellation_requested(&run.id)? {
                    return self.cancel_active_run(task_id, &run);
                }
                self.mark_review_completed(&run, sequence)?;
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
            let review =
                ReviewerResult::blocked("review was not run because execution was not authorized");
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

        let (iteration_id, disposition) = self.finish_iteration(PersistIteration {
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
        if disposition != CoordinatorDisposition::Cancelled
            && self.cancellation_requested(&run.id)?
        {
            return self.cancel_active_run(task_id, &run);
        }
        if disposition == CoordinatorDisposition::Passed {
            self.complete_passed_candidate(task_id, &run, &iteration_id, sequence)?;
        }

        Ok(CoordinatorOutcome {
            run: self.runs.find(&run.id)?.ok_or(DbError::NotFound)?,
            disposition,
            iterations: sequence,
        })
    }

    pub fn task_status(&self, task_id: &TaskId) -> Result<TaskStatus, CoordinatorError> {
        Ok(self.tasks.find(task_id)?.ok_or(DbError::NotFound)?.status)
    }

    pub fn cancellation_requested(&self, run_id: &RunId) -> Result<bool, CoordinatorError> {
        self.db
            .with_connection(|connection| {
                connection
                    .query_row(
                        "SELECT cancellation_requested_at IS NOT NULL FROM runs WHERE id = ?1",
                        params![run_id.as_str()],
                        |row| row.get::<_, bool>(0),
                    )
                    .map_err(DbError::from)
            })
            .map_err(CoordinatorError::from)
    }

    pub fn cancel_active_run(
        &self,
        task_id: &TaskId,
        run: &Run,
    ) -> Result<CoordinatorOutcome, CoordinatorError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let demand_id = transaction.query_row(
                "SELECT demand_id FROM internal_tasks WHERE id = ?1",
                params![task_id.as_str()],
                |row| row.get::<_, String>(0),
            )?;
            terminate_active_workflow_in_transaction(
                &transaction,
                &run.id,
                task_id,
                &DemandId::new(demand_id),
                WorkflowTerminalStatus::Cancelled,
                "user requested cancellation",
            )?;
            transaction.execute(
                "UPDATE run_iterations
                 SET status = 'interrupted', finished_at = CURRENT_TIMESTAMP
                 WHERE run_id = ?1 AND status = 'prepared'",
                params![run.id.as_str()],
            )?;
            self.run_events.append_in_transaction(
                &transaction,
                &run.id,
                "run_cancelled",
                &json!({ "reason": "user requested cancellation" }),
            )?;
            transaction.commit()?;
            Ok(())
        })?;
        Ok(CoordinatorOutcome {
            run: self.runs.find(&run.id)?.ok_or(DbError::NotFound)?,
            disposition: CoordinatorDisposition::Cancelled,
            iterations: self.load_history(&run.id)?.usage.iterations,
        })
    }

    pub(crate) fn block_active_run_for_runtime(
        &self,
        task_id: &TaskId,
        run_id: &RunId,
        reason: &str,
    ) -> Result<(), CoordinatorError> {
        self.block_run_for_guard_failure(task_id, run_id, reason)
    }

    pub(crate) fn reconcile_interrupted_run(
        &self,
        task_id: &TaskId,
        expected_run_id: &RunId,
    ) -> Result<bool, CoordinatorError> {
        let Some((run_id, sequence, needs_blocking)) =
            self.interrupted_iteration_for_task(task_id)?
        else {
            return Ok(false);
        };
        if run_id != *expected_run_id {
            return Err(CoordinatorError::PreparedRunMismatch);
        }
        if needs_blocking {
            self.block_interrupted_iteration(task_id, &run_id, sequence)?;
        }
        Ok(true)
    }

    pub(crate) fn recovery_binding_is_current(&self, run: &Run) -> bool {
        self.guard
            .validate_task(&run.task_id, Some(&run.id))
            .is_ok()
    }

    pub(crate) fn finalize_recoverable_passed_candidate(
        &self,
        run: &Run,
    ) -> Result<bool, CoordinatorError> {
        let history = self.load_history(&run.id)?;
        if history.last_disposition != Some(CoordinatorDisposition::Passed) {
            return Ok(false);
        }
        let (iteration_id, sequence) = self.final_passed_iteration(&run.id)?;
        self.complete_passed_candidate(&run.task_id, run, &iteration_id, sequence)?;
        Ok(true)
    }

    pub(crate) fn fail_active_run_for_runtime(
        &self,
        task_id: &TaskId,
        run: &Run,
        reason: &str,
    ) -> Result<(), CoordinatorError> {
        if self.cancellation_requested(&run.id)? {
            self.cancel_active_run(task_id, run)?;
            return Ok(());
        }
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let status = transaction
                .query_row(
                    "SELECT status FROM runs WHERE id = ?1 AND task_id = ?2",
                    params![run.id.as_str(), task_id.as_str()],
                    |row| row.get::<_, String>(0),
                )
                .optional()?;
            if !status.as_deref().is_some_and(is_active_run_status) {
                transaction.commit()?;
                return Ok(());
            }
            let demand_id = transaction.query_row(
                "SELECT demand_id FROM internal_tasks WHERE id = ?1",
                params![task_id.as_str()],
                |row| row.get::<_, String>(0),
            )?;
            terminate_active_workflow_in_transaction(
                &transaction,
                &run.id,
                task_id,
                &DemandId::new(demand_id),
                WorkflowTerminalStatus::Failed,
                reason,
            )?;
            self.run_events.append_in_transaction(
                &transaction,
                &run.id,
                "run_failed",
                &json!({ "reason": reason, "source": "background_runtime" }),
            )?;
            transaction.commit()?;
            Ok(())
        })?;
        Ok(())
    }

    pub fn active_run(&self, task_id: &TaskId) -> Result<Option<Run>, CoordinatorError> {
        Ok(self.runs.active_for_task(task_id)?)
    }

    pub fn latest_run(&self, task_id: &TaskId) -> Result<Option<Run>, CoordinatorError> {
        self.db
            .with_connection(|connection| {
                let raw = connection
                    .query_row(
                        "SELECT id, task_id, loop_contract_id, source_snapshot_id,
                                source_snapshot_hash, task_context_hash, adapter_kind, status, attempt
                         FROM runs WHERE task_id = ?1 ORDER BY attempt DESC LIMIT 1",
                        params![task_id.as_str()],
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
                                row.get::<_, i64>(8)?,
                            ))
                        },
                    )
                    .optional()?;
                raw.map(
                    |(
                        id,
                        task_id,
                        loop_contract_id,
                        source_snapshot_id,
                        source_snapshot_hash,
                        task_context_hash,
                        adapter_kind,
                        status,
                        attempt,
                    )| {
                        Ok(Run {
                            id: RunId::new(id),
                            task_id: TaskId::new(task_id),
                            loop_contract_id: crate::domain::ids::LoopContractId::new(
                                loop_contract_id,
                            ),
                            source_snapshot_id:
                                crate::domain::ids::SourceOfTruthSnapshotId::new(source_snapshot_id),
                            source_snapshot_hash,
                            task_context_hash,
                            adapter_kind,
                            status: parse_run_status(&status)?,
                            attempt,
                        })
                    },
                )
                .transpose()
            })
            .map_err(CoordinatorError::from)
    }

    pub fn run_events(&self, run_id: &RunId) -> Result<Vec<RunEventRecord>, CoordinatorError> {
        self.run_events
            .list_after(run_id, 0, usize::MAX)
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
            let mut rows = statement.query(params![run_id.as_str()])?;
            let mut iterations = Vec::new();
            while let Some(row) = rows.next()? {
                iterations.push(IterationAudit {
                    sequence: row.get(0)?,
                    proposal_persisted: row.get(1)?,
                    guard_persisted: row.get(2)?,
                    result_persisted: row.get(3)?,
                    verification_persisted: row.get(4)?,
                    review_persisted: row.get(5)?,
                    progress_persisted: row.get(6)?,
                    disposition_persisted: row.get(7)?,
                    material_decisions_persisted: row.get(8)?,
                    disposition: parse_disposition(&row.get::<_, String>(9)?)?,
                });
            }
            Ok(RunAudit {
                iterations,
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
            let blocked_run_id = transaction
                .query_row(
                    "SELECT r.id
                     FROM runs r
                     WHERE r.task_id = ?1
                       AND r.status = 'blocked'
                       AND EXISTS(
                         SELECT 1 FROM run_events e
                         WHERE e.run_id = r.id AND e.event_type = 'run_blocked'
                       )
                     ORDER BY r.attempt DESC, r.rowid DESC LIMIT 1",
                    params![task_id.as_str()],
                    |row| row.get::<_, String>(0),
                )
                .optional()?
                .ok_or(DbError::NotFound)?;
            let blocked_run_id = RunId::new(blocked_run_id);
            let recovery_decision_ids =
                load_open_recovery_decisions(&transaction, task_id, &blocked_run_id)?;
            let decision_id = match recovery_decision_ids.as_slice() {
                [decision_id] => decision_id,
                [] => return Err(DbError::NotFound),
                _ => return Err(DbError::ConflictingRecoveryDecisions),
            };
            let changed = transaction.execute(
                "UPDATE decisions
                 SET status = 'resolved', resolution = ?1, resolved_at = CURRENT_TIMESTAMP
                 WHERE id = ?2 AND task_id = ?3 AND run_id = ?4 AND status = 'open'",
                params![
                    resolution,
                    decision_id,
                    task_id.as_str(),
                    blocked_run_id.as_str()
                ],
            )?;
            if changed != 1 {
                return Err(DbError::InvalidStateTransition);
            }
            RunRepository::recover_blocked_task_for_user_resolution_in_transaction(
                &transaction,
                task_id,
            )?;
            transaction.commit()?;
            Ok(())
        })?;
        Ok(())
    }

    fn interrupted_iteration_for_task(
        &self,
        task_id: &TaskId,
    ) -> Result<Option<(RunId, i64, bool)>, CoordinatorError> {
        self.db
            .with_connection(|connection| {
                let mut statement = connection.prepare(
                    "SELECT r.id, i.sequence, i.status FROM run_iterations i
                     JOIN runs r ON r.id = i.run_id
                     WHERE r.task_id = ?1
                       AND i.status IN ('prepared', 'interrupted')
                     ORDER BY r.attempt DESC, i.sequence DESC",
                )?;
                let mut rows = statement.query(params![task_id.as_str()])?;
                while let Some(row) = rows.next()? {
                    let run_id = RunId::new(row.get::<_, String>(0)?);
                    let sequence = row.get(1)?;
                    if row.get::<_, String>(2)? == "prepared" {
                        return Ok(Some((run_id, sequence, true)));
                    }
                    if !load_open_recovery_decisions(connection, task_id, &run_id)?.is_empty() {
                        return Ok(Some((run_id, sequence, false)));
                    }
                }
                Ok(None)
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
            self.run_events.append_in_transaction(
                &transaction,
                &run.id,
                "planning_completed",
                &json!({ "sequence": sequence }),
            )?;
            self.run_events.append_in_transaction(
                &transaction,
                &run.id,
                if guard.status == GuardStatus::Authorized {
                    "guard_authorized"
                } else {
                    "guard_blocked"
                },
                &json!({ "sequence": sequence, "status": guard.status.as_str() }),
            )?;
            self.run_events.append_in_transaction(
                &transaction,
                &run.id,
                "iteration_prepared",
                &json!({ "sequence": sequence }),
            )?;
            transaction.commit()?;
            Ok(())
        })?;
        Ok(())
    }

    fn begin_planning(&self, run: &Run, sequence: i64) -> Result<(), CoordinatorError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let status = transaction.query_row(
                "SELECT status FROM runs WHERE id = ?1",
                params![run.id.as_str()],
                |row| row.get::<_, String>(0),
            )?;
            if status == "preparing" {
                RunRepository::transition_in_transaction(
                    &transaction,
                    &run.id,
                    RunStatus::Preparing,
                    RunStatus::Running,
                )?;
            } else if status != "running" {
                return Err(DbError::InvalidStateTransition);
            }
            self.run_events.append_in_transaction(
                &transaction,
                &run.id,
                "planning_started",
                &json!({ "sequence": sequence }),
            )?;
            transaction.commit()?;
            Ok(())
        })?;
        Ok(())
    }

    fn mark_execution_started(&self, run: &Run, sequence: i64) -> Result<(), CoordinatorError> {
        self.run_events.append(
            &run.id,
            "execution_started",
            json!({ "sequence": sequence }),
        )?;
        Ok(())
    }

    fn mark_execution_completed(&self, run: &Run, sequence: i64) -> Result<(), CoordinatorError> {
        self.run_events.append(
            &run.id,
            "execution_completed",
            json!({ "sequence": sequence }),
        )?;
        Ok(())
    }

    fn mark_verification_started(
        &self,
        run: &Run,
        guarded: &GuardedTask,
        sequence: i64,
    ) -> Result<(), CoordinatorError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            RunRepository::transition_in_transaction(
                &transaction,
                &run.id,
                RunStatus::Running,
                RunStatus::Verifying,
            )?;
            InternalTaskRepository::transition_in_transaction(
                &transaction,
                &guarded.task.id,
                TaskStatus::Running,
                TaskStatus::Verifying,
            )?;
            self.run_events.append_in_transaction(
                &transaction,
                &run.id,
                "verification_started",
                &json!({ "sequence": sequence }),
            )?;
            transaction.commit()?;
            Ok(())
        })?;
        Ok(())
    }

    fn mark_verification_completed(
        &self,
        run: &Run,
        sequence: i64,
    ) -> Result<(), CoordinatorError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            RunRepository::transition_in_transaction(
                &transaction,
                &run.id,
                RunStatus::Verifying,
                RunStatus::Reviewing,
            )?;
            self.run_events.append_in_transaction(
                &transaction,
                &run.id,
                "verification_completed",
                &json!({ "sequence": sequence }),
            )?;
            self.run_events.append_in_transaction(
                &transaction,
                &run.id,
                "review_started",
                &json!({ "sequence": sequence }),
            )?;
            transaction.commit()?;
            Ok(())
        })?;
        Ok(())
    }

    fn mark_review_completed(&self, run: &Run, sequence: i64) -> Result<(), CoordinatorError> {
        self.run_events
            .append(&run.id, "review_completed", json!({ "sequence": sequence }))?;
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
            terminate_active_workflow_in_transaction(
                &transaction,
                run_id,
                task_id,
                &DemandId::new(demand_id.clone()),
                WorkflowTerminalStatus::Blocked,
                "interrupted iteration requires review",
            )?;
            let interrupted = transaction.execute(
                "UPDATE run_iterations SET status = 'interrupted', finished_at = CURRENT_TIMESTAMP
                 WHERE run_id = ?1 AND sequence = ?2 AND status = 'prepared'",
                params![run_id.as_str(), sequence],
            )?;
            if interrupted != 1 {
                return Err(DbError::InvalidStateTransition);
            }
            if load_open_recovery_decisions(&transaction, task_id, run_id)?.is_empty() {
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
            self.run_events.append_in_transaction(
                &transaction,
                run_id,
                "run_blocked",
                &json!({
                    "sequence": sequence,
                    "reason": "interrupted iteration requires review",
                }),
            )?;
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
            terminate_active_workflow_in_transaction(
                &transaction,
                &run.id,
                &guarded.task.id,
                &guarded.task.demand_id,
                WorkflowTerminalStatus::Failed,
                reason,
            )?;
            let packet = EscalationPacket {
                affected_boundary: "runtime_failure".to_string(),
                evidence: vec![reason.to_string()],
                options: vec![
                    "Inspect the failed attempt and revise the task or contract".to_string(),
                    "Cancel the task".to_string(),
                ],
                recommendation: "Inspect the failure before authorizing any new work".to_string(),
                resumes_after: "A user decides whether a replacement task or contract is required."
                    .to_string(),
            };
            transaction.execute(
                "INSERT INTO decisions
                 (id, project_id, demand_id, task_id, run_id, status, reason,
                  question, options_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'open', ?6, ?7, ?8)",
                params![
                    id("decision"),
                    guarded.task.project_id.as_str(),
                    guarded.task.demand_id.as_str(),
                    guarded.task.id.as_str(),
                    run.id.as_str(),
                    reason,
                    "Review the failed attempt and choose the next bounded action.",
                    json_text(&packet)?,
                ],
            )?;
            self.run_events.append_in_transaction(
                &transaction,
                &run.id,
                "run_failed",
                &json!({ "reason": reason }),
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
            terminate_active_workflow_in_transaction(
                &transaction,
                run_id,
                task_id,
                &DemandId::new(demand_id.clone()),
                WorkflowTerminalStatus::Blocked,
                reason,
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
            self.run_events.append_in_transaction(
                &transaction,
                run_id,
                "run_blocked",
                &json!({ "reason": reason }),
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
                                row.get::<_, String>(2)?,
                            ))
                        },
                    )
                    .optional()?;
                let latest = latest
                    .map(|(state_hash, failure_class, disposition)| {
                        Ok::<(String, Option<String>, CoordinatorDisposition), DbError>((
                            state_hash,
                            failure_class,
                            parse_disposition(&disposition)?,
                        ))
                    })
                    .transpose()?;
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
        workspace_state_hash: String,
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
        let prior_unresolved_findings = self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT rr.status, rr.finding_details_json, rr.findings_json
                     FROM reviewer_results rr
                     JOIN run_iterations i ON i.id = rr.iteration_id
                     WHERE i.run_id = ?1 AND i.sequence < ?2
                     ORDER BY i.sequence DESC LIMIT 1",
                    params![iteration.run_id.as_str(), iteration.sequence],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    },
                )
                .optional()?
                .map(|(status, finding_details_json, legacy_findings_json)| {
                    if matches!(status.as_str(), "changes_requested" | "blocked") {
                        let details = serde_json::from_str::<
                            Vec<crate::domain::acceptance::ReviewerFinding>,
                        >(&finding_details_json)?;
                        if !details.is_empty() {
                            return Ok(details);
                        }
                        let legacy = serde_json::from_str::<Vec<String>>(&legacy_findings_json)?;
                        Ok(legacy
                            .into_iter()
                            .map(|message| crate::domain::acceptance::ReviewerFinding {
                                severity:
                                    crate::domain::acceptance::ReviewerFindingSeverity::Blocking,
                                criterion: "legacy_reviewer_finding".to_string(),
                                message,
                                evidence_refs: Vec::new(),
                            })
                            .collect())
                    } else {
                        Ok(Vec::new())
                    }
                })
                .transpose()
                .map(Option::unwrap_or_default)
        })?;
        Ok(ReviewContext {
            iteration: iteration.clone(),
            source_of_truth,
            prior_unresolved_findings,
            workspace_state_hash,
        })
    }

    fn finish_iteration(
        &self,
        mut record: PersistIteration<'_>,
    ) -> Result<(String, CoordinatorDisposition), CoordinatorError> {
        let iteration_id = self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let cancellation_requested = transaction.query_row(
                "SELECT cancellation_requested_at IS NOT NULL FROM runs WHERE id = ?1",
                params![record.run.id.as_str()],
                |row| row.get::<_, bool>(0),
            )?;
            if cancellation_requested {
                record.disposition = CoordinatorDisposition::Cancelled;
            }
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
                  criterion_evidence_refs_json, evidence_evidence_refs_json,
                  source_snapshot_id, source_snapshot_hash)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    id("review"),
                    iteration_id,
                    enum_json(&record.review.status)?,
                    json_text(&record.review.findings)?,
                    json_text(&record.review.finding_details)?,
                    record.review.summary,
                    json_text(&record.review.criterion_results)?,
                    json_text(&record.review.evidence_results)?,
                    json_text(&record.review.criterion_evidence_refs)?,
                    json_text(&record.review.evidence_evidence_refs)?,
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
            self.run_events.append_in_transaction(
                &transaction,
                &record.run.id,
                "iteration_disposition",
                &json!({
                    "sequence": record.sequence,
                    "disposition": record.disposition,
                }),
            )?;
            self.run_events.append_in_transaction(
                &transaction,
                &record.run.id,
                "iteration_persisted",
                &json!({
                    "sequence": record.sequence,
                    "disposition": record.disposition,
                }),
            )?;
            if matches!(
                record.disposition,
                CoordinatorDisposition::Paused | CoordinatorDisposition::Escalated
            ) {
                let reason = disposition_reasons(&record);
                let packet = EscalationPacket {
                    affected_boundary: "contract_or_scope".to_string(),
                    evidence: vec![
                        affected_boundary(record.guard),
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
            persist_workflow_statuses(&transaction, &iteration_id, &record)?;
            match record.disposition {
                CoordinatorDisposition::Passed => {}
                CoordinatorDisposition::Failed => {
                    self.run_events.append_in_transaction(
                        &transaction,
                        &record.run.id,
                        "run_failed",
                        &json!({
                            "sequence": record.sequence,
                            "disposition": record.disposition.as_str(),
                            "reason": disposition_reasons(&record),
                        }),
                    )?;
                }
                CoordinatorDisposition::Paused | CoordinatorDisposition::Escalated => {
                    self.run_events.append_in_transaction(
                        &transaction,
                        &record.run.id,
                        "run_blocked",
                        &json!({
                            "sequence": record.sequence,
                            "disposition": record.disposition.as_str(),
                            "reason": disposition_reasons(&record),
                        }),
                    )?;
                }
                CoordinatorDisposition::Cancelled => {
                    self.run_events.append_in_transaction(
                        &transaction,
                        &record.run.id,
                        "run_cancelled",
                        &json!({
                            "sequence": record.sequence,
                            "disposition": record.disposition.as_str(),
                            "reason": "user requested cancellation",
                        }),
                    )?;
                }
                CoordinatorDisposition::Continue
                | CoordinatorDisposition::Retry => {}
            }
            if self
                .fail_after_iteration_persist
                .swap(false, Ordering::SeqCst)
            {
                return Err(DbError::InjectedPersistenceFailure);
            }
            transaction.commit()?;
            Ok((iteration_id, record.disposition))
        })?;
        Ok(iteration_id)
    }

    fn final_passed_iteration(&self, run_id: &RunId) -> Result<(String, i64), CoordinatorError> {
        self.db
            .with_connection(|connection| {
                connection
                    .query_row(
                        "SELECT i.id, i.sequence
                         FROM run_iterations i
                         JOIN coordinator_dispositions d ON d.iteration_id = i.id
                         WHERE i.run_id = ?1 AND i.status = 'completed'
                           AND d.disposition = 'passed'
                         ORDER BY i.sequence DESC LIMIT 1",
                        params![run_id.as_str()],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .map_err(DbError::from)
            })
            .map_err(CoordinatorError::from)
    }

    fn complete_passed_candidate(
        &self,
        task_id: &TaskId,
        run: &Run,
        iteration_id: &str,
        sequence: i64,
    ) -> Result<(), CoordinatorError> {
        EvidenceService::new(self.db.clone()).finalize(&run.id, iteration_id)?;
        let guarded = self.guard.validate_task(task_id, Some(&run.id))?;
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            if !verify_snapshot(&guarded.project.root_path, &guarded.snapshot)
                .map_err(|_| DbError::StaleContractBinding)?
                || !current_projection_matches(&guarded.project.root_path, &guarded.snapshot)
                    .map_err(|_| DbError::StaleContractBinding)?
                || !confirmed_execution_authority_matches(
                    &guarded.project.root_path,
                    &guarded.execution_artifact,
                )
                .map_err(|_| DbError::StaleContractBinding)?
            {
                return Err(DbError::StaleContractBinding);
            }
            let binding_is_current = transaction.query_row(
                "SELECT EXISTS(
                   SELECT 1
                   FROM runs r
                   JOIN internal_tasks t ON t.id = r.task_id
                   JOIN demands d ON d.id = t.demand_id
                   JOIN loop_contracts c ON c.id = r.loop_contract_id
                   JOIN source_of_truth_snapshots s ON s.id = r.source_snapshot_id
                   WHERE r.id = ?1 AND r.task_id = ?2
                     AND r.status = 'reviewing' AND t.status = 'verifying'
                     AND d.status = 'executing'
                     AND r.cancellation_requested_at IS NULL
                     AND t.loop_contract_id = r.loop_contract_id
                     AND c.status = 'confirmed'
                     AND c.task_id = t.id
                     AND c.source_snapshot_id = r.source_snapshot_id
                     AND c.source_snapshot_hash = r.source_snapshot_hash
                     AND c.task_context_hash = r.task_context_hash
                     AND t.source_snapshot_id = r.source_snapshot_id
                     AND t.task_context_hash = r.task_context_hash
                     AND s.status = 'current'
                     AND s.content_hash = r.source_snapshot_hash
                 )",
                params![run.id.as_str(), guarded.task.id.as_str()],
                |row| row.get::<_, bool>(0),
            )?;
            if !binding_is_current {
                return Err(DbError::StaleContractBinding);
            }
            RunRepository::transition_in_transaction(
                &transaction,
                &run.id,
                RunStatus::Reviewing,
                RunStatus::Passed,
            )?;
            InternalTaskRepository::transition_in_transaction(
                &transaction,
                &guarded.task.id,
                TaskStatus::Verifying,
                TaskStatus::Passed,
            )?;
            DemandRepository::transition_in_transaction(
                &transaction,
                &guarded.task.demand_id,
                DemandStatus::Executing,
                DemandStatus::AwaitingAcceptance,
            )?;
            self.run_events.append_in_transaction(
                &transaction,
                &run.id,
                "run_passed",
                &json!({
                    "sequence": sequence,
                    "disposition": CoordinatorDisposition::Passed.as_str(),
                }),
            )?;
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
    iteration_id: &str,
    record: &PersistIteration<'_>,
) -> Result<(), DbError> {
    let stage = terminal_stage(transaction, record)?;
    match record.disposition {
        CoordinatorDisposition::Continue | CoordinatorDisposition::Retry => {
            if stage != TerminalStage::Reviewed {
                return Err(DbError::InvalidStateTransition);
            }
            RunRepository::rewind_review_for_next_iteration_in_transaction(
                transaction,
                iteration_id,
                &record.run.id,
                &record.guarded.task.id,
            )?;
        }
        CoordinatorDisposition::Passed => {
            if stage != TerminalStage::Reviewed {
                return Err(DbError::InvalidStateTransition);
            }
        }
        CoordinatorDisposition::Paused | CoordinatorDisposition::Escalated => {
            let (expected_run, expected_task) = terminal_expected_statuses(stage, record)?;
            RunRepository::transition_in_transaction(
                transaction,
                &record.run.id,
                expected_run,
                RunStatus::Blocked,
            )?;
            InternalTaskRepository::transition_in_transaction(
                transaction,
                &record.guarded.task.id,
                expected_task,
                TaskStatus::Blocked,
            )?;
            DemandRepository::transition_in_transaction(
                transaction,
                &record.guarded.task.demand_id,
                DemandStatus::Executing,
                DemandStatus::Blocked,
            )?;
        }
        CoordinatorDisposition::Failed => {
            let (expected_run, expected_task) = terminal_expected_statuses(stage, record)?;
            RunRepository::transition_in_transaction(
                transaction,
                &record.run.id,
                expected_run,
                RunStatus::Failed,
            )?;
            InternalTaskRepository::transition_in_transaction(
                transaction,
                &record.guarded.task.id,
                expected_task,
                TaskStatus::Failed,
            )?;
            DemandRepository::transition_in_transaction(
                transaction,
                &record.guarded.task.demand_id,
                DemandStatus::Executing,
                DemandStatus::Blocked,
            )?;
        }
        CoordinatorDisposition::Cancelled => {
            let (expected_run, expected_task) = terminal_expected_statuses(stage, record)?;
            RunRepository::transition_in_transaction(
                transaction,
                &record.run.id,
                expected_run,
                RunStatus::Cancelled,
            )?;
            InternalTaskRepository::transition_in_transaction(
                transaction,
                &record.guarded.task.id,
                expected_task,
                TaskStatus::Blocked,
            )?;
            DemandRepository::transition_in_transaction(
                transaction,
                &record.guarded.task.demand_id,
                DemandStatus::Executing,
                DemandStatus::Blocked,
            )?;
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum WorkflowTerminalStatus {
    Failed,
    Blocked,
    Cancelled,
}

fn terminate_active_workflow_in_transaction(
    transaction: &rusqlite::Transaction<'_>,
    run_id: &RunId,
    task_id: &TaskId,
    demand_id: &DemandId,
    terminal: WorkflowTerminalStatus,
    reason: &str,
) -> Result<(), DbError> {
    let (run_status, task_status) = transaction
        .query_row(
            "SELECT r.status, t.status
             FROM runs r
             JOIN internal_tasks t ON t.id = r.task_id
             WHERE r.id = ?1 AND r.task_id = ?2 AND t.demand_id = ?3",
            params![run_id.as_str(), task_id.as_str(), demand_id.as_str()],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?
        .ok_or(DbError::NotFound)?;
    let (expected_run, expected_task) = match (run_status.as_str(), task_status.as_str()) {
        ("queued", "running") => (RunStatus::Queued, TaskStatus::Running),
        ("preparing", "running") => (RunStatus::Preparing, TaskStatus::Running),
        ("running", "running") => (RunStatus::Running, TaskStatus::Running),
        ("verifying", "verifying") => (RunStatus::Verifying, TaskStatus::Verifying),
        ("reviewing", "verifying") => (RunStatus::Reviewing, TaskStatus::Verifying),
        _ => return Err(DbError::InvalidStateTransition),
    };
    let (terminal_run, terminal_task) = match terminal {
        WorkflowTerminalStatus::Failed => (RunStatus::Failed, TaskStatus::Failed),
        WorkflowTerminalStatus::Blocked => (RunStatus::Blocked, TaskStatus::Blocked),
        WorkflowTerminalStatus::Cancelled => (RunStatus::Cancelled, TaskStatus::Blocked),
    };
    RunRepository::transition_in_transaction(transaction, run_id, expected_run, terminal_run)?;
    transaction.execute(
        "UPDATE runs SET stop_reason = ?1 WHERE id = ?2",
        params![reason, run_id.as_str()],
    )?;
    InternalTaskRepository::transition_in_transaction(
        transaction,
        task_id,
        expected_task,
        terminal_task,
    )?;
    DemandRepository::transition_in_transaction(
        transaction,
        demand_id,
        DemandStatus::Executing,
        DemandStatus::Blocked,
    )?;
    Ok(())
}

fn is_active_run_status(status: &str) -> bool {
    matches!(
        status,
        "queued" | "preparing" | "running" | "verifying" | "reviewing"
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TerminalStage {
    GuardStopped,
    Reviewed,
}

fn terminal_stage(
    transaction: &rusqlite::Transaction<'_>,
    record: &PersistIteration<'_>,
) -> Result<TerminalStage, DbError> {
    let statuses = transaction
        .query_row(
            "SELECT r.status, t.status
             FROM runs r
             JOIN internal_tasks t ON t.id = r.task_id
             WHERE r.id = ?1 AND t.id = ?2",
            params![record.run.id.as_str(), record.guarded.task.id.as_str()],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?
        .ok_or(DbError::NotFound)?;
    match (statuses.0.as_str(), statuses.1.as_str()) {
        ("reviewing", "verifying") => Ok(TerminalStage::Reviewed),
        ("running", "running")
            if record.guard.status != GuardStatus::Authorized
                || record.post_guard_reason.is_some() =>
        {
            Ok(TerminalStage::GuardStopped)
        }
        _ => Err(DbError::InvalidStateTransition),
    }
}

fn terminal_expected_statuses(
    stage: TerminalStage,
    record: &PersistIteration<'_>,
) -> Result<(RunStatus, TaskStatus), DbError> {
    match stage {
        TerminalStage::Reviewed => Ok((RunStatus::Reviewing, TaskStatus::Verifying)),
        TerminalStage::GuardStopped
            if record.guard.status != GuardStatus::Authorized
                || record.post_guard_reason.is_some() =>
        {
            Ok((RunStatus::Running, TaskStatus::Running))
        }
        TerminalStage::GuardStopped => Err(DbError::InvalidStateTransition),
    }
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
    if result.status == IterationResultStatus::Failed {
        return CoordinatorDisposition::Failed;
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

fn parse_disposition(value: &str) -> Result<CoordinatorDisposition, DbError> {
    Ok(match value {
        "continue" => CoordinatorDisposition::Continue,
        "retry" => CoordinatorDisposition::Retry,
        "passed" => CoordinatorDisposition::Passed,
        "paused" => CoordinatorDisposition::Paused,
        "failed" => CoordinatorDisposition::Failed,
        "escalated" => CoordinatorDisposition::Escalated,
        "cancelled" => CoordinatorDisposition::Cancelled,
        _ => {
            return Err(DbError::InvalidPersistedState {
                entity: "coordinator disposition",
                status: value.to_string(),
            })
        }
    })
}

fn parse_run_status(value: &str) -> Result<crate::domain::run::RunStatus, DbError> {
    Ok(match value {
        "queued" => crate::domain::run::RunStatus::Queued,
        "preparing" => crate::domain::run::RunStatus::Preparing,
        "running" => crate::domain::run::RunStatus::Running,
        "verifying" => crate::domain::run::RunStatus::Verifying,
        "reviewing" => crate::domain::run::RunStatus::Reviewing,
        "passed" => crate::domain::run::RunStatus::Passed,
        "failed" => crate::domain::run::RunStatus::Failed,
        "cancelled" => crate::domain::run::RunStatus::Cancelled,
        "blocked" => crate::domain::run::RunStatus::Blocked,
        "policy_violation" => crate::domain::run::RunStatus::PolicyViolation,
        _ => {
            return Err(DbError::InvalidPersistedState {
                entity: "run",
                status: value.to_string(),
            })
        }
    })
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

fn is_recovery_boundary(affected_boundary: &str) -> bool {
    matches!(
        affected_boundary,
        "runtime_recovery" | "execution_authority" | "contract_or_scope" | "runtime_failure"
    )
}

fn load_open_recovery_decisions(
    connection: &rusqlite::Connection,
    task_id: &TaskId,
    run_id: &RunId,
) -> Result<Vec<String>, DbError> {
    let mut statement = connection.prepare(
        "SELECT id, options_json
         FROM decisions
         WHERE task_id = ?1 AND run_id = ?2 AND status = 'open'
         ORDER BY created_at, rowid",
    )?;
    let mut rows = statement.query(params![task_id.as_str(), run_id.as_str()])?;
    let mut recovery_decision_ids = Vec::new();
    while let Some(row) = rows.next()? {
        let packet: EscalationPacket = serde_json::from_str(&row.get::<_, String>(1)?)?;
        if is_recovery_boundary(&packet.affected_boundary) {
            recovery_decision_ids.push(row.get(0)?);
        }
    }
    Ok(recovery_decision_ids)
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
    Evidence(#[from] EvidenceServiceError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("the active run uses a different adapter kind")]
    AdapterKindMismatch,
    #[error("the prepared run is not the task's active run")]
    PreparedRunMismatch,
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
