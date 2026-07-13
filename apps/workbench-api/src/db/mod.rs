use rusqlite::{Connection, TransactionBehavior};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub mod repositories;

#[derive(Clone)]
pub struct Database {
    connection: Arc<Mutex<Connection>>,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self, DbError> {
        Self::open_with_busy_timeout(path, Duration::from_secs(5))
    }

    pub fn open_with_busy_timeout(path: &Path, busy_timeout: Duration) -> Result<Self, DbError> {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
        }
        Self::from_connection(Connection::open(path)?, busy_timeout)
    }

    pub fn open_in_memory() -> Result<Self, DbError> {
        Self::from_connection(Connection::open_in_memory()?, Duration::from_secs(5))
    }

    fn from_connection(
        mut connection: Connection,
        busy_timeout: Duration,
    ) -> Result<Self, DbError> {
        connection.busy_timeout(busy_timeout)?;
        connection.execute_batch(include_str!("../../migrations/0001_initial.sql"))?;
        connection.execute_batch(include_str!("../../migrations/0002_agentic_loop.sql"))?;
        let has_verification_registry = connection.query_row(
            "SELECT EXISTS(
               SELECT 1 FROM pragma_table_info('loop_contracts')
               WHERE name = 'verification_commands_json'
             )",
            [],
            |row| row.get::<_, bool>(0),
        )?;
        if !has_verification_registry {
            connection.execute_batch(include_str!(
                "../../migrations/0003_verification_registry.sql"
            ))?;
        }
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let has_cancellation_requested_at = transaction.query_row(
            "SELECT EXISTS(
               SELECT 1 FROM pragma_table_info('runs')
               WHERE name = 'cancellation_requested_at'
             )",
            [],
            |row| row.get::<_, bool>(0),
        )?;
        if !has_cancellation_requested_at {
            transaction
                .execute_batch("ALTER TABLE runs ADD COLUMN cancellation_requested_at TEXT;")?;
        }
        let has_finding_details_json = transaction.query_row(
            "SELECT EXISTS(
               SELECT 1 FROM pragma_table_info('reviewer_results')
               WHERE name = 'finding_details_json'
             )",
            [],
            |row| row.get::<_, bool>(0),
        )?;
        if !has_finding_details_json {
            transaction.execute_batch(
                "ALTER TABLE reviewer_results
                 ADD COLUMN finding_details_json TEXT NOT NULL DEFAULT '[]';",
            )?;
        }
        for column in [
            "criterion_evidence_refs_json",
            "evidence_evidence_refs_json",
        ] {
            let exists = transaction.query_row(
                "SELECT EXISTS(
                   SELECT 1 FROM pragma_table_info('reviewer_results')
                   WHERE name = ?1
                 )",
                [column],
                |row| row.get::<_, bool>(0),
            )?;
            if !exists {
                transaction.execute_batch(&format!(
                    "ALTER TABLE reviewer_results
                     ADD COLUMN {column} TEXT NOT NULL DEFAULT '{{}}';"
                ))?;
            }
        }
        transaction.execute_batch(include_str!(
            "../../migrations/0004_evidence_acceptance.sql"
        ))?;
        transaction.commit()?;

        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
        })
    }

    pub(crate) fn with_connection<T>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T, DbError>,
    ) -> Result<T, DbError> {
        let connection = self.connection.lock().map_err(|_| DbError::LockPoisoned)?;
        f(&connection)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("database JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("database lock poisoned")]
    LockPoisoned,
    #[error("database file system error: {0}")]
    FileSystem(#[from] std::io::Error),
    #[error("loop contract must be confirmed before creating a run")]
    ContractNotConfirmed,
    #[error("loop contract is missing required execution fields")]
    ContractNotReady,
    #[error("another demand is already executing for this project")]
    ExecutingDemandExists,
    #[error("another task run is already active for this project")]
    ActiveRunExists,
    #[error("the local execution slot stayed busy for the full wait window; retry the operation")]
    ExecutionSlotBusy,
    #[error("the required system loop policy has not been acknowledged")]
    PolicyNotAcknowledged,
    #[error("the task or contract is bound to stale execution context")]
    StaleContractBinding,
    #[error("the referenced records do not belong to the same workflow context")]
    ContextMismatch,
    #[error("invalid discovery session state transition")]
    InvalidDiscoveryTransition,
    #[error("a discovery readiness or confirmation gate is not satisfied")]
    DiscoveryGateNotSatisfied,
    #[error("discovery domain resolution requires a valid status and reason")]
    InvalidDomainResolution,
    #[error("the discovery loop attempted an operation outside its fixed authority")]
    DiscoveryPolicyViolation,
    #[error("the requested discovery policy does not match the bundled policy")]
    StaleDiscoveryPolicy,
    #[error("this demand already has an active discovery session")]
    ActiveDiscoveryExists,
    #[error("required record was not found")]
    NotFound,
    #[error("the task status does not allow this operation")]
    InvalidTaskStatus,
    #[error("invalid workflow state transition")]
    InvalidStateTransition,
    #[error("invalid persisted state for {entity}: {status}")]
    InvalidPersistedState {
        entity: &'static str,
        status: String,
    },
    #[error("multiple open recovery decisions are bound to the blocked run")]
    ConflictingRecoveryDecisions,
    #[error("injected persistence failure")]
    InjectedPersistenceFailure,
}

impl DbError {
    pub fn is_contract_not_confirmed(&self) -> bool {
        matches!(self, Self::ContractNotConfirmed)
    }

    pub fn is_contract_not_ready(&self) -> bool {
        matches!(self, Self::ContractNotReady)
    }

    pub fn is_executing_demand_exists(&self) -> bool {
        matches!(self, Self::ExecutingDemandExists)
    }

    pub fn is_execution_slot_busy(&self) -> bool {
        matches!(self, Self::ExecutionSlotBusy)
    }

    pub fn is_policy_not_acknowledged(&self) -> bool {
        matches!(self, Self::PolicyNotAcknowledged)
    }

    pub fn is_stale_contract_binding(&self) -> bool {
        matches!(self, Self::StaleContractBinding)
    }

    pub fn is_context_mismatch(&self) -> bool {
        matches!(self, Self::ContextMismatch)
    }

    pub fn is_invalid_discovery_transition(&self) -> bool {
        matches!(self, Self::InvalidDiscoveryTransition)
    }

    pub fn is_discovery_gate_not_satisfied(&self) -> bool {
        matches!(self, Self::DiscoveryGateNotSatisfied)
    }

    pub fn is_invalid_domain_resolution(&self) -> bool {
        matches!(self, Self::InvalidDomainResolution)
    }

    pub fn is_discovery_policy_violation(&self) -> bool {
        matches!(self, Self::DiscoveryPolicyViolation)
    }

    pub fn is_stale_discovery_policy(&self) -> bool {
        matches!(self, Self::StaleDiscoveryPolicy)
    }

    pub fn is_active_discovery_exists(&self) -> bool {
        matches!(self, Self::ActiveDiscoveryExists)
    }
}
