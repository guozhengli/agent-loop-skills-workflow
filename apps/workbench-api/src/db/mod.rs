use rusqlite::Connection;
use std::sync::{Arc, Mutex};

pub mod repositories;

#[derive(Clone)]
pub struct Database {
    connection: Arc<Mutex<Connection>>,
}

impl Database {
    pub fn open_in_memory() -> Result<Self, DbError> {
        let connection = Connection::open_in_memory()?;
        connection.execute_batch(include_str!("../../migrations/0001_initial.sql"))?;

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
    #[error("database lock poisoned")]
    LockPoisoned,
    #[error("loop contract must be confirmed before creating a run")]
    ContractNotConfirmed,
}

impl DbError {
    pub fn is_contract_not_confirmed(&self) -> bool {
        matches!(self, Self::ContractNotConfirmed)
    }
}
