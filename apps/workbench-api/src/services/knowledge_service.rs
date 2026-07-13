use std::path::PathBuf;

use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::ai_dev_fs::acceptance::sha256;
use crate::ai_dev_fs::file_transaction::{capture, install_temp, read, restore};
use crate::ai_dev_fs::knowledge::{
    append_feedback, render, KnowledgeFeedbackProjection, KnowledgeProjection,
};
use crate::db::repositories::{
    find_candidate_in_connection, find_feedback_in_connection, insert_feedback_and_transition,
    KnowledgeCandidateRecord, KnowledgeFeedbackRecord, KnowledgeReadRepository,
};
use crate::db::{Database, DbError};
use crate::domain::ids::{FeedbackId, KnowledgeCandidateId};

#[derive(Debug, Clone, Deserialize)]
pub struct KnowledgeFeedbackRequest {
    pub value: i64,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct KnowledgeFeedbackResult {
    pub candidate: KnowledgeCandidateRecord,
    pub feedback: KnowledgeFeedbackRecord,
}

#[derive(Clone)]
pub struct KnowledgeService {
    db: Database,
}

impl KnowledgeService {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn record_feedback(
        &self,
        candidate_id: &KnowledgeCandidateId,
        request: KnowledgeFeedbackRequest,
    ) -> Result<KnowledgeFeedbackResult, KnowledgeServiceError> {
        if !matches!(request.value, -1 | 1) {
            return Err(KnowledgeServiceError::Unprocessable(
                "feedback value must be 1 or -1".to_string(),
            ));
        }
        let note = request
            .note
            .as_deref()
            .map(str::trim)
            .filter(|note| !note.is_empty())
            .map(ToString::to_string);
        let candidate_id = candidate_id.clone();
        self.db
            .with_connection(|connection| {
                let candidate = find_candidate_in_connection(connection, &candidate_id)?
                    .ok_or(DbError::NotFound)?;
                if let Some(existing) = find_feedback_in_connection(connection, &candidate_id)? {
                    if existing.value != request.value || existing.note != note {
                        return Err(DbError::ContextMismatch);
                    }
                    validate_candidate_binding(connection, &candidate)?;
                    if !candidate_projection_integrity(connection, &candidate, Some(&existing))? {
                        return Err(DbError::ContextMismatch);
                    }
                    return Ok(());
                }
                validate_candidate_binding(connection, &candidate)?;
                if candidate.status != "suggested" {
                    return Err(DbError::ContextMismatch);
                }
                let (project_root, record_path, base_hash, base_bytes) =
                    candidate_projection_input(connection, &candidate)?;
                let absolute_path = project_root.join(&record_path);
                let snapshot = capture(&project_root, &absolute_path)?;
                let snapshot_bytes = snapshot.contents().ok_or(DbError::ContextMismatch)?;
                if snapshot_bytes != base_bytes {
                    return Err(DbError::ContextMismatch);
                }
                let feedback = KnowledgeFeedbackRecord {
                    id: FeedbackId::generate(),
                    knowledge_candidate_id: candidate_id.clone(),
                    value: request.value,
                    note: note.clone(),
                    created_at: connection
                        .query_row("SELECT CURRENT_TIMESTAMP", [], |row| row.get(0))?,
                };
                let final_bytes = append_feedback(
                    snapshot_bytes,
                    &KnowledgeFeedbackProjection {
                        feedback_id: feedback.id.as_str(),
                        candidate_id: candidate_id.as_str(),
                        value: feedback.value,
                        note: feedback.note.as_deref(),
                        created_at: &feedback.created_at,
                    },
                );
                let final_hash = sha256(&final_bytes);
                install_temp(&project_root, &absolute_path, &final_bytes)?;
                let persisted = (|| {
                    let transaction = connection.unchecked_transaction()?;
                    insert_feedback_and_transition(
                        &transaction,
                        &feedback,
                        &base_hash,
                        &final_hash,
                    )?;
                    transaction.commit()?;
                    Ok(())
                })();
                if let Err(error) = persisted {
                    restore(&project_root, &snapshot)?;
                    return Err(error);
                }
                let installed = read(&project_root, &absolute_path)?;
                if sha256(&installed) != final_hash {
                    return Err(DbError::ContextMismatch);
                }
                Ok(())
            })
            .map_err(|error| match error {
                DbError::NotFound => KnowledgeServiceError::NotFound,
                DbError::ContextMismatch => KnowledgeServiceError::Conflict(
                    "knowledge feedback conflicts with the immutable candidate state".to_string(),
                ),
                error => KnowledgeServiceError::Database(error),
            })?;
        let repository = KnowledgeReadRepository::new(self.db.clone());
        let candidate = repository
            .find_candidate(&candidate_id)?
            .ok_or(KnowledgeServiceError::NotFound)?;
        let feedback = repository
            .find_feedback(&candidate_id)?
            .ok_or(KnowledgeServiceError::NotFound)?;
        Ok(KnowledgeFeedbackResult {
            candidate,
            feedback,
        })
    }

    pub fn orphaned_acceptance_candidates(&self) -> Result<usize, KnowledgeServiceError> {
        Ok(self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT COUNT(*) FROM knowledge_candidates k
                     WHERE k.source_kind = 'acceptance'
                       AND NOT EXISTS (
                         SELECT 1 FROM acceptance_records a
                         WHERE a.knowledge_candidate_id = k.id AND a.decision = 'accepted'
                       )",
                    [],
                    |row| row.get::<_, usize>(0),
                )
                .map_err(DbError::from)
        })?)
    }
}

fn validate_candidate_binding(
    connection: &rusqlite::Connection,
    candidate: &KnowledgeCandidateRecord,
) -> Result<(), DbError> {
    let linked = connection.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM acceptance_records a
           WHERE a.knowledge_candidate_id = ?1 AND a.decision = 'accepted'
             AND a.project_id = ?2 AND a.demand_id = ?3 AND a.task_id = ?4
             AND a.run_id = json_extract(?5, '$.run_id')
             AND a.id = json_extract(?5, '$.acceptance_id')
         )",
        params![
            candidate.id.as_str(),
            candidate.project_id.as_str(),
            candidate.demand_id.as_ref().map(|id| id.as_str()),
            candidate.task_id.as_ref().map(|id| id.as_str()),
            candidate.metadata.to_string(),
        ],
        |row| row.get::<_, bool>(0),
    )?;
    if candidate.source_kind != "acceptance" || !linked {
        return Err(DbError::ContextMismatch);
    }
    Ok(())
}

fn candidate_projection_input(
    connection: &rusqlite::Connection,
    candidate: &KnowledgeCandidateRecord,
) -> Result<(PathBuf, String, String, Vec<u8>), DbError> {
    let project_root = connection.query_row(
        "SELECT root_path FROM projects WHERE id = ?1",
        params![candidate.project_id.as_str()],
        |row| row.get::<_, String>(0),
    )?;
    let project_root = PathBuf::from(project_root);
    let record_path = candidate
        .metadata
        .get("record_path")
        .and_then(serde_json::Value::as_str)
        .ok_or(DbError::ContextMismatch)?;
    let expected_path = format!(".ai-dev/knowledge/candidates/{}.md", candidate.id);
    if record_path != expected_path {
        return Err(DbError::ContextMismatch);
    }
    let expected_hash = candidate
        .metadata
        .get("record_hash")
        .and_then(serde_json::Value::as_str)
        .ok_or(DbError::ContextMismatch)?;
    let bytes = read(&project_root, &project_root.join(record_path))?;
    let rendered = render_candidate_base(candidate)?;
    if sha256(&bytes) != expected_hash || sha256(&rendered) != expected_hash || bytes != rendered {
        return Err(DbError::ContextMismatch);
    }
    Ok((
        project_root,
        record_path.to_string(),
        expected_hash.to_string(),
        bytes,
    ))
}

fn candidate_projection_integrity(
    connection: &rusqlite::Connection,
    candidate: &KnowledgeCandidateRecord,
    feedback: Option<&KnowledgeFeedbackRecord>,
) -> Result<bool, DbError> {
    let root = connection
        .query_row(
            "SELECT root_path FROM projects WHERE id = ?1",
            params![candidate.project_id.as_str()],
            |row| row.get::<_, String>(0),
        )
        .map(PathBuf::from)?;
    let path = candidate
        .metadata
        .get("record_path")
        .and_then(serde_json::Value::as_str)
        .ok_or(DbError::ContextMismatch)?;
    let expected_path = format!(".ai-dev/knowledge/candidates/{}.md", candidate.id);
    if path != expected_path {
        return Ok(false);
    }
    let base = render_candidate_base(candidate)?;
    let expected = if let Some(feedback) = feedback {
        if !matches!(feedback.value, -1 | 1) {
            return Ok(false);
        }
        let base_hash = candidate
            .metadata
            .get("base_record_hash")
            .and_then(serde_json::Value::as_str);
        if base_hash != Some(sha256(&base).as_str())
            || candidate
                .metadata
                .get("feedback_id")
                .and_then(serde_json::Value::as_str)
                != Some(feedback.id.as_str())
            || candidate.status
                != if feedback.value == 1 {
                    "trusted"
                } else {
                    "rejected"
                }
        {
            return Ok(false);
        }
        append_feedback(
            &base,
            &KnowledgeFeedbackProjection {
                feedback_id: feedback.id.as_str(),
                candidate_id: candidate.id.as_str(),
                value: feedback.value,
                note: feedback.note.as_deref(),
                created_at: &feedback.created_at,
            },
        )
    } else {
        if candidate.status != "suggested"
            || candidate.metadata.get("base_record_hash").is_some()
            || candidate.metadata.get("feedback_id").is_some()
        {
            return Ok(false);
        }
        base
    };
    let expected_hash = candidate
        .metadata
        .get("record_hash")
        .and_then(serde_json::Value::as_str)
        .ok_or(DbError::ContextMismatch)?;
    let actual = read(&root, &root.join(path))?;
    Ok(sha256(&expected) == expected_hash && actual == expected)
}

fn render_candidate_base(candidate: &KnowledgeCandidateRecord) -> Result<Vec<u8>, DbError> {
    Ok(render(&KnowledgeProjection {
        candidate_id: candidate.id.as_str(),
        acceptance_id: candidate
            .metadata
            .get("acceptance_id")
            .and_then(serde_json::Value::as_str)
            .ok_or(DbError::ContextMismatch)?,
        project_id: candidate.project_id.as_str(),
        demand_id: candidate
            .demand_id
            .as_ref()
            .map(|id| id.as_str())
            .ok_or(DbError::ContextMismatch)?,
        task_id: candidate
            .task_id
            .as_ref()
            .map(|id| id.as_str())
            .ok_or(DbError::ContextMismatch)?,
        run_id: candidate
            .metadata
            .get("run_id")
            .and_then(serde_json::Value::as_str)
            .ok_or(DbError::ContextMismatch)?,
        title: &candidate.title,
        body: &candidate.body,
        created_at: &candidate.created_at,
    }))
}

pub(crate) fn projection_integrity(
    db: &Database,
    candidate: &KnowledgeCandidateRecord,
    feedback: Option<&KnowledgeFeedbackRecord>,
) -> Result<bool, DbError> {
    db.with_connection(|connection| candidate_projection_integrity(connection, candidate, feedback))
}

#[derive(Debug, thiserror::Error)]
pub enum KnowledgeServiceError {
    #[error("knowledge candidate was not found")]
    NotFound,
    #[error("knowledge feedback request is invalid: {0}")]
    Unprocessable(String),
    #[error("knowledge feedback precondition failed: {0}")]
    Conflict(String),
    #[error(transparent)]
    Database(#[from] DbError),
}
