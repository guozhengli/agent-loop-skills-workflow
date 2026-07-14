use rusqlite::{params, OptionalExtension, Row};

use crate::db::{Database, DbError};
use crate::domain::acceptance::{AcceptanceDecision, AcceptanceRecord};
use crate::domain::ids::{
    AcceptanceId, DemandId, KnowledgeCandidateId, LoopContractId, PolicyAcknowledgementId,
    PolicyPresentationAcknowledgementId, ProjectId, RunId, SourceOfTruthSnapshotId, TaskId,
};
use crate::domain::policy::{PolicyPresentationReference, PolicyReference};

#[derive(Clone)]
pub struct AcceptanceReadRepository {
    db: Database,
}

impl AcceptanceReadRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn find_for_run(&self, run_id: &RunId) -> Result<Option<AcceptanceRecord>, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT id, project_id, demand_id, task_id, run_id,
                            policy_id, policy_version, policy_hash,
                            policy_acknowledgement_id, decision, reason,
                            source_snapshot_id, source_snapshot_hash, task_context_hash,
                            loop_contract_id, loop_contract_hash, evidence_manifest_hash,
                            change_summary_hash, reviewer_result_hash,
                            knowledge_candidate_id, record_path, record_hash, created_at,
                            presentation_locale, presentation_version, presentation_hash,
                            presentation_acknowledgement_id
                     FROM acceptance_records WHERE run_id = ?1",
                    params![run_id.as_str()],
                    acceptance_record_from_row,
                )
                .optional()
                .map_err(DbError::from)
        })
    }

    pub fn list_all(&self) -> Result<Vec<AcceptanceRecord>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, project_id, demand_id, task_id, run_id,
                        policy_id, policy_version, policy_hash,
                        policy_acknowledgement_id, decision, reason,
                        source_snapshot_id, source_snapshot_hash, task_context_hash,
                        loop_contract_id, loop_contract_hash, evidence_manifest_hash,
                        change_summary_hash, reviewer_result_hash,
                        knowledge_candidate_id, record_path, record_hash, created_at,
                        presentation_locale, presentation_version, presentation_hash,
                        presentation_acknowledgement_id
                 FROM acceptance_records ORDER BY created_at, rowid",
            )?;
            let records = statement
                .query_map([], acceptance_record_from_row)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(DbError::from)?;
            Ok(records)
        })
    }
}

fn acceptance_record_from_row(row: &Row<'_>) -> Result<AcceptanceRecord, rusqlite::Error> {
    let decision = match row.get::<_, String>(9)?.as_str() {
        "accepted" => AcceptanceDecision::Accepted,
        "change_requested" => AcceptanceDecision::ChangeRequested,
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    Ok(AcceptanceRecord {
        id: AcceptanceId::new(row.get::<_, String>(0)?),
        project_id: ProjectId::new(row.get::<_, String>(1)?),
        demand_id: DemandId::new(row.get::<_, String>(2)?),
        task_id: TaskId::new(row.get::<_, String>(3)?),
        run_id: RunId::new(row.get::<_, String>(4)?),
        policy: PolicyReference {
            policy_id: row.get(5)?,
            version: row.get(6)?,
            content_hash: row.get(7)?,
        },
        policy_acknowledgement_id: PolicyAcknowledgementId::new(row.get::<_, String>(8)?),
        presentation: match (
            row.get::<_, Option<String>>(23)?,
            row.get::<_, Option<String>>(24)?,
            row.get::<_, Option<String>>(25)?,
        ) {
            (Some(locale), Some(presentation_version), Some(presentation_hash)) => {
                Some(PolicyPresentationReference {
                    policy_id: row.get(5)?,
                    policy_version: row.get(6)?,
                    policy_hash: row.get(7)?,
                    locale,
                    presentation_version,
                    presentation_hash,
                })
            }
            _ => None,
        },
        presentation_acknowledgement_id: row
            .get::<_, Option<String>>(26)?
            .map(PolicyPresentationAcknowledgementId::new),
        decision,
        reason: row.get(10)?,
        source_snapshot_id: SourceOfTruthSnapshotId::new(row.get::<_, String>(11)?),
        source_snapshot_hash: row.get(12)?,
        task_context_hash: row.get(13)?,
        loop_contract_id: LoopContractId::new(row.get::<_, String>(14)?),
        loop_contract_hash: row.get(15)?,
        evidence_manifest_hash: row.get(16)?,
        change_summary_hash: row.get(17)?,
        reviewer_result_hash: row.get(18)?,
        knowledge_candidate_id: row
            .get::<_, Option<String>>(19)?
            .map(KnowledgeCandidateId::new),
        record_path: row.get(20)?,
        record_hash: row.get(21)?,
        created_at: row.get(22)?,
    })
}
