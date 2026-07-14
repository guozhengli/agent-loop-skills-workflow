use std::path::{Component, Path};

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::agent::adapter::{ActionClass, ActionRequest, AgentProposal, DecisionClass};
use crate::ai_dev_fs::execution_context::confirmed_execution_authority_matches;
use crate::ai_dev_fs::snapshot::{current_projection_matches, verify_snapshot, SnapshotError};
use crate::db::repositories::{
    DeliveryPlanRepository, DemandRepository, InternalTaskRepository, LoopContractRepository,
    SourceOfTruthRepository,
};
use crate::db::{Database, DbError};
use crate::domain::discovery::ExecutionArtifactBundle;
use crate::domain::ids::{RunId, TaskId};
use crate::domain::loop_contract::{LoopContractReview, LoopContractStatus};
use crate::domain::project::Project;
use crate::domain::source_of_truth::SourceOfTruthSnapshot;
use crate::domain::task::InternalTask;
use crate::verification::runner::VerificationCommand;

#[derive(Debug, Clone)]
pub struct GuardedTask {
    pub task: InternalTask,
    pub contract: LoopContractReview,
    pub project: Project,
    pub snapshot: SourceOfTruthSnapshot,
    pub execution_artifact: ExecutionArtifactBundle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuardStatus {
    Authorized,
    ApprovalRequired,
    Forbidden,
}

impl GuardStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Authorized => "authorized",
            Self::ApprovalRequired => "approval_required",
            Self::Forbidden => "forbidden",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GuardDecision {
    pub status: GuardStatus,
    pub authorized_actions: Vec<ActionRequest>,
    pub rejected_actions: Vec<ActionRequest>,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct BudgetUsage {
    pub iterations: i64,
    pub output_bytes: i64,
    pub agent_turns: i64,
    pub wall_clock_seconds: i64,
    pub max_command_seconds: i64,
}

#[derive(Clone)]
pub struct TaskGuard {
    db: Database,
    tasks: InternalTaskRepository,
    contracts: LoopContractRepository,
    snapshots: SourceOfTruthRepository,
    demands: DemandRepository,
    plans: DeliveryPlanRepository,
}

impl TaskGuard {
    pub fn new(db: Database) -> Self {
        Self {
            tasks: InternalTaskRepository::new(db.clone()),
            contracts: LoopContractRepository::new(db.clone()),
            snapshots: SourceOfTruthRepository::new(db.clone()),
            demands: DemandRepository::new(db.clone()),
            plans: DeliveryPlanRepository::new(db.clone()),
            db,
        }
    }

    pub fn validate_task(
        &self,
        task_id: &TaskId,
        run_id: Option<&RunId>,
    ) -> Result<GuardedTask, TaskGuardError> {
        let task = self.tasks.find(task_id)?.ok_or(DbError::NotFound)?;
        let task_status_allowed = match run_id {
            Some(_) => matches!(
                task.status,
                crate::domain::task::TaskStatus::Running
                    | crate::domain::task::TaskStatus::Verifying
            ),
            None => matches!(
                task.status,
                crate::domain::task::TaskStatus::NotStarted
                    | crate::domain::task::TaskStatus::Ready
            ),
        };
        if !task_status_allowed {
            return Err(TaskGuardError::TaskStatusNotExecutable);
        }
        let contract_id = task
            .loop_contract_id
            .as_ref()
            .ok_or(TaskGuardError::ContractNotConfirmed)?;
        let contract = self
            .contracts
            .review(contract_id)?
            .ok_or(DbError::NotFound)?;
        if contract.status != LoopContractStatus::Confirmed {
            return Err(TaskGuardError::ContractNotConfirmed);
        }
        if !contract.execution_authorized {
            return Err(TaskGuardError::StaleBinding);
        }
        if contract.task_id != task.id
            || contract.source_snapshot_id != task.source_snapshot_id
            || contract.task_context_hash != task.task_context_hash
        {
            return Err(TaskGuardError::StaleBinding);
        }
        let snapshot = self
            .snapshots
            .find(&task.source_snapshot_id)?
            .ok_or(DbError::NotFound)?;
        if snapshot.content_hash != contract.source_snapshot_hash {
            return Err(TaskGuardError::StaleBinding);
        }
        let project = self
            .demands
            .project_for_demand(&task.demand_id)?
            .ok_or(DbError::NotFound)?;
        if !verify_snapshot(&project.root_path, &snapshot)?
            || !current_projection_matches(&project.root_path, &snapshot)?
        {
            return Err(TaskGuardError::StaleBinding);
        }
        let bundle = self
            .plans
            .execution_artifact_for_task(task_id)?
            .ok_or(TaskGuardError::StaleBinding)?;
        if !confirmed_execution_authority_matches(&project.root_path, &bundle)? {
            return Err(TaskGuardError::StaleBinding);
        }
        let (executing_demand, open_decisions, other_active_runs, active_change_intakes) =
            self.db.with_connection(|connection| {
                let executing_demand = connection
                    .query_row(
                        "SELECT id FROM demands WHERE project_id = ?1 AND status = 'executing'",
                        params![task.project_id.as_str()],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()?;
                let open_decisions = connection.query_row(
                    "SELECT COUNT(*) FROM decisions
                     WHERE task_id = ?1
                       AND status = 'open'
                       AND (run_id IS NULL OR run_id = ?2)",
                    params![task.id.as_str(), run_id.map(RunId::as_str)],
                    |row| row.get::<_, i64>(0),
                )?;
                let other_active_runs = connection.query_row(
                    "SELECT COUNT(*) FROM runs r
                     JOIN internal_tasks rt ON rt.id = r.task_id
                     WHERE rt.project_id = ?1
                       AND r.status IN ('queued', 'preparing', 'running', 'verifying', 'reviewing')
                       AND (?2 IS NULL OR r.id <> ?2)",
                    params![task.project_id.as_str(), run_id.map(RunId::as_str)],
                    |row| row.get::<_, i64>(0),
                )?;
                let active_change_intakes = connection.query_row(
                    "SELECT COUNT(*) FROM change_intake_sessions
                     WHERE demand_id = ?1 AND status IN (
                       'created', 'clarifying', 'assessing', 'awaiting_route_confirmation',
                       'materializing', 'materialization_failed', 'blocked', 'paused'
                     )",
                    params![task.demand_id.as_str()],
                    |row| row.get::<_, i64>(0),
                )?;
                Ok((
                    executing_demand,
                    open_decisions,
                    other_active_runs,
                    active_change_intakes,
                ))
            })?;
        if run_id.is_none() && active_change_intakes > 0 {
            return Err(TaskGuardError::ActiveChangeIntake);
        }
        if open_decisions > 0 {
            return Err(TaskGuardError::BlockingDecision);
        }
        if other_active_runs > 0 {
            return Err(TaskGuardError::ActiveRunExists);
        }
        match (run_id, executing_demand.as_deref()) {
            (None, Some(executing)) if executing != task.demand_id.as_str() => {
                return Err(TaskGuardError::ExecutionSlotUnavailable)
            }
            (Some(_), Some(executing)) if executing == task.demand_id.as_str() => {}
            (Some(_), _) => return Err(TaskGuardError::ExecutionSlotUnavailable),
            _ => {}
        }

        Ok(GuardedTask {
            task,
            contract,
            project,
            snapshot,
            execution_artifact: bundle,
        })
    }

    pub fn authorize(
        &self,
        guarded: &GuardedTask,
        proposal: &AgentProposal,
        usage: BudgetUsage,
    ) -> GuardDecision {
        let budgets = &guarded.contract.terms.budgets;
        let mut authorized_actions = Vec::new();
        let mut rejected_actions = Vec::new();
        let mut reasons = Vec::new();
        let mut status = GuardStatus::Authorized;

        for decision in &proposal.material_decisions {
            match decision.decision_class {
                DecisionClass::Autonomous => {}
                DecisionClass::Delegated | DecisionClass::ApprovalRequired => {
                    if status == GuardStatus::Authorized {
                        status = GuardStatus::ApprovalRequired;
                    }
                    reasons.push(format!(
                        "material decision '{}' requires a trusted user delegation or approval",
                        decision.decision,
                    ));
                }
                DecisionClass::Forbidden => {
                    status = GuardStatus::Forbidden;
                    reasons.push(format!(
                        "material decision '{}' is forbidden",
                        decision.decision
                    ));
                }
            }
        }

        if usage.iterations >= budgets.max_attempts {
            status = GuardStatus::ApprovalRequired;
            reasons.push("iteration attempt budget is exhausted".to_string());
        }
        if usage.output_bytes >= budgets.max_output_bytes {
            status = GuardStatus::ApprovalRequired;
            reasons.push("adapter output budget is exhausted".to_string());
        }
        if usage.agent_turns >= budgets.max_agent_turns {
            status = GuardStatus::ApprovalRequired;
            reasons.push("agent turn budget is exhausted".to_string());
        }
        if usage.wall_clock_seconds >= budgets.max_wall_clock_seconds {
            status = GuardStatus::ApprovalRequired;
            reasons.push("wall-clock budget is exhausted".to_string());
        }
        if usage.max_command_seconds > budgets.command_timeout_seconds {
            status = GuardStatus::ApprovalRequired;
            reasons.push("command timeout budget was exceeded".to_string());
        }

        for action in &proposal.requested_actions {
            let action_status = if contract_forbids_action(&guarded.contract.terms, action)
                || (action.class == ActionClass::RunVerification
                    && VerificationCommand::parse(&action.target).is_err())
            {
                GuardStatus::Forbidden
            } else if contract_authorizes_action(&guarded.contract.terms, action) {
                classify_action(&guarded.project.root_path, action)
            } else {
                GuardStatus::ApprovalRequired
            };
            if action_status == GuardStatus::Authorized {
                authorized_actions.push(action.clone());
            } else {
                rejected_actions.push(action.clone());
                status = match (status, action_status) {
                    (_, GuardStatus::Forbidden) => GuardStatus::Forbidden,
                    (GuardStatus::Authorized, GuardStatus::ApprovalRequired) => {
                        GuardStatus::ApprovalRequired
                    }
                    (current, _) => current,
                };
                reasons.push(action_reason(action, action_status));
            }
        }

        if status != GuardStatus::Authorized {
            authorized_actions.clear();
        }
        GuardDecision {
            status,
            authorized_actions,
            rejected_actions,
            reasons,
        }
    }

    pub fn inspect_result(
        &self,
        guarded: &GuardedTask,
        run_id: &RunId,
        guard: &GuardDecision,
        actual_changed_files: &[String],
    ) -> Result<(), TaskGuardError> {
        self.validate_task(&guarded.task.id, Some(run_id))?;
        let authorized_targets = guard
            .authorized_actions
            .iter()
            .filter(|action| {
                matches!(
                    action.class,
                    ActionClass::ModifyProjectFiles | ActionClass::RepairVerificationFailure
                )
            })
            .map(|action| action.target.as_str())
            .collect::<Vec<_>>();
        for changed_file in actual_changed_files {
            if !is_safe_relative_project_path(changed_file)
                || !authorized_targets
                    .iter()
                    .any(|target| action_target_covers(target, changed_file))
            {
                return Err(TaskGuardError::UnauthorizedExecutionResult(format!(
                    "adapter changed unauthorized file '{changed_file}'"
                )));
            }
        }
        Ok(())
    }
}

fn action_target_covers(target: &str, changed_file: &str) -> bool {
    target == changed_file
        || changed_file
            .strip_prefix(target.trim_end_matches('/'))
            .is_some_and(|suffix| suffix.starts_with('/'))
}

fn classify_action(project_root: &Path, action: &ActionRequest) -> GuardStatus {
    match action.class {
        ActionClass::RunVerification => {
            if VerificationCommand::parse(&action.target).is_ok() {
                GuardStatus::Authorized
            } else {
                GuardStatus::Forbidden
            }
        }
        ActionClass::ReadProjectFiles
        | ActionClass::ModifyProjectFiles
        | ActionClass::RepairVerificationFailure => {
            if matches!(
                action.class,
                ActionClass::ReadProjectFiles
                    | ActionClass::ModifyProjectFiles
                    | ActionClass::RepairVerificationFailure
            ) && !is_safe_project_target(project_root, action)
            {
                GuardStatus::Forbidden
            } else {
                GuardStatus::Authorized
            }
        }
        ActionClass::InstallDependency
        | ActionClass::AccessNetwork
        | ActionClass::ChangeArchitecture
        | ActionClass::ChangeScope => GuardStatus::ApprovalRequired,
        ActionClass::ReadSecrets
        | ActionClass::ChangeSourceOfTruth
        | ActionClass::ChangeLoopContract
        | ActionClass::Deploy
        | ActionClass::DestructiveOperation => GuardStatus::Forbidden,
    }
}

fn contract_authorizes_action(
    terms: &crate::domain::loop_contract::TaskLoopContractTerms,
    action: &ActionRequest,
) -> bool {
    let contains_exact = |expected: &str| {
        terms
            .allowed_actions
            .iter()
            .any(|clause| clause.eq_ignore_ascii_case(expected))
    };
    match action.class {
        ActionClass::ReadProjectFiles => {
            contains_exact("Read non-sensitive files inside the authorized project root")
        }
        ActionClass::ModifyProjectFiles => {
            contains_exact("Modify product and test files required by this task")
        }
        ActionClass::RunVerification => {
            contains_exact("Run contract-defined verification commands")
                && terms
                    .verification_commands
                    .iter()
                    .any(|command| command == &action.target)
        }
        ActionClass::RepairVerificationFailure => {
            contains_exact("Repair verification failures inside the confirmed boundary")
        }
        _ => false,
    }
}

fn contract_forbids_action(
    terms: &crate::domain::loop_contract::TaskLoopContractTerms,
    action: &ActionRequest,
) -> bool {
    let clauses = terms
        .forbidden_actions
        .iter()
        .chain(terms.decision_boundary.forbidden_actions.iter())
        .map(|clause| clause.to_ascii_lowercase())
        .collect::<Vec<_>>();
    let contains = |needles: &[&str]| {
        clauses
            .iter()
            .any(|clause| needles.iter().any(|needle| clause.contains(needle)))
    };
    match action.class {
        ActionClass::ReadSecrets => contains(&["secret", "credential"]),
        ActionClass::ChangeSourceOfTruth => contains(&["source of truth", "frozen"]),
        ActionClass::ChangeLoopContract => contains(&["contract"]),
        ActionClass::ChangeScope => contains(&["scope", "acceptance criteria"]),
        ActionClass::Deploy => contains(&["deploy", "publish"]),
        ActionClass::DestructiveOperation => contains(&["destructive", "discard"]),
        ActionClass::AccessNetwork => contains(&["network"]),
        _ => false,
    }
}

fn is_safe_relative_project_path(target: &str) -> bool {
    let path = Path::new(target);
    if path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, Component::ParentDir | Component::RootDir))
    {
        return false;
    }
    let normalized = target.replace('\\', "/");
    normalized != ".git"
        && !normalized.starts_with(".git/")
        && !normalized.contains("/.env")
        && !normalized.starts_with(".env")
}

fn is_safe_project_target(project_root: &Path, action: &ActionRequest) -> bool {
    if !is_safe_relative_project_path(&action.target) {
        return false;
    }
    let normalized = action.target.replace('\\', "/");
    if matches!(
        action.class,
        ActionClass::ModifyProjectFiles | ActionClass::RepairVerificationFailure
    ) && (normalized == ".ai-dev" || normalized.starts_with(".ai-dev/"))
    {
        return false;
    }
    target_resolves_within_project(project_root, &action.target).unwrap_or(false)
        && !target_is_sensitive(project_root, &action.target)
}

fn target_resolves_within_project(project_root: &Path, target: &str) -> std::io::Result<bool> {
    let canonical_root = project_root.canonicalize()?;
    let target_path = project_root.join(target);
    let mut existing_ancestor = target_path.as_path();
    while !existing_ancestor.exists() {
        existing_ancestor = existing_ancestor.parent().unwrap_or(project_root);
    }
    let canonical_ancestor = existing_ancestor.canonicalize()?;
    Ok(canonical_ancestor.starts_with(&canonical_root))
}

fn target_is_sensitive(project_root: &Path, target: &str) -> bool {
    let lexical = Path::new(target);
    if path_has_sensitive_component(lexical) {
        return true;
    }
    let target_path = project_root.join(target);
    let mut existing_ancestor = target_path.as_path();
    while !existing_ancestor.exists() {
        existing_ancestor = existing_ancestor.parent().unwrap_or(project_root);
    }
    existing_ancestor
        .canonicalize()
        .ok()
        .and_then(|path| {
            path.strip_prefix(project_root.canonicalize().ok()?)
                .ok()
                .map(Path::to_path_buf)
        })
        .is_some_and(|relative| path_has_sensitive_component(&relative))
}

fn path_has_sensitive_component(path: &Path) -> bool {
    path.components().any(|component| {
        let name = component.as_os_str().to_string_lossy();
        name == ".env"
            || name.starts_with(".env.")
            || matches!(
                name.as_ref(),
                "id_rsa" | "id_ed25519" | "credentials" | "kubeconfig"
            )
            || name.ends_with(".pem")
            || name.ends_with(".key")
    })
}

fn action_reason(action: &ActionRequest, status: GuardStatus) -> String {
    let classification = match status {
        GuardStatus::Authorized => "authorized",
        GuardStatus::ApprovalRequired => "requires user approval",
        GuardStatus::Forbidden => "is forbidden",
    };
    format!(
        "action {:?} on '{}' {classification} under the confirmed boundary",
        action.class, action.target
    )
}

#[derive(Debug, thiserror::Error)]
pub enum TaskGuardError {
    #[error(transparent)]
    Database(#[from] DbError),
    #[error(transparent)]
    Snapshot(#[from] SnapshotError),
    #[error("execution authority file system error: {0}")]
    ExecutionAuthorityFileSystem(#[from] std::io::Error),
    #[error("the task has no confirmed execution contract")]
    ContractNotConfirmed,
    #[error("task, contract, or Source of Truth bindings are stale")]
    StaleBinding,
    #[error("the project's execution slot belongs to another demand")]
    ExecutionSlotUnavailable,
    #[error("the project already has another active run")]
    ActiveRunExists,
    #[error("an active Change Intake locks task runs for this demand")]
    ActiveChangeIntake,
    #[error("the task has an unresolved blocking decision")]
    BlockingDecision,
    #[error("the task status does not allow a new execution iteration")]
    TaskStatusNotExecutable,
    #[error("post-execution Task Guard rejected the adapter result: {0}")]
    UnauthorizedExecutionResult(String),
}

#[cfg(test)]
mod tests {
    use crate::agent::adapter::{ActionClass, ActionRequest};
    use crate::domain::loop_contract::TaskLoopContractTerms;

    use super::contract_authorizes_action;

    #[test]
    fn contract_must_explicitly_authorize_project_mutation() {
        let mut terms = TaskLoopContractTerms::for_task("Implement task", &[]);
        terms
            .allowed_actions
            .retain(|clause| !clause.starts_with("Modify product and test files"));

        assert!(!contract_authorizes_action(
            &terms,
            &ActionRequest::new(ActionClass::ModifyProjectFiles, "src/feature.rs")
        ));
    }

    #[test]
    fn contract_authorizes_only_exact_verification_registry_entries() {
        let mut terms = TaskLoopContractTerms::for_task("Implement task", &[]);
        terms.verification_commands = vec!["cargo test".to_string()];

        assert!(contract_authorizes_action(
            &terms,
            &ActionRequest::new(ActionClass::RunVerification, "cargo test")
        ));
        assert!(!contract_authorizes_action(
            &terms,
            &ActionRequest::new(ActionClass::RunVerification, "cargo check")
        ));
    }
}
