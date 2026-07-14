use rusqlite::{params, OptionalExtension};

use crate::db::{Database, DbError};
use crate::domain::change_intake::ReplacementAuthority;
use crate::domain::ids::{
    ChangeIntakeSessionId, DemandId, LoopContractId, ProjectId, SourceOfTruthSnapshotId, TaskId,
};
use crate::domain::loop_contract::{
    DecisionBoundary, ExecutionBudgets, LoopContract, LoopContractReview, LoopContractStatus,
    NewLoopContract, TaskLoopContractTerms,
};
use crate::verification::runner::VerificationCommand;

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
        self.confirm_with_replacement_authority(contract_id, None)
    }

    pub(crate) fn confirm_with_replacement_authority(
        &self,
        contract_id: &LoopContractId,
        expected_replacement: Option<&ReplacementAuthority>,
    ) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let contract_state = transaction
                .query_row(
                    "SELECT c.status, c.task_id, t.status, t.loop_contract_id
                     FROM loop_contracts c
                     JOIN internal_tasks t ON t.id = c.task_id
                     WHERE c.id = ?1",
                    params![contract_id.as_str()],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, Option<String>>(3)?,
                        ))
                    },
                )
                .optional()?;
            let Some((status, task_id, task_status, assigned_contract_id)) = contract_state else {
                return Err(DbError::NotFound);
            };
            if assigned_contract_id.as_deref() != Some(contract_id.as_str()) {
                return Err(DbError::ContractNotReady);
            }
            if status == "confirmed" && task_status != "not_started" {
                transaction.commit()?;
                return Ok(());
            }
            if !matches!(status.as_str(), "draft" | "confirmed") || task_status != "not_started" {
                return Err(DbError::ContractNotReady);
            }

            let controlled_origin_is_complete = transaction.query_row(
                "SELECT CASE
                   WHEN t.delivery_plan_id IS NULL THEN 1
                   ELSE EXISTS(
                     SELECT 1 FROM delivery_plans p
                     JOIN discovery_sessions ds ON ds.id = p.session_id
                     WHERE p.id = t.delivery_plan_id AND ds.status = 'completed'
                   )
                   OR EXISTS(
                     SELECT 1 FROM delivery_plans p
                     JOIN change_intake_sessions intake ON intake.id = p.origin_change_intake_id
                     JOIN change_intake_records record ON record.session_id = intake.id
                     WHERE p.id = t.delivery_plan_id
                       AND p.origin_kind = 'change_intake_replacement'
                       AND intake.status = 'completed'
                       AND record.selected_route = 'implementation_correction'
                   )
                 END
                 FROM loop_contracts c
                 JOIN internal_tasks t ON t.id = c.task_id
                 WHERE c.id = ?1",
                params![contract_id.as_str()],
                |row| row.get::<_, bool>(0),
            )?;
            if !controlled_origin_is_complete {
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
                        AND json_array_length(verification_commands_json) > 0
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
            let verification_json = transaction.query_row(
                "SELECT verification_commands_json FROM loop_contracts WHERE id = ?1",
                params![contract_id.as_str()],
                |row| row.get::<_, String>(0),
            )?;
            let verification_commands: Vec<String> = serde_json::from_str(&verification_json)?;
            if verification_commands
                .iter()
                .any(|command| !VerificationCommand::is_registered(command))
            {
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

            let replacement_state = transaction
                .query_row(
                    "SELECT c.replaces_contract_id, c.origin_change_intake_id,
                            t.replaces_task_id, t.demand_id
                     FROM loop_contracts c
                     JOIN internal_tasks t ON t.id = c.task_id
                     WHERE c.id = ?1 AND c.origin_change_intake_id IS NOT NULL",
                    params![contract_id.as_str()],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                        ))
                    },
                )
                .optional()?;
            if let Some((old_contract_id, intake_id, old_task_id, demand_id)) = replacement_state {
                let expected_replacement = expected_replacement.ok_or(DbError::ContractNotReady)?;
                if expected_replacement.contract.id != contract_id.as_str()
                    || expected_replacement.contract.replaces_contract_id != old_contract_id
                    || expected_replacement.plan.origin_change_intake_id != intake_id
                    || expected_replacement.task.replaces_task_id != old_task_id
                    || expected_replacement.plan.demand_id != demand_id
                    || !super::change_intake::replacement_authority_matches_in_connection(
                        &transaction,
                        Some(expected_replacement),
                        false,
                    )?
                {
                    return Err(DbError::ContractNotReady);
                }
                if status == "confirmed" && task_status != "not_started" {
                    transaction.commit()?;
                    return Ok(());
                }
                let authority_valid = transaction.query_row(
                    "SELECT EXISTS(
                       SELECT 1 FROM change_intake_records record
                       JOIN change_intake_sessions intake ON intake.id = record.session_id
                       JOIN delivery_plans plan ON plan.origin_change_intake_id = intake.id
                       JOIN internal_tasks new_task ON new_task.delivery_plan_id = plan.id
                       JOIN loop_contracts new_contract ON new_contract.id = new_task.loop_contract_id
                       JOIN internal_tasks old_task ON old_task.id = new_task.replaces_task_id
                       JOIN loop_contracts old_contract ON old_contract.id = new_contract.replaces_contract_id
                       JOIN demands demand ON demand.id = new_task.demand_id
                       JOIN source_of_truth_snapshots snapshot ON snapshot.id = new_task.source_snapshot_id
                       WHERE intake.id = ?1 AND intake.status = 'completed'
                         AND record.selected_route = 'implementation_correction'
                         AND json_extract(record.output_refs_json, '$.replacement_delivery_plan_id') = plan.id
                         AND json_extract(record.output_refs_json, '$.replacement_story_id') = new_task.story_id
                         AND json_extract(record.output_refs_json, '$.replacement_task_id') = new_task.id
                         AND json_extract(record.output_refs_json, '$.replacement_contract_id') = new_contract.id
                         AND new_contract.id = ?2 AND new_contract.status = 'draft'
                         AND new_task.status = 'not_started' AND old_task.id = ?3
                         AND old_task.status = 'change_requested'
                         AND old_contract.id = ?4 AND old_contract.status = 'confirmed'
                         AND demand.id = ?5 AND demand.status = 'change_requested'
                         AND snapshot.status = 'current'
                     )",
                    params![
                        intake_id,
                        contract_id.as_str(),
                        old_task_id,
                        old_contract_id,
                        demand_id,
                    ],
                    |row| row.get::<_, bool>(0),
                )?;
                if !authority_valid {
                    return Err(DbError::ContractNotReady);
                }
                let superseded = transaction.execute(
                    "UPDATE loop_contracts SET status = 'superseded'
                     WHERE id = ?1 AND status = 'confirmed'",
                    params![old_contract_id],
                )?;
                let confirmed = transaction.execute(
                    "UPDATE loop_contracts
                     SET status = 'confirmed', confirmed_at = CURRENT_TIMESTAMP
                     WHERE id = ?1 AND status = 'draft'",
                    params![contract_id.as_str()],
                )?;
                let promoted = transaction.execute(
                    "UPDATE internal_tasks SET status = 'ready', updated_at = CURRENT_TIMESTAMP
                     WHERE id = ?1 AND loop_contract_id = ?2 AND status = 'not_started'",
                    params![task_id, contract_id.as_str()],
                )?;
                let demand_changed = transaction.execute(
                    "UPDATE demands SET status = 'planned', updated_at = CURRENT_TIMESTAMP
                     WHERE id = ?1 AND status = 'change_requested'",
                    params![demand_id],
                )?;
                if superseded != 1 || confirmed != 1 || promoted != 1 || demand_changed != 1 {
                    return Err(DbError::ContractNotReady);
                }
                transaction.commit()?;
                return Ok(());
            }
            if expected_replacement.is_some() {
                return Err(DbError::ContractNotReady);
            }

            if status == "draft" {
                let confirmed = transaction.execute(
                    "UPDATE loop_contracts
                     SET status = 'confirmed', confirmed_at = CURRENT_TIMESTAMP
                     WHERE id = ?1 AND status = 'draft'",
                    params![contract_id.as_str()],
                )?;
                if confirmed != 1 {
                    return Err(DbError::ContractNotReady);
                }
            }
            let promoted = transaction.execute(
                "UPDATE internal_tasks
                 SET status = 'ready', updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?1
                   AND loop_contract_id = ?2
                   AND status = 'not_started'",
                params![task_id, contract_id.as_str()],
            )?;
            if promoted != 1 {
                return Err(DbError::ContractNotReady);
            }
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

    pub fn review(
        &self,
        contract_id: &LoopContractId,
    ) -> Result<Option<LoopContractReview>, DbError> {
        self.list_reviews("c.id = ?1", contract_id.as_str())
            .map(|reviews| reviews.into_iter().next())
    }

    pub fn list_reviews_for_demand(
        &self,
        demand_id: &DemandId,
    ) -> Result<Vec<LoopContractReview>, DbError> {
        self.list_reviews("c.demand_id = ?1", demand_id.as_str())
    }

    pub fn is_generated_by_completed_discovery(
        &self,
        contract_id: &LoopContractId,
    ) -> Result<bool, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT COALESCE(t.delivery_plan_id IS NOT NULL
                            AND p.status = 'contracts_generated'
                            AND ds.status = 'completed', 0)
                     FROM loop_contracts c
                     JOIN internal_tasks t ON t.id = c.task_id
                     LEFT JOIN delivery_plans p ON p.id = t.delivery_plan_id
                     LEFT JOIN discovery_sessions ds ON ds.id = p.session_id
                     WHERE c.id = ?1",
                    params![contract_id.as_str()],
                    |row| row.get::<_, bool>(0),
                )
                .optional()
                .map(|value| value.unwrap_or(false))
                .map_err(DbError::from)
        })
    }

    pub fn replacement_change_intake_id(
        &self,
        contract_id: &LoopContractId,
    ) -> Result<Option<ChangeIntakeSessionId>, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(
                    "SELECT origin_change_intake_id FROM loop_contracts
                     WHERE id = ?1 AND origin_change_intake_id IS NOT NULL",
                    params![contract_id.as_str()],
                    |row| row.get::<_, String>(0).map(ChangeIntakeSessionId::new),
                )
                .optional()
                .map_err(DbError::from)
        })
    }

    pub fn set_verification_commands(
        &self,
        contract_id: &LoopContractId,
        commands: &[String],
    ) -> Result<(), DbError> {
        self.db.with_connection(|connection| {
            let changed = connection.execute(
                "UPDATE loop_contracts SET verification_commands_json = ?1
                 WHERE id = ?2 AND status = 'draft'",
                params![serde_json::to_string(commands)?, contract_id.as_str()],
            )?;
            if changed == 0 {
                return Err(DbError::ContractNotReady);
            }
            Ok(())
        })
    }

    fn list_reviews(
        &self,
        predicate: &str,
        value: &str,
    ) -> Result<Vec<LoopContractReview>, DbError> {
        self.db.with_connection(|connection| {
            let sql = format!(
                "SELECT c.id, c.task_id, t.title, t.body, c.status,
                        c.source_snapshot_id, c.source_snapshot_hash,
                        c.task_context_hash, c.loop_type, c.goal, c.inputs_json,
                        c.allowed_actions_json, c.forbidden_actions_json,
                        c.success_criteria_json, c.stop_conditions_json,
                        c.violation_conditions_json, c.retry_policy_json,
                        c.human_decision_points_json, c.verification_commands_json,
                        c.evidence_required_json,
                        c.downstream_effects_json, c.decision_boundary_json,
                        c.max_attempts, c.max_wall_clock_seconds,
                        c.no_progress_attempts, c.command_timeout_seconds,
                        c.max_output_bytes, c.max_agent_turns,
                        COALESCE(c.status = 'confirmed'
                          AND t.loop_contract_id = c.id
                          AND t.project_id = c.project_id
                          AND t.demand_id = c.demand_id
                          AND t.source_snapshot_id = c.source_snapshot_id
                          AND t.task_context_hash = c.task_context_hash
                          AND s.status = 'current'
                          AND s.demand_id = c.demand_id
                          AND json_array_length(c.verification_commands_json) > 0
                          AND s.content_hash = c.source_snapshot_hash, 0)
                 FROM loop_contracts c
                 JOIN internal_tasks t ON t.id = c.task_id
                 JOIN source_of_truth_snapshots s ON s.id = c.source_snapshot_id
                 WHERE {predicate}
                 ORDER BY t.created_at, t.rowid"
            );
            let mut statement = connection.prepare(&sql)?;
            let rows = statement.query_map(params![value], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, String>(10)?,
                    row.get::<_, String>(11)?,
                    row.get::<_, String>(12)?,
                    row.get::<_, String>(13)?,
                    row.get::<_, String>(14)?,
                    row.get::<_, String>(15)?,
                    row.get::<_, String>(16)?,
                    row.get::<_, String>(17)?,
                    row.get::<_, String>(18)?,
                    row.get::<_, String>(19)?,
                    row.get::<_, String>(20)?,
                    row.get::<_, String>(21)?,
                    row.get::<_, i64>(22)?,
                    row.get::<_, i64>(23)?,
                    row.get::<_, i64>(24)?,
                    row.get::<_, i64>(25)?,
                    row.get::<_, i64>(26)?,
                    row.get::<_, i64>(27)?,
                    row.get::<_, bool>(28)?,
                ))
            })?;
            rows.map(|row| {
                let (
                    contract_id,
                    task_id,
                    task_title,
                    task_body,
                    status,
                    source_snapshot_id,
                    source_snapshot_hash,
                    task_context_hash,
                    loop_type,
                    goal,
                    inputs_json,
                    allowed_json,
                    forbidden_json,
                    success_json,
                    stop_json,
                    violation_json,
                    retry_json,
                    human_json,
                    verification_json,
                    evidence_json,
                    downstream_json,
                    boundary_json,
                    max_attempts,
                    max_wall_clock_seconds,
                    no_progress_attempts,
                    command_timeout_seconds,
                    max_output_bytes,
                    max_agent_turns,
                    execution_authorized,
                ) = row?;
                let verification_commands: Vec<String> = serde_json::from_str(&verification_json)?;
                Ok(LoopContractReview {
                    id: LoopContractId::new(contract_id),
                    task_id: TaskId::new(task_id),
                    task_title,
                    task_body,
                    status: parse_status(&status),
                    source_snapshot_id: SourceOfTruthSnapshotId::new(source_snapshot_id),
                    source_snapshot_hash,
                    task_context_hash,
                    terms: TaskLoopContractTerms {
                        loop_type,
                        goal,
                        inputs: serde_json::from_str(&inputs_json)?,
                        allowed_actions: serde_json::from_str(&allowed_json)?,
                        forbidden_actions: serde_json::from_str(&forbidden_json)?,
                        success_criteria: serde_json::from_str(&success_json)?,
                        stop_conditions: serde_json::from_str(&stop_json)?,
                        violation_conditions: serde_json::from_str(&violation_json)?,
                        retry_policy: serde_json::from_str(&retry_json)?,
                        human_decision_points: serde_json::from_str(&human_json)?,
                        verification_commands: verification_commands.clone(),
                        evidence_required: serde_json::from_str(&evidence_json)?,
                        downstream_effects: serde_json::from_str(&downstream_json)?,
                        decision_boundary: serde_json::from_str::<DecisionBoundary>(
                            &boundary_json,
                        )?,
                        budgets: ExecutionBudgets {
                            max_attempts,
                            max_wall_clock_seconds,
                            no_progress_attempts,
                            command_timeout_seconds,
                            max_output_bytes,
                            max_agent_turns,
                        },
                    },
                    execution_authorized: execution_authorized
                        && verification_commands
                            .iter()
                            .all(|command| VerificationCommand::is_registered(command)),
                })
            })
            .collect()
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
          retry_policy_json, human_decision_points_json, verification_commands_json,
          evidence_required_json,
          downstream_effects_json, decision_boundary_json, max_attempts,
          max_wall_clock_seconds, no_progress_attempts, command_timeout_seconds,
          max_output_bytes, max_agent_turns)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, 'draft', ?8, ?9, ?10,
                 ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21,
                 ?22, ?23, ?24, ?25, ?26, ?27)",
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
            serde_json::to_string(&draft.verification_commands)?,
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
