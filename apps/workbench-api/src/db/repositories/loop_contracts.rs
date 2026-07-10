use rusqlite::params;

use crate::db::{Database, DbError};
use crate::domain::ids::{DemandId, LoopContractId, ProjectId, SourceOfTruthSnapshotId, TaskId};
use crate::domain::loop_contract::{LoopContract, LoopContractStatus, NewLoopContract};

use super::text;

#[derive(Clone)]
pub struct LoopContractRepository {
    db: Database,
}

impl LoopContractRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn create_draft(&self, draft: NewLoopContract) -> Result<LoopContract, DbError> {
        self.db
            .with_connection(|connection| insert_draft(connection, draft))
    }

    pub fn set_status(
        &self,
        contract_id: &LoopContractId,
        status: LoopContractStatus,
    ) -> Result<(), DbError> {
        if status == LoopContractStatus::Confirmed {
            return self.confirm(contract_id);
        }

        let status_text = match status {
            LoopContractStatus::Draft => "draft",
            LoopContractStatus::Confirmed => unreachable!(),
            LoopContractStatus::Rejected => "rejected",
            LoopContractStatus::Superseded => "superseded",
        };

        self.db.with_connection(|connection| {
            connection.execute(
                "UPDATE loop_contracts
                 SET status = ?1,
                     confirmed_at = CASE WHEN ?1 = 'confirmed' THEN CURRENT_TIMESTAMP ELSE confirmed_at END
                 WHERE id = ?2",
                params![status_text, contract_id.as_str()],
            )?;
            Ok(())
        })
    }

    pub fn confirm(&self, contract_id: &LoopContractId) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let exists = transaction.query_row(
                "SELECT EXISTS(SELECT 1 FROM loop_contracts WHERE id = ?1)",
                params![contract_id.as_str()],
                |row| row.get::<_, bool>(0),
            )?;
            if !exists {
                return Err(DbError::NotFound);
            }

            let discovery_is_complete = transaction.query_row(
                "SELECT CASE
                   WHEN t.delivery_plan_id IS NULL THEN 1
                   ELSE EXISTS(
                     SELECT 1 FROM delivery_plans p
                     JOIN discovery_sessions ds ON ds.id = p.session_id
                     WHERE p.id = t.delivery_plan_id AND ds.status = 'completed'
                   )
                 END
                 FROM loop_contracts c
                 JOIN internal_tasks t ON t.id = c.task_id
                 WHERE c.id = ?1",
                params![contract_id.as_str()],
                |row| row.get::<_, bool>(0),
            )?;
            if !discovery_is_complete {
                return Err(DbError::DiscoveryGateNotSatisfied);
            }

            let contract_is_ready = transaction.query_row(
                "SELECT goal <> ''
                        AND json_array_length(inputs_json) > 0
                        AND json_array_length(allowed_actions_json) > 0
                        AND json_array_length(forbidden_actions_json) > 0
                        AND json_array_length(success_criteria_json) > 0
                        AND json_array_length(stop_conditions_json) > 0
                        AND json_array_length(violation_conditions_json) > 0
                        AND json_type(retry_policy_json) = 'object'
                        AND retry_policy_json <> '{}'
                        AND json_array_length(human_decision_points_json) > 0
                        AND json_array_length(evidence_required_json) > 0
                        AND json_array_length(downstream_effects_json) > 0
                        AND json_extract(decision_boundary_json, '$.allows_execution') = 1
                        AND json_array_length(decision_boundary_json, '$.autonomous_decisions') > 0
                        AND json_array_length(decision_boundary_json, '$.requires_human') > 0
                        AND json_array_length(decision_boundary_json, '$.forbidden_actions') > 0
                        AND max_attempts > 0
                        AND max_wall_clock_seconds > 0
                        AND no_progress_attempts > 0
                        AND command_timeout_seconds > 0
                        AND max_output_bytes > 0
                        AND max_agent_turns > 0
                 FROM loop_contracts WHERE id = ?1",
                params![contract_id.as_str()],
                |row| row.get::<_, bool>(0),
            )?;
            if !contract_is_ready {
                return Err(DbError::ContractNotReady);
            }

            let binding_is_current = transaction.query_row(
                "SELECT EXISTS(
                   SELECT 1
                   FROM loop_contracts c
                   JOIN internal_tasks t ON t.id = c.task_id
                   JOIN source_of_truth_snapshots s ON s.id = c.source_snapshot_id
                   WHERE c.id = ?1
                     AND t.project_id = c.project_id
                     AND t.demand_id = c.demand_id
                     AND t.source_snapshot_id = c.source_snapshot_id
                     AND t.task_context_hash = c.task_context_hash
                     AND s.demand_id = c.demand_id
                     AND s.status = 'current'
                     AND s.content_hash = c.source_snapshot_hash
                 )",
                params![contract_id.as_str()],
                |row| row.get::<_, bool>(0),
            )?;
            if !binding_is_current {
                return Err(DbError::StaleContractBinding);
            }

            transaction.execute(
                "UPDATE loop_contracts
                 SET status = 'confirmed', confirmed_at = CURRENT_TIMESTAMP
                 WHERE id = ?1",
                params![contract_id.as_str()],
            )?;
            transaction.commit()?;
            Ok(())
        })
    }

    pub fn find(&self, contract_id: &LoopContractId) -> Result<Option<LoopContract>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, project_id, demand_id, task_id, source_snapshot_id,
                        source_snapshot_hash, task_context_hash, status, goal
                 FROM loop_contracts WHERE id = ?1",
            )?;
            let mut rows = statement.query(params![contract_id.as_str()])?;

            rows.next()?
                .map(|row| {
                    Ok(LoopContract {
                        id: LoopContractId::new(text(row, "id")?),
                        project_id: ProjectId::new(text(row, "project_id")?),
                        demand_id: DemandId::new(text(row, "demand_id")?),
                        task_id: TaskId::new(text(row, "task_id")?),
                        source_snapshot_id: SourceOfTruthSnapshotId::new(text(
                            row,
                            "source_snapshot_id",
                        )?),
                        source_snapshot_hash: text(row, "source_snapshot_hash")?,
                        task_context_hash: text(row, "task_context_hash")?,
                        status: parse_status(&text(row, "status")?),
                        goal: text(row, "goal")?,
                    })
                })
                .transpose()
        })
    }
}

pub(super) fn insert_draft(
    connection: &rusqlite::Connection,
    draft: NewLoopContract,
) -> Result<LoopContract, DbError> {
    let contract = LoopContract {
        id: LoopContractId::generate(),
        project_id: draft.project_id,
        demand_id: draft.demand_id,
        task_id: draft.task_id,
        source_snapshot_id: draft.source_snapshot_id,
        source_snapshot_hash: draft.source_snapshot_hash,
        task_context_hash: draft.task_context_hash,
        status: LoopContractStatus::Draft,
        goal: draft.goal,
    };

    connection.execute(
        "INSERT INTO loop_contracts
         (id, project_id, demand_id, task_id, source_snapshot_id,
          source_snapshot_hash, task_context_hash, version, status, loop_type, goal,
          inputs_json, allowed_actions_json, forbidden_actions_json,
          success_criteria_json, stop_conditions_json, violation_conditions_json,
          retry_policy_json, human_decision_points_json, evidence_required_json,
          downstream_effects_json, decision_boundary_json, max_attempts,
          max_wall_clock_seconds, no_progress_attempts, command_timeout_seconds,
          max_output_bytes, max_agent_turns)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, 'draft', ?8, ?9, ?10,
                 ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21,
                 ?22, ?23, ?24, ?25, ?26)",
        params![
            contract.id.as_str(),
            contract.project_id.as_str(),
            contract.demand_id.as_str(),
            contract.task_id.as_str(),
            contract.source_snapshot_id.as_str(),
            contract.source_snapshot_hash,
            contract.task_context_hash,
            draft.loop_type,
            contract.goal,
            serde_json::to_string(&draft.inputs)?,
            serde_json::to_string(&draft.allowed_actions)?,
            serde_json::to_string(&draft.forbidden_actions)?,
            serde_json::to_string(&draft.success_criteria)?,
            serde_json::to_string(&draft.stop_conditions)?,
            serde_json::to_string(&draft.violation_conditions)?,
            serde_json::to_string(&draft.retry_policy)?,
            serde_json::to_string(&draft.human_decision_points)?,
            serde_json::to_string(&draft.evidence_required)?,
            serde_json::to_string(&draft.downstream_effects)?,
            serde_json::to_string(&draft.decision_boundary)?,
            draft.budgets.max_attempts,
            draft.budgets.max_wall_clock_seconds,
            draft.budgets.no_progress_attempts,
            draft.budgets.command_timeout_seconds,
            draft.budgets.max_output_bytes,
            draft.budgets.max_agent_turns
        ],
    )?;
    Ok(contract)
}

fn parse_status(status: &str) -> LoopContractStatus {
    match status {
        "confirmed" => LoopContractStatus::Confirmed,
        "rejected" => LoopContractStatus::Rejected,
        "superseded" => LoopContractStatus::Superseded,
        _ => LoopContractStatus::Draft,
    }
}
