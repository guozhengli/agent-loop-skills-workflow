use rusqlite::params;

use crate::db::{Database, DbError};
use crate::domain::ids::{RunId, TaskId};
use crate::domain::loop_contract::LoopContractStatus;
use crate::domain::run::{Run, RunStatus};

use super::loop_contracts::LoopContractRepository;
use super::tasks::InternalTaskRepository;

#[derive(Clone)]
pub struct RunRepository {
    db: Database,
}

impl RunRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn create(&self, task_id: &TaskId, adapter_kind: &str) -> Result<Run, DbError> {
        let tasks = InternalTaskRepository::new(self.db.clone());
        let contracts = LoopContractRepository::new(self.db.clone());
        let task = tasks.find(task_id)?.ok_or(DbError::ContractNotConfirmed)?;
        let contract_id = task.loop_contract_id.ok_or(DbError::ContractNotConfirmed)?;
        let contract = contracts
            .find(&contract_id)?
            .ok_or(DbError::ContractNotConfirmed)?;

        if contract.status != LoopContractStatus::Confirmed {
            return Err(DbError::ContractNotConfirmed);
        }

        let run = Run {
            id: RunId::generate(),
            task_id: task_id.clone(),
            loop_contract_id: contract_id,
            adapter_kind: adapter_kind.to_string(),
            status: RunStatus::Queued,
            attempt: 1,
        };

        self.db.with_connection(|connection| {
            connection.execute(
                "INSERT INTO runs
                 (id, task_id, loop_contract_id, adapter_kind, status, attempt)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    run.id.as_str(),
                    run.task_id.as_str(),
                    run.loop_contract_id.as_str(),
                    run.adapter_kind,
                    "queued",
                    run.attempt
                ],
            )?;
            Ok(())
        })?;

        Ok(run)
    }
}
