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

        connection.execute_batch(include_str!("../../migrations/0005_change_intake.sql"))?;
        let needs_delivery_plan_rebuild =
            !column_exists(&connection, "delivery_plans", "origin_kind")?;
        if needs_delivery_plan_rebuild {
            connection.execute_batch("PRAGMA foreign_keys = OFF;")?;
        }
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        add_column_if_missing(
            &transaction,
            "discovery_sessions",
            "presentation_locale",
            "TEXT",
        )?;
        add_column_if_missing(
            &transaction,
            "discovery_sessions",
            "presentation_version",
            "TEXT",
        )?;
        add_column_if_missing(
            &transaction,
            "discovery_sessions",
            "presentation_hash",
            "TEXT",
        )?;
        add_column_if_missing(
            &transaction,
            "discovery_sessions",
            "presentation_acknowledgement_id",
            "TEXT REFERENCES project_policy_presentation_acknowledgements(id) ON DELETE RESTRICT",
        )?;
        add_column_if_missing(
            &transaction,
            "discovery_sessions",
            "origin_change_intake_id",
            "TEXT REFERENCES change_intake_sessions(id) ON DELETE RESTRICT",
        )?;
        for column in [
            "presentation_locale",
            "presentation_version",
            "presentation_hash",
        ] {
            add_column_if_missing(&transaction, "acceptance_records", column, "TEXT")?;
        }
        add_column_if_missing(
            &transaction,
            "acceptance_records",
            "presentation_acknowledgement_id",
            "TEXT REFERENCES project_policy_presentation_acknowledgements(id) ON DELETE RESTRICT",
        )?;
        add_column_if_missing(
            &transaction,
            "internal_tasks",
            "replaces_task_id",
            "TEXT REFERENCES internal_tasks(id) ON DELETE RESTRICT",
        )?;
        add_column_if_missing(
            &transaction,
            "internal_tasks",
            "origin_change_intake_id",
            "TEXT REFERENCES change_intake_sessions(id) ON DELETE RESTRICT",
        )?;
        add_column_if_missing(
            &transaction,
            "user_stories",
            "replaces_story_id",
            "TEXT REFERENCES user_stories(id) ON DELETE RESTRICT",
        )?;
        add_column_if_missing(
            &transaction,
            "user_stories",
            "origin_change_intake_id",
            "TEXT REFERENCES change_intake_sessions(id) ON DELETE RESTRICT",
        )?;
        add_column_if_missing(
            &transaction,
            "loop_contracts",
            "replaces_contract_id",
            "TEXT REFERENCES loop_contracts(id) ON DELETE RESTRICT",
        )?;
        add_column_if_missing(
            &transaction,
            "loop_contracts",
            "origin_change_intake_id",
            "TEXT REFERENCES change_intake_sessions(id) ON DELETE RESTRICT",
        )?;
        add_column_if_missing(
            &transaction,
            "demands",
            "origin_change_intake_id",
            "TEXT REFERENCES change_intake_sessions(id) ON DELETE RESTRICT",
        )?;
        add_column_if_missing(
            &transaction,
            "demands",
            "parent_demand_id",
            "TEXT REFERENCES demands(id) ON DELETE RESTRICT",
        )?;
        if needs_delivery_plan_rebuild {
            transaction.execute_batch(
                "CREATE TABLE delivery_plans_new (
                   id TEXT PRIMARY KEY,
                   session_id TEXT UNIQUE REFERENCES discovery_sessions(id) ON DELETE CASCADE,
                   demand_id TEXT NOT NULL REFERENCES demands(id) ON DELETE CASCADE,
                   source_snapshot_id TEXT NOT NULL
                     REFERENCES source_of_truth_snapshots(id) ON DELETE RESTRICT,
                   content_hash TEXT NOT NULL,
                   status TEXT NOT NULL DEFAULT 'draft',
                   origin_kind TEXT NOT NULL DEFAULT 'discovery' CHECK (
                     origin_kind IN ('discovery', 'change_intake_replacement')
                   ),
                   origin_change_intake_id TEXT
                     REFERENCES change_intake_sessions(id) ON DELETE RESTRICT,
                   replaces_delivery_plan_id TEXT
                     REFERENCES delivery_plans_new(id) ON DELETE RESTRICT,
                   created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                   CHECK (
                     (origin_kind = 'discovery' AND session_id IS NOT NULL
                       AND origin_change_intake_id IS NULL)
                     OR
                     (origin_kind = 'change_intake_replacement' AND session_id IS NULL
                       AND origin_change_intake_id IS NOT NULL)
                   )
                 );
                 INSERT INTO delivery_plans_new
                   (id, session_id, demand_id, source_snapshot_id, content_hash, status,
                    origin_kind, created_at)
                 SELECT id, session_id, demand_id, source_snapshot_id, content_hash, status,
                        'discovery', created_at
                 FROM delivery_plans;
                 DROP TABLE delivery_plans;
                 ALTER TABLE delivery_plans_new RENAME TO delivery_plans;",
            )?;
        }
        transaction.commit()?;
        if needs_delivery_plan_rebuild {
            connection.execute_batch("PRAGMA foreign_keys = ON;")?;
        }
        let foreign_key_errors: i64 =
            connection.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })?;
        if foreign_key_errors != 0 {
            return Err(DbError::ForeignKeyCheckFailed(foreign_key_errors));
        }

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

fn column_exists(connection: &Connection, table: &str, column: &str) -> Result<bool, DbError> {
    Ok(connection.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM pragma_table_info(?1)
           WHERE name = ?2
         )",
        (table, column),
        |row| row.get(0),
    )?)
}

fn add_column_if_missing(
    connection: &Connection,
    table: &str,
    column: &str,
    definition: &str,
) -> Result<(), DbError> {
    if !column_exists(connection, table, column)? {
        connection.execute_batch(&format!(
            "ALTER TABLE {table} ADD COLUMN {column} {definition};"
        ))?;
    }
    Ok(())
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
    #[error("database foreign key check failed with {0} violation(s)")]
    ForeignKeyCheckFailed(i64),
    #[error("change intake state changed while the operation was being recorded")]
    ChangeIntakeConflict,
    #[error("change intake materialization lease is held by another worker")]
    ChangeIntakeLeaseUnavailable,
    #[error("loop contract must be confirmed before creating a run")]
    ContractNotConfirmed,
    #[error("loop contract is missing required execution fields")]
    ContractNotReady,
    #[error("another demand is already executing for this project")]
    ExecutingDemandExists,
    #[error("another task run is already active for this project")]
    ActiveRunExists,
    #[error("an active Change Intake locks task runs for this demand")]
    ActiveChangeIntakeExists,
    #[error("the local execution slot stayed busy for the full wait window; retry the operation")]
    ExecutionSlotBusy,
    #[error("the required system loop policy has not been acknowledged")]
    PolicyNotAcknowledged,
    #[error("the required Chinese policy presentation has not been acknowledged")]
    PolicyPresentationNotAcknowledged,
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

    pub fn is_policy_presentation_not_acknowledged(&self) -> bool {
        matches!(self, Self::PolicyPresentationNotAcknowledged)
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
