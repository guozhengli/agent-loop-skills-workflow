use rusqlite::{params, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::db::{Database, DbError};
use crate::domain::ids::RunId;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunEventRecord {
    pub run_id: RunId,
    pub seq: i64,
    pub event_type: String,
    pub payload: serde_json::Value,
    pub created_at: String,
}

#[derive(Clone)]
pub struct RunEventRepository {
    db: Database,
}

impl RunEventRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn append(
        &self,
        run_id: &RunId,
        event_type: &str,
        payload: serde_json::Value,
    ) -> Result<RunEventRecord, DbError> {
        self.db.with_connection(|connection| {
            let transaction =
                Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
            let event = self.append_in_transaction(&transaction, run_id, event_type, &payload)?;
            transaction.commit()?;
            Ok(event)
        })
    }

    pub fn append_in_transaction(
        &self,
        transaction: &Transaction<'_>,
        run_id: &RunId,
        event_type: &str,
        payload: &serde_json::Value,
    ) -> Result<RunEventRecord, DbError> {
        let payload_json = serde_json::to_string(payload)?;
        let (seq, created_at) = transaction.query_row(
            "INSERT INTO run_events (run_id, seq, event_type, payload_json)
             SELECT ?1, COALESCE(MAX(seq), 0) + 1, ?2, ?3
             FROM run_events
             WHERE run_id = ?1
             RETURNING seq, created_at",
            params![run_id.as_str(), event_type, payload_json],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        )?;
        Ok(RunEventRecord {
            run_id: run_id.clone(),
            seq,
            event_type: event_type.to_string(),
            payload: payload.clone(),
            created_at,
        })
    }

    pub fn list_after(
        &self,
        run_id: &RunId,
        after_seq: i64,
        limit: usize,
    ) -> Result<Vec<RunEventRecord>, DbError> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT run_id, seq, event_type, payload_json, created_at
                 FROM run_events
                 WHERE run_id = ?1 AND seq > ?2
                 ORDER BY seq
                 LIMIT ?3",
            )?;
            let rows = statement.query_map(params![run_id.as_str(), after_seq, limit], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                ))
            })?;
            rows.map(|row| {
                let (run_id, seq, event_type, payload, created_at) = row?;
                Ok(RunEventRecord {
                    run_id: RunId::new(run_id),
                    seq,
                    event_type,
                    payload: serde_json::from_str(&payload)?,
                    created_at,
                })
            })
            .collect()
        })
    }
}
