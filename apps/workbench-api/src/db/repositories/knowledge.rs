use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::Serialize;
use serde_json::Value;

use crate::db::{Database, DbError};
use crate::domain::ids::{DemandId, FeedbackId, KnowledgeCandidateId, ProjectId, TaskId};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct KnowledgeCandidateRecord {
    pub id: KnowledgeCandidateId,
    pub project_id: ProjectId,
    pub demand_id: Option<DemandId>,
    pub task_id: Option<TaskId>,
    pub title: String,
    pub body: String,
    pub status: String,
    pub source_kind: String,
    pub usage_count: i64,
    pub metadata: Value,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KnowledgeFeedbackRecord {
    pub id: FeedbackId,
    pub knowledge_candidate_id: KnowledgeCandidateId,
    pub value: i64,
    pub note: Option<String>,
    pub created_at: String,
}

#[derive(Clone)]
pub struct KnowledgeReadRepository {
    db: Database,
}

impl KnowledgeReadRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn find_candidate(
        &self,
        candidate_id: &KnowledgeCandidateId,
    ) -> Result<Option<KnowledgeCandidateRecord>, DbError> {
        self.db
            .with_connection(|connection| find_candidate_in_connection(connection, candidate_id))
    }

    pub fn find_feedback(
        &self,
        candidate_id: &KnowledgeCandidateId,
    ) -> Result<Option<KnowledgeFeedbackRecord>, DbError> {
        self.db
            .with_connection(|connection| find_feedback_in_connection(connection, candidate_id))
    }
}

pub(crate) fn find_candidate_in_connection(
    connection: &Connection,
    candidate_id: &KnowledgeCandidateId,
) -> Result<Option<KnowledgeCandidateRecord>, DbError> {
    connection
        .query_row(
            "SELECT id, project_id, demand_id, task_id, title, body, status,
                    source_kind, usage_count, metadata_json, created_at
             FROM knowledge_candidates WHERE id = ?1",
            params![candidate_id.as_str()],
            |row| {
                let metadata = row.get::<_, String>(9)?;
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, i64>(8)?,
                    metadata,
                    row.get::<_, String>(10)?,
                ))
            },
        )
        .optional()?
        .map(
            |(
                id,
                project_id,
                demand_id,
                task_id,
                title,
                body,
                status,
                source_kind,
                usage_count,
                metadata,
                created_at,
            )| {
                Ok(KnowledgeCandidateRecord {
                    id: KnowledgeCandidateId::new(id),
                    project_id: ProjectId::new(project_id),
                    demand_id: demand_id.map(DemandId::new),
                    task_id: task_id.map(TaskId::new),
                    title,
                    body,
                    status,
                    source_kind,
                    usage_count,
                    metadata: serde_json::from_str(&metadata)?,
                    created_at,
                })
            },
        )
        .transpose()
}

pub(crate) fn find_feedback_in_connection(
    connection: &Connection,
    candidate_id: &KnowledgeCandidateId,
) -> Result<Option<KnowledgeFeedbackRecord>, DbError> {
    connection
        .query_row(
            "SELECT id, knowledge_candidate_id, value, note, created_at
             FROM feedback WHERE knowledge_candidate_id = ?1",
            params![candidate_id.as_str()],
            |row| {
                Ok(KnowledgeFeedbackRecord {
                    id: FeedbackId::new(row.get::<_, String>(0)?),
                    knowledge_candidate_id: KnowledgeCandidateId::new(row.get::<_, String>(1)?),
                    value: row.get(2)?,
                    note: row.get(3)?,
                    created_at: row.get(4)?,
                })
            },
        )
        .optional()
        .map_err(DbError::from)
}

pub(crate) fn insert_feedback_and_transition(
    transaction: &Transaction<'_>,
    feedback: &KnowledgeFeedbackRecord,
    expected_base_hash: &str,
    final_hash: &str,
) -> Result<(), DbError> {
    transaction.execute(
        "INSERT INTO feedback (id, knowledge_candidate_id, value, note, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            feedback.id.as_str(),
            feedback.knowledge_candidate_id.as_str(),
            feedback.value,
            feedback.note,
            feedback.created_at,
        ],
    )?;
    let next_status = if feedback.value == 1 {
        "trusted"
    } else {
        "rejected"
    };
    let changed = transaction.execute(
        "UPDATE knowledge_candidates
         SET status = ?1,
             metadata_json = json_set(
               metadata_json,
               '$.base_record_hash', ?2,
               '$.record_hash', ?3,
               '$.feedback_id', ?4
             )
         WHERE id = ?5 AND status = 'suggested' AND source_kind = 'acceptance'
           AND json_extract(metadata_json, '$.record_hash') = ?2",
        params![
            next_status,
            expected_base_hash,
            final_hash,
            feedback.id.as_str(),
            feedback.knowledge_candidate_id.as_str(),
        ],
    )?;
    if changed != 1 {
        return Err(DbError::ContextMismatch);
    }
    Ok(())
}
