use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::{Arc, Mutex};

use serde::Serialize;

use crate::agent::adapter::{AdapterAvailabilityStatus, AgentAdapter};
use crate::agent::codex_cli::{CodexCliAdapter, CodexCliConfig};
use crate::agent::codex_reviewer::{CodexCliReviewer, CodexCliReviewerConfig};
use crate::agent::codex_runtime::lease_dir;
use crate::agent::process::{OrphanReconciliationReport, ProcessSupervisor};
use crate::db::repositories::RunRepository;
use crate::db::{Database, DbError};
use crate::domain::ids::{RunId, TaskId};
use crate::domain::run::Run;
use crate::orchestration::coordinator::{CoordinatorError, LoopCoordinator};
use crate::orchestration::reviewer::{ChangeReviewer, ReviewError, VerificationRunner};
use crate::verification::runner::{
    verification_lease_dir, LocalVerificationRunner, VerificationCommand,
};

pub trait TaskRuntimeFactory: Send + Sync {
    fn check_capabilities(&self) -> Result<RuntimeCapabilities, RuntimeError>;
    fn create_bundle(&self, run_id: &RunId) -> Result<TaskRuntimeBundle, RuntimeError>;

    fn reconcile_orphans(&self) -> Result<RuntimeOrphanReport, RuntimeError> {
        Ok(RuntimeOrphanReport::default())
    }
}

pub struct TaskRuntimeBundle {
    pub maker: Box<dyn AgentAdapter + Send>,
    pub verifier: Box<dyn VerificationRunner + Send>,
    pub checker: Box<dyn ChangeReviewer + Send>,
    pub cancellation: RunCancellation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RuntimeCapabilities {
    pub adapter_kind: String,
    pub maker_available: bool,
    pub verifier_available: bool,
    pub checker_available: bool,
}

impl RuntimeCapabilities {
    pub fn codex_available() -> Self {
        Self {
            adapter_kind: "codex_cli".to_string(),
            maker_available: true,
            verifier_available: true,
            checker_available: true,
        }
    }

    pub fn is_ready(&self) -> bool {
        self.maker_available && self.verifier_available && self.checker_available
    }
}

#[derive(Clone)]
pub struct RunCancellation {
    maker: CancelFn,
    verifier: CancelFn,
    checker: CancelFn,
}

type CancelFn = Arc<dyn Fn(&RunId) -> Result<(), String> + Send + Sync>;

impl RunCancellation {
    pub fn new(
        maker: impl Fn(&RunId) -> Result<(), String> + Send + Sync + 'static,
        verifier: impl Fn(&RunId) -> Result<(), String> + Send + Sync + 'static,
        checker: impl Fn(&RunId) -> Result<(), String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            maker: Arc::new(maker),
            verifier: Arc::new(verifier),
            checker: Arc::new(checker),
        }
    }

    pub fn noop() -> Self {
        Self::new(|_| Ok(()), |_| Ok(()), |_| Ok(()))
    }

    pub fn cancel(&self, run_id: &RunId) -> Result<(), RuntimeError> {
        let mut failures = Vec::new();
        for cancel in [&self.maker, &self.verifier, &self.checker] {
            if let Err(error) = cancel(run_id) {
                failures.push(error);
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(RuntimeError::Cancellation(failures.join("; ")))
        }
    }
}

#[derive(Clone)]
pub struct ProductionTaskRuntimeFactory {
    db: Database,
    maker_config: CodexCliConfig,
    checker_config: CodexCliReviewerConfig,
}

impl ProductionTaskRuntimeFactory {
    pub fn new(db: Database) -> Self {
        Self {
            db,
            maker_config: CodexCliConfig::default(),
            checker_config: CodexCliReviewerConfig::default(),
        }
    }
}

impl TaskRuntimeFactory for ProductionTaskRuntimeFactory {
    fn check_capabilities(&self) -> Result<RuntimeCapabilities, RuntimeError> {
        let maker = CodexCliAdapter::new(self.maker_config.clone());
        let availability = maker.check_available()?;
        let ready = availability.status == AdapterAvailabilityStatus::Available;
        Ok(RuntimeCapabilities {
            adapter_kind: maker.kind().to_string(),
            maker_available: ready,
            verifier_available: true,
            checker_available: ready,
        })
    }

    fn create_bundle(&self, _run_id: &RunId) -> Result<TaskRuntimeBundle, RuntimeError> {
        let maker_supervisor = ProcessSupervisor::new();
        let verifier_supervisor = ProcessSupervisor::new();
        let checker_supervisor = ProcessSupervisor::new();
        let maker =
            CodexCliAdapter::with_supervisor(self.maker_config.clone(), maker_supervisor.clone());
        let verifier =
            LocalVerificationRunner::with_supervisor(self.db.clone(), verifier_supervisor.clone());
        let checker = CodexCliReviewer::with_supervisor(
            self.checker_config.clone(),
            checker_supervisor.clone(),
        );
        let cancellation = RunCancellation::new(
            move |run_id| {
                maker_supervisor
                    .cancel(run_id.as_str())
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            },
            move |run_id| {
                verifier_supervisor
                    .cancel(run_id.as_str())
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            },
            move |run_id| {
                checker_supervisor
                    .cancel(run_id.as_str())
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            },
        );
        Ok(TaskRuntimeBundle {
            maker: Box::new(maker),
            verifier: Box::new(verifier),
            checker: Box::new(checker),
            cancellation,
        })
    }

    fn reconcile_orphans(&self) -> Result<RuntimeOrphanReport, RuntimeError> {
        let maker = CodexCliAdapter::new(self.maker_config.clone()).reconcile_orphans()?;
        let supervisor = ProcessSupervisor::new();
        let verifier = supervisor.reconcile_orphans(&verification_lease_dir())?;
        let checker = supervisor.reconcile_orphans(&lease_dir("reviewer"))?;
        let report = RuntimeOrphanReport::from_reports([maker, verifier, checker]);
        if report.skipped > 0 {
            return Err(RuntimeError::OrphanReconciliationSkipped(report.skipped));
        }
        Ok(report)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuntimeOrphanReport {
    pub terminated: usize,
    pub already_exited: usize,
    pub skipped: usize,
}

impl RuntimeOrphanReport {
    fn from_reports(reports: impl IntoIterator<Item = OrphanReconciliationReport>) -> Self {
        reports
            .into_iter()
            .fold(Self::default(), |mut total, report| {
                total.terminated += report.terminated.len();
                total.already_exited += report.already_exited.len();
                total.skipped += report.skipped.len();
                total
            })
    }
}

#[derive(Clone)]
pub struct TaskExecutionRuntime {
    db: Database,
    coordinator: LoopCoordinator,
    factory: Arc<dyn TaskRuntimeFactory>,
    active: Arc<Mutex<HashMap<RunId, RunCancellation>>>,
}

impl TaskExecutionRuntime {
    pub fn new(db: Database, factory: Arc<dyn TaskRuntimeFactory>) -> Self {
        Self {
            coordinator: LoopCoordinator::new(db.clone()),
            db,
            factory,
            active: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn capabilities(&self) -> Result<RuntimeCapabilities, RuntimeError> {
        let capabilities = self.factory.check_capabilities()?;
        if capabilities.is_ready() {
            Ok(capabilities)
        } else {
            Err(RuntimeError::Unavailable(capabilities))
        }
    }

    pub(crate) fn database(&self) -> &Database {
        &self.db
    }

    pub(crate) fn reconcile_orphans(&self) -> Result<RuntimeOrphanReport, RuntimeError> {
        self.factory.reconcile_orphans()
    }

    fn capabilities_for_task(&self, task_id: &TaskId) -> Result<RuntimeCapabilities, RuntimeError> {
        let mut capabilities = self.capabilities()?;
        if !self.verification_dependencies_available(task_id)? {
            capabilities.verifier_available = false;
            return Err(RuntimeError::Unavailable(capabilities));
        }
        Ok(capabilities)
    }

    fn verification_dependencies_available(&self, task_id: &TaskId) -> Result<bool, RuntimeError> {
        let (project_root, commands) = self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT p.root_path, c.verification_commands_json
                     FROM internal_tasks t
                     JOIN projects p ON p.id = t.project_id
                     JOIN loop_contracts c ON c.id = t.loop_contract_id
                     WHERE t.id = ?1",
                    rusqlite::params![task_id.as_str()],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                )
                .map_err(DbError::from)
        })?;
        let commands: Vec<String> = serde_json::from_str(&commands).map_err(DbError::from)?;
        for command in commands {
            let command = VerificationCommand::parse(&command)?;
            if !executable_available(Path::new(&project_root), command.program()) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(crate) fn block_recovery_error(&self, run: &Run, reason: &str) -> Result<(), RuntimeError> {
        self.coordinator
            .block_active_run_for_runtime(&run.task_id, &run.id, reason)?;
        Ok(())
    }

    pub fn prepare(&self, task_id: &TaskId) -> Result<Run, RuntimeError> {
        let capabilities = self.capabilities_for_task(task_id)?;
        let run = self
            .coordinator
            .prepare_run(task_id, &capabilities.adapter_kind)?;
        let bundle = match self.factory.create_bundle(&run.id) {
            Ok(bundle) => bundle,
            Err(error) => {
                self.coordinator.fail_active_run_for_runtime(
                    task_id,
                    &run,
                    &format!("runtime bundle creation failed: {error}"),
                )?;
                return Err(error);
            }
        };
        self.active
            .lock()
            .map_err(|_| RuntimeError::RegistryPoisoned)?
            .insert(run.id.clone(), bundle.cancellation.clone());
        if let Err(error) = self.spawn(run.clone(), task_id.clone(), bundle) {
            if let Ok(mut active) = self.active.lock() {
                active.remove(&run.id);
            }
            self.coordinator.fail_active_run_for_runtime(
                task_id,
                &run,
                &format!("background runtime spawn failed: {error}"),
            )?;
            return Err(error);
        }
        Ok(run)
    }

    pub(crate) fn recover_active(&self, run: Run) -> Result<RecoveryAction, RuntimeError> {
        if self.coordinator.cancellation_requested(&run.id)? {
            self.coordinator.cancel_active_run(&run.task_id, &run)?;
            return Ok(RecoveryAction::Cancelled);
        }
        if self
            .coordinator
            .reconcile_interrupted_run(&run.task_id, &run.id)?
        {
            return Ok(RecoveryAction::Blocked);
        }
        match self.coordinator.finalize_recoverable_passed_candidate(&run) {
            Ok(true) => return Ok(RecoveryAction::Resumed),
            Ok(false) => {}
            Err(error) => {
                self.coordinator.block_active_run_for_runtime(
                    &run.task_id,
                    &run.id,
                    &format!("persisted passed candidate could not be finalized: {error}"),
                )?;
                return Ok(RecoveryAction::Blocked);
            }
        }
        if !self.coordinator.recovery_binding_is_current(&run) {
            self.coordinator.block_active_run_for_runtime(
                &run.task_id,
                &run.id,
                "the persisted execution binding is stale during restart recovery",
            )?;
            return Ok(RecoveryAction::Blocked);
        }
        let capabilities = match self.capabilities_for_task(&run.task_id) {
            Ok(capabilities) => capabilities,
            Err(RuntimeError::Unavailable(_)) => {
                self.coordinator.block_active_run_for_runtime(
                    &run.task_id,
                    &run.id,
                    "required runtime capabilities are unavailable during restart recovery",
                )?;
                return Ok(RecoveryAction::Blocked);
            }
            Err(error) => return Err(error),
        };
        if capabilities.adapter_kind != run.adapter_kind {
            self.coordinator.block_active_run_for_runtime(
                &run.task_id,
                &run.id,
                "the persisted run requires a different adapter kind",
            )?;
            return Ok(RecoveryAction::Blocked);
        }
        let bundle = self.factory.create_bundle(&run.id)?;
        self.active
            .lock()
            .map_err(|_| RuntimeError::RegistryPoisoned)?
            .insert(run.id.clone(), bundle.cancellation.clone());
        if let Err(error) = self.spawn(run.clone(), run.task_id.clone(), bundle) {
            if let Ok(mut active) = self.active.lock() {
                active.remove(&run.id);
            }
            self.coordinator.fail_active_run_for_runtime(
                &run.task_id,
                &run,
                &format!("restart recovery spawn failed: {error}"),
            )?;
            return Err(error);
        }
        Ok(RecoveryAction::Resumed)
    }

    pub fn cancel(&self, run_id: &RunId) -> Result<Run, RuntimeError> {
        let run = RunRepository::new(self.db.clone()).request_cancellation(run_id)?;
        if let Some(cancellation) = self
            .active
            .lock()
            .map_err(|_| RuntimeError::RegistryPoisoned)?
            .get(run_id)
            .cloned()
        {
            let _ = cancellation.cancel(run_id);
        }
        Ok(run)
    }

    pub fn has_active_handle(&self, run_id: &RunId) -> Result<bool, RuntimeError> {
        Ok(self
            .active
            .lock()
            .map_err(|_| RuntimeError::RegistryPoisoned)?
            .contains_key(run_id))
    }

    fn spawn(
        &self,
        run: Run,
        task_id: TaskId,
        mut bundle: TaskRuntimeBundle,
    ) -> Result<(), RuntimeError> {
        let runtime = tokio::runtime::Handle::try_current()
            .map_err(|error| RuntimeError::Spawn(error.to_string()))?;
        let coordinator = self.coordinator.clone();
        let active = self.active.clone();
        runtime.spawn_blocking(move || {
            let result = catch_unwind(AssertUnwindSafe(|| {
                coordinator.execute_prepared_run(
                    &run.id,
                    &task_id,
                    bundle.maker.as_mut(),
                    bundle.verifier.as_mut(),
                    bundle.checker.as_mut(),
                )
            }));
            let terminal_persisted = match result {
                Ok(Ok(_)) => true,
                Ok(Err(error)) => coordinator
                    .fail_active_run_for_runtime(
                        &task_id,
                        &run,
                        &format!("background execution failed: {error}"),
                    )
                    .is_ok(),
                Err(_) => coordinator
                    .fail_active_run_for_runtime(&task_id, &run, "background execution panicked")
                    .is_ok(),
            };
            if terminal_persisted {
                if let Ok(mut active) = active.lock() {
                    active.remove(&run.id);
                }
            }
        });
        Ok(())
    }
}

fn executable_available(project_root: &Path, program: &str) -> bool {
    if program.contains('/') {
        return is_executable(&project_root.join(program));
    }
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|directory| is_executable(&directory.join(program)))
}

fn is_executable(path: &Path) -> bool {
    path.metadata()
        .map(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecoveryAction {
    Resumed,
    Blocked,
    Cancelled,
}

#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    #[error(transparent)]
    Database(#[from] DbError),
    #[error(transparent)]
    Coordinator(#[from] CoordinatorError),
    #[error(transparent)]
    Adapter(#[from] crate::agent::adapter::AgentAdapterError),
    #[error(transparent)]
    Review(#[from] ReviewError),
    #[error(transparent)]
    Evidence(#[from] crate::services::evidence_service::EvidenceServiceError),
    #[error(transparent)]
    Process(#[from] crate::agent::process::ProcessError),
    #[error("runtime capabilities are unavailable")]
    Unavailable(RuntimeCapabilities),
    #[error("runtime cancellation failed: {0}")]
    Cancellation(String),
    #[error("runtime active-handle registry is poisoned")]
    RegistryPoisoned,
    #[error("background runtime is unavailable: {0}")]
    Spawn(String),
    #[error("orphan process reconciliation skipped {0} unsafe lease records")]
    OrphanReconciliationSkipped(usize),
    #[error("Acceptance recovery failed: {0}")]
    Acceptance(String),
}
