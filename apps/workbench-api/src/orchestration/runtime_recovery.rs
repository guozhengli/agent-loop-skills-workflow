use crate::agent::events::redact_text;
use crate::db::repositories::RunRepository;
use crate::orchestration::runtime::{RecoveryAction, RuntimeError, TaskExecutionRuntime};
use crate::services::acceptance_service::AcceptanceService;
use crate::services::change_intake_materializer::ChangeIntakeMaterializer;
use crate::services::evidence_service::EvidenceService;
use crate::services::knowledge_service::KnowledgeService;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuntimeRecoveryReport {
    pub resumed: usize,
    pub blocked: usize,
    pub cancelled: usize,
    pub evidence_integrity_issues: usize,
    pub pending_acceptance_intents: usize,
    pub acceptance_intent_integrity_issues: usize,
    pub acceptance_intents_completed: usize,
    pub acceptance_intents_failed: usize,
    pub acceptance_integrity_issues: usize,
    pub change_intake_in_progress: usize,
    pub change_intake_materializations_completed: usize,
    pub change_intake_materializations_failed: usize,
    pub change_intake_integrity_issues: usize,
    pub orphan_processes_terminated: usize,
    pub orphan_processes_already_exited: usize,
    pub recovery_errors: usize,
}

pub fn reconcile_startup(
    runtime: &TaskExecutionRuntime,
) -> Result<RuntimeRecoveryReport, RuntimeError> {
    let orphan_report = runtime.reconcile_orphans()?;
    let active_runs = RunRepository::new(runtime.database().clone()).list_active()?;
    let mut report = RuntimeRecoveryReport {
        orphan_processes_terminated: orphan_report.terminated,
        orphan_processes_already_exited: orphan_report.already_exited,
        ..RuntimeRecoveryReport::default()
    };
    for run in active_runs {
        match runtime.recover_active(run.clone()) {
            Ok(RecoveryAction::Resumed) => report.resumed += 1,
            Ok(RecoveryAction::Blocked) => report.blocked += 1,
            Ok(RecoveryAction::Cancelled) => report.cancelled += 1,
            Err(error)
                if matches!(
                    error,
                    RuntimeError::Spawn(_) | RuntimeError::RegistryPoisoned
                ) =>
            {
                return Err(error);
            }
            Err(error) => {
                runtime.block_recovery_error(
                    &run,
                    &redact_text(&format!("restart recovery failed: {error}")),
                )?;
                report.blocked += 1;
                report.recovery_errors += 1;
            }
        }
    }
    report.evidence_integrity_issues = EvidenceService::new(runtime.database().clone())
        .audit_passed_runs()?
        .len();
    let acceptance_recovery = AcceptanceService::new(runtime.database().clone())
        .reconcile()
        .map_err(|error| RuntimeError::Acceptance(error.to_string()))?;
    report.acceptance_intents_completed = acceptance_recovery.completed;
    report.acceptance_intents_failed = acceptance_recovery.failed;
    report.acceptance_integrity_issues = acceptance_recovery.integrity_issues
        + KnowledgeService::new(runtime.database().clone())
            .orphaned_acceptance_candidates()
            .map_err(|error| RuntimeError::Acceptance(error.to_string()))?;
    let (pending_intents, intent_integrity_issues) = audit_acceptance_write_intents(runtime)?;
    report.pending_acceptance_intents = pending_intents;
    report.acceptance_intent_integrity_issues =
        acceptance_recovery.intent_integrity_issues + intent_integrity_issues;
    let change_intake_recovery = ChangeIntakeMaterializer::new(runtime.database().clone())
        .reconcile_startup()
        .map_err(|error| RuntimeError::Acceptance(error.to_string()))?;
    report.change_intake_in_progress = change_intake_recovery.in_progress;
    report.change_intake_materializations_completed = change_intake_recovery.committed;
    report.change_intake_materializations_failed = change_intake_recovery.failed;
    report.change_intake_integrity_issues = change_intake_recovery.integrity_issues;
    Ok(report)
}

fn audit_acceptance_write_intents(
    runtime: &TaskExecutionRuntime,
) -> Result<(usize, usize), RuntimeError> {
    let intents = runtime.database().with_connection(|connection| {
        let mut statement = connection.prepare(
            "SELECT i.decision_json, i.expected_state_json, i.projection_json,
                    EXISTS(SELECT 1 FROM acceptance_records a WHERE a.run_id = i.run_id)
             FROM acceptance_write_intents i
             WHERE i.status = 'prepared'",
        )?;
        let mut rows = statement.query([])?;
        let mut intents = Vec::new();
        while let Some(row) = rows.next()? {
            intents.push((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, bool>(3)?,
            ));
        }
        Ok(intents)
    })?;
    let issues = intents
        .iter()
        .filter(
            |(decision, expected_state, projection, final_record_exists)| {
                *final_record_exists
                    || !is_json_object(decision)
                    || !is_json_object(expected_state)
                    || !is_json_object(projection)
            },
        )
        .count();
    Ok((intents.len(), issues))
}

fn is_json_object(value: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(value)
        .map(|value| value.is_object())
        .unwrap_or(false)
}
