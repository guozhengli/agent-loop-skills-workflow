use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::db::{Database, DbError};
use crate::domain::discovery::{
    DeliveryPlan, DiscoverySession, ExecutionArtifactBundle, NewDeliveryPlan,
};
use crate::domain::ids::{
    DeliveryPlanId, DemandId, LoopContractId, ProjectId, SourceOfTruthSnapshotId, StoryId, TaskId,
};
use crate::domain::loop_contract::{
    DecisionBoundary, ExecutionBudgets, NewLoopContract, TaskLoopContractTerms,
};
use crate::domain::source_of_truth::SourceOfTruthSnapshot;

use super::loop_contracts::insert_draft;

#[derive(Clone)]
pub struct DeliveryPlanRepository {
    db: Database,
}

impl DeliveryPlanRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn create(
        &self,
        session: &DiscoverySession,
        snapshot: &SourceOfTruthSnapshot,
        draft: &NewDeliveryPlan,
    ) -> Result<DeliveryPlan, DbError> {
        let plan_id = DeliveryPlanId::generate();

        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            transaction.execute(
                "INSERT INTO delivery_plans
                 (id, session_id, demand_id, source_snapshot_id, content_hash, status)
                 VALUES (?1, ?2, ?3, ?4, '', 'draft')",
                params![
                    plan_id.as_str(),
                    session.id.as_str(),
                    session.demand_id.as_str(),
                    snapshot.id.as_str()
                ],
            )?;

            for (story_index, story) in draft.stories.iter().enumerate() {
                let story_id = StoryId::generate();
                let acceptance_json = serde_json::to_string(&story.acceptance_criteria)?;
                transaction.execute(
                    "INSERT INTO user_stories
                     (id, demand_id, delivery_plan_id, source_snapshot_id, title, body,
                      status, acceptance_criteria_json, sort_order)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'draft', ?7, ?8)",
                    params![
                        story_id.as_str(),
                        session.demand_id.as_str(),
                        plan_id.as_str(),
                        snapshot.id.as_str(),
                        story.title,
                        story.body,
                        acceptance_json,
                        story_index as i64
                    ],
                )?;

                for (task_index, task) in story.tasks.iter().enumerate() {
                    let task_id = TaskId::generate();
                    let context_hash = task_context_hash(
                        snapshot,
                        &story.acceptance_criteria,
                        &task.title,
                        &task.body,
                    )?;
                    transaction.execute(
                        "INSERT INTO internal_tasks
                         (id, story_id, demand_id, project_id, delivery_plan_id,
                          source_snapshot_id, title, body, status, task_context_hash,
                          planned_contract_goal, sort_order)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'not_started',
                                 ?9, ?10, ?11)",
                        params![
                            task_id.as_str(),
                            story_id.as_str(),
                            session.demand_id.as_str(),
                            session.project_id.as_str(),
                            plan_id.as_str(),
                            snapshot.id.as_str(),
                            task.title,
                            task.body,
                            context_hash,
                            task.contract_goal,
                            task_index as i64
                        ],
                    )?;
                }
            }

            let content_hash = recompute_hash(&transaction, &plan_id)?;
            transaction.execute(
                "UPDATE delivery_plans SET content_hash = ?1 WHERE id = ?2",
                params![content_hash, plan_id.as_str()],
            )?;
            transaction.commit()?;
            Ok(())
        })?;

        self.find_for_session(&session.id)?.ok_or(DbError::NotFound)
    }

    pub fn generate_contracts(
        &self,
        session: &DiscoverySession,
        confirmed_plan_hash: &str,
        verification_commands: &[String],
    ) -> Result<DeliveryPlan, DbError> {
        self.db.with_connection(|connection| {
            let transaction = connection.unchecked_transaction()?;
            let plan = load_plan_binding(&transaction, &session.id)?.ok_or(DbError::NotFound)?;
            let recomputed = recompute_hash(&transaction, &plan.id)?;
            if plan.content_hash != confirmed_plan_hash || recomputed != confirmed_plan_hash {
                return Err(DbError::DiscoveryGateNotSatisfied);
            }

            let existing_contracts = count_for_plan(
                &transaction,
                &plan.id,
                "SELECT COUNT(*) FROM loop_contracts c
                 JOIN internal_tasks t ON t.id = c.task_id
                 WHERE t.delivery_plan_id = ?1",
            )?;
            let task_count = count_for_plan(
                &transaction,
                &plan.id,
                "SELECT COUNT(*) FROM internal_tasks WHERE delivery_plan_id = ?1",
            )?;
            if task_count == 0 || (existing_contracts != 0 && existing_contracts != task_count) {
                return Err(DbError::DiscoveryGateNotSatisfied);
            }

            if existing_contracts == 0 {
                let tasks = load_planned_tasks(&transaction, &plan.id)?;
                for task in tasks {
                    let mut terms = TaskLoopContractTerms::for_task(
                        &task.contract_goal,
                        &task.acceptance_criteria,
                    );
                    terms.verification_commands = verification_commands.to_vec();
                    let contract = insert_draft(
                        &transaction,
                        NewLoopContract {
                            project_id: task.project_id,
                            demand_id: task.demand_id,
                            task_id: task.task_id.clone(),
                            source_snapshot_id: plan.source_snapshot_id.clone(),
                            source_snapshot_hash: plan.source_snapshot_hash.clone(),
                            task_context_hash: task.task_context_hash,
                            loop_type: terms.loop_type,
                            goal: terms.goal,
                            inputs: terms.inputs,
                            allowed_actions: terms.allowed_actions,
                            forbidden_actions: terms.forbidden_actions,
                            success_criteria: terms.success_criteria,
                            stop_conditions: terms.stop_conditions,
                            violation_conditions: terms.violation_conditions,
                            retry_policy: terms.retry_policy,
                            human_decision_points: terms.human_decision_points,
                            verification_commands: terms.verification_commands,
                            evidence_required: terms.evidence_required,
                            downstream_effects: terms.downstream_effects,
                            decision_boundary: terms.decision_boundary,
                            budgets: terms.budgets,
                        },
                    )?;
                    transaction.execute(
                        "UPDATE internal_tasks SET loop_contract_id = ?1 WHERE id = ?2",
                        params![contract.id.as_str(), task.task_id.as_str()],
                    )?;
                }
                transaction.execute(
                    "UPDATE delivery_plans SET status = 'contracts_generated' WHERE id = ?1",
                    params![plan.id.as_str()],
                )?;
            }
            transaction.commit()?;
            Ok(())
        })?;

        self.find_for_session(&session.id)?.ok_or(DbError::NotFound)
    }

    pub fn find_for_session(
        &self,
        session_id: &crate::domain::ids::DiscoverySessionId,
    ) -> Result<Option<DeliveryPlan>, DbError> {
        self.db.with_connection(|connection| {
            let plan = load_plan_binding(connection, session_id)?;
            let Some(plan) = plan else {
                return Ok(None);
            };
            let task_ids = query_ids(
                connection,
                "SELECT id FROM internal_tasks
                 WHERE delivery_plan_id = ?1 ORDER BY sort_order, id",
                plan.id.as_str(),
                TaskId::new,
            )?;
            let contract_ids = query_ids(
                connection,
                "SELECT c.id FROM loop_contracts c
                 JOIN internal_tasks t ON t.id = c.task_id
                 WHERE t.delivery_plan_id = ?1 ORDER BY t.sort_order, c.id",
                plan.id.as_str(),
                LoopContractId::new,
            )?;
            Ok(Some(DeliveryPlan {
                id: plan.id,
                session_id: session_id.clone(),
                source_snapshot_id: plan.source_snapshot_id,
                content_hash: plan.content_hash,
                task_ids,
                contract_ids,
            }))
        })
    }

    pub fn binding_is_current(
        &self,
        session_id: &crate::domain::ids::DiscoverySessionId,
        confirmed_hash: &str,
    ) -> Result<bool, DbError> {
        self.db.with_connection(|connection| {
            let Some(plan) = load_plan_binding(connection, session_id)? else {
                return Ok(false);
            };
            if plan.content_hash != confirmed_hash
                || recompute_hash(connection, &plan.id)? != confirmed_hash
            {
                return Ok(false);
            }
            connection
                .query_row(
                    "SELECT s.status = 'current'
                            AND s.discovery_session_id = p.session_id
                            AND EXISTS(
                              SELECT 1 FROM internal_tasks t
                              WHERE t.delivery_plan_id = p.id
                            )
                            AND NOT EXISTS(
                              SELECT 1 FROM internal_tasks t
                              LEFT JOIN loop_contracts c ON c.id = t.loop_contract_id
                              WHERE t.delivery_plan_id = p.id
                                AND (
                                  c.id IS NULL OR c.status <> 'draft' OR c.task_id <> t.id
                                  OR c.source_snapshot_id <> t.source_snapshot_id
                                  OR c.source_snapshot_hash <> s.content_hash
                                  OR c.task_context_hash <> t.task_context_hash
                                  OR c.goal = ''
                                  OR json_array_length(c.inputs_json) = 0
                                  OR json_array_length(c.allowed_actions_json) = 0
                                  OR json_array_length(c.forbidden_actions_json) = 0
                                  OR json_array_length(c.success_criteria_json) = 0
                                  OR json_array_length(c.stop_conditions_json) = 0
                                  OR json_array_length(c.violation_conditions_json) = 0
                                  OR json_type(c.retry_policy_json) <> 'object'
                                  OR c.retry_policy_json = '{}'
                                  OR json_array_length(c.human_decision_points_json) = 0
                                  OR json_array_length(c.verification_commands_json) = 0
                                  OR json_array_length(c.evidence_required_json) = 0
                                  OR json_array_length(c.downstream_effects_json) = 0
                                  OR json_extract(c.decision_boundary_json, '$.allows_execution') <> 1
                                  OR c.max_attempts <= 0 OR c.max_wall_clock_seconds <= 0
                                  OR c.no_progress_attempts <= 0 OR c.command_timeout_seconds <= 0
                                  OR c.max_output_bytes <= 0 OR c.max_agent_turns <= 0
                                )
                            )
                            AND NOT EXISTS(
                              SELECT 1 FROM runs r
                              JOIN internal_tasks rt ON rt.id = r.task_id
                              WHERE rt.delivery_plan_id = p.id
                            )
                     FROM delivery_plans p
                     JOIN source_of_truth_snapshots s ON s.id = p.source_snapshot_id
                     WHERE p.id = ?1",
                    params![plan.id.as_str()],
                    |row| row.get::<_, bool>(0),
                )
                .map_err(DbError::from)
        })
    }

    pub fn task_count(
        &self,
        session_id: &crate::domain::ids::DiscoverySessionId,
    ) -> Result<i64, DbError> {
        self.count_for_session(
            session_id,
            "SELECT COUNT(*) FROM internal_tasks t
             JOIN delivery_plans p ON p.id = t.delivery_plan_id WHERE p.session_id = ?1",
        )
    }

    pub fn draft_contract_count(
        &self,
        session_id: &crate::domain::ids::DiscoverySessionId,
    ) -> Result<i64, DbError> {
        self.count_for_session(
            session_id,
            "SELECT COUNT(*) FROM loop_contracts c
             JOIN internal_tasks t ON t.id = c.task_id
             JOIN delivery_plans p ON p.id = t.delivery_plan_id
             WHERE p.session_id = ?1 AND c.status = 'draft'",
        )
    }

    pub fn execution_artifacts(
        &self,
        session_id: &crate::domain::ids::DiscoverySessionId,
    ) -> Result<Vec<ExecutionArtifactBundle>, DbError> {
        self.db.with_connection(|connection| {
            let mut statement = connection.prepare(
                "SELECT t.id, t.title, t.body, t.task_context_hash,
                        us.acceptance_criteria_json, c.id, c.source_snapshot_id,
                        c.source_snapshot_hash, c.loop_type, c.goal, c.inputs_json,
                        c.allowed_actions_json, c.forbidden_actions_json,
                        c.success_criteria_json, c.stop_conditions_json,
                        c.violation_conditions_json, c.retry_policy_json,
                        c.human_decision_points_json, c.verification_commands_json,
                        c.evidence_required_json,
                        c.downstream_effects_json, c.decision_boundary_json,
                        c.max_attempts, c.max_wall_clock_seconds,
                        c.no_progress_attempts, c.command_timeout_seconds,
                        c.max_output_bytes, c.max_agent_turns
                 FROM delivery_plans p
                 JOIN user_stories us ON us.delivery_plan_id = p.id
                 JOIN internal_tasks t ON t.story_id = us.id AND t.delivery_plan_id = p.id
                 JOIN loop_contracts c ON c.id = t.loop_contract_id
                 WHERE p.session_id = ?1
                 ORDER BY us.sort_order, t.sort_order, t.id",
            )?;
            let rows = statement.query_map(params![session_id.as_str()], |row| {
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
                ))
            })?;
            rows.map(|row| {
                let (
                    task_id,
                    task_title,
                    task_body,
                    task_context_hash,
                    acceptance_json,
                    contract_id,
                    snapshot_id,
                    snapshot_hash,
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
                ) = row?;
                Ok(ExecutionArtifactBundle {
                    task_id: TaskId::new(task_id),
                    task_title,
                    task_body,
                    task_context_hash,
                    acceptance_criteria: serde_json::from_str(&acceptance_json)?,
                    contract_id: LoopContractId::new(contract_id),
                    source_snapshot_id: SourceOfTruthSnapshotId::new(snapshot_id),
                    source_snapshot_hash: snapshot_hash,
                    contract: TaskLoopContractTerms {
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
                        verification_commands: serde_json::from_str(&verification_json)?,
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
                })
            })
            .collect()
        })
    }

    pub fn execution_artifact_for_task(
        &self,
        task_id: &TaskId,
    ) -> Result<Option<ExecutionArtifactBundle>, DbError> {
        self.db.with_connection(|connection| {
            let row = connection
                .query_row(
                    "SELECT t.id, t.title, t.body, t.task_context_hash,
                            us.acceptance_criteria_json, c.id, c.source_snapshot_id,
                            c.source_snapshot_hash, c.loop_type, c.goal, c.inputs_json,
                            c.allowed_actions_json, c.forbidden_actions_json,
                            c.success_criteria_json, c.stop_conditions_json,
                            c.violation_conditions_json, c.retry_policy_json,
                            c.human_decision_points_json, c.verification_commands_json,
                            c.evidence_required_json, c.downstream_effects_json,
                            c.decision_boundary_json, c.max_attempts,
                            c.max_wall_clock_seconds, c.no_progress_attempts,
                            c.command_timeout_seconds, c.max_output_bytes, c.max_agent_turns
                     FROM internal_tasks t
                     JOIN delivery_plans p ON p.id = t.delivery_plan_id
                     JOIN user_stories us ON us.id = t.story_id
                     JOIN loop_contracts c ON c.id = t.loop_contract_id
                     WHERE t.id = ?1",
                    params![task_id.as_str()],
                    |row| {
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
                        ))
                    },
                )
                .optional()?;
            let Some((
                task_id,
                task_title,
                task_body,
                task_context_hash,
                acceptance_json,
                contract_id,
                snapshot_id,
                snapshot_hash,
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
            )) = row
            else {
                return Ok(None);
            };
            Ok(Some(ExecutionArtifactBundle {
                task_id: TaskId::new(task_id),
                task_title,
                task_body,
                task_context_hash,
                acceptance_criteria: serde_json::from_str(&acceptance_json)?,
                contract_id: LoopContractId::new(contract_id),
                source_snapshot_id: SourceOfTruthSnapshotId::new(snapshot_id),
                source_snapshot_hash: snapshot_hash,
                contract: TaskLoopContractTerms {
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
                    verification_commands: serde_json::from_str(&verification_json)?,
                    evidence_required: serde_json::from_str(&evidence_json)?,
                    downstream_effects: serde_json::from_str(&downstream_json)?,
                    decision_boundary: serde_json::from_str(&boundary_json)?,
                    budgets: ExecutionBudgets {
                        max_attempts,
                        max_wall_clock_seconds,
                        no_progress_attempts,
                        command_timeout_seconds,
                        max_output_bytes,
                        max_agent_turns,
                    },
                },
            }))
        })
    }

    fn count_for_session(
        &self,
        session_id: &crate::domain::ids::DiscoverySessionId,
        sql: &str,
    ) -> Result<i64, DbError> {
        self.db.with_connection(|connection| {
            connection
                .query_row(sql, params![session_id.as_str()], |row| row.get(0))
                .map_err(DbError::from)
        })
    }
}

struct PlanBinding {
    id: DeliveryPlanId,
    source_snapshot_id: SourceOfTruthSnapshotId,
    source_snapshot_hash: String,
    content_hash: String,
}

fn load_plan_binding(
    connection: &rusqlite::Connection,
    session_id: &crate::domain::ids::DiscoverySessionId,
) -> Result<Option<PlanBinding>, DbError> {
    connection
        .query_row(
            "SELECT p.id, p.source_snapshot_id, s.content_hash, p.content_hash
             FROM delivery_plans p
             JOIN source_of_truth_snapshots s ON s.id = p.source_snapshot_id
             WHERE p.session_id = ?1",
            params![session_id.as_str()],
            |row| {
                Ok(PlanBinding {
                    id: DeliveryPlanId::new(row.get::<_, String>(0)?),
                    source_snapshot_id: SourceOfTruthSnapshotId::new(row.get::<_, String>(1)?),
                    source_snapshot_hash: row.get(2)?,
                    content_hash: row.get(3)?,
                })
            },
        )
        .optional()
        .map_err(DbError::from)
}

struct PlannedTask {
    task_id: TaskId,
    project_id: ProjectId,
    demand_id: DemandId,
    task_context_hash: String,
    contract_goal: String,
    acceptance_criteria: Vec<String>,
}

fn load_planned_tasks(
    connection: &rusqlite::Connection,
    plan_id: &DeliveryPlanId,
) -> Result<Vec<PlannedTask>, DbError> {
    let mut statement = connection.prepare(
        "SELECT t.id, t.project_id, t.demand_id, t.task_context_hash,
                t.planned_contract_goal, us.acceptance_criteria_json
         FROM internal_tasks t
         JOIN user_stories us ON us.id = t.story_id
         WHERE t.delivery_plan_id = ?1 ORDER BY us.sort_order, t.sort_order, t.id",
    )?;
    let rows = statement.query_map(params![plan_id.as_str()], |row| {
        let acceptance_json: String = row.get(5)?;
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            acceptance_json,
        ))
    })?;
    rows.map(|row| {
        let (task_id, project_id, demand_id, task_context_hash, contract_goal, acceptance_json) =
            row?;
        Ok(PlannedTask {
            task_id: TaskId::new(task_id),
            project_id: ProjectId::new(project_id),
            demand_id: DemandId::new(demand_id),
            task_context_hash,
            contract_goal,
            acceptance_criteria: serde_json::from_str(&acceptance_json)?,
        })
    })
    .collect()
}

#[derive(Serialize)]
struct TaskContext<'a> {
    snapshot_id: &'a str,
    snapshot_hash: &'a str,
    acceptance_criteria: &'a [String],
    title: &'a str,
    body: &'a str,
}

fn task_context_hash(
    snapshot: &SourceOfTruthSnapshot,
    acceptance_criteria: &[String],
    title: &str,
    body: &str,
) -> Result<String, DbError> {
    let encoded = serde_json::to_vec(&TaskContext {
        snapshot_id: snapshot.id.as_str(),
        snapshot_hash: &snapshot.content_hash,
        acceptance_criteria,
        title,
        body,
    })?;
    Ok(format!("{:x}", Sha256::digest(encoded)))
}

fn recompute_hash(
    connection: &rusqlite::Connection,
    plan_id: &DeliveryPlanId,
) -> Result<String, DbError> {
    let mut statement = connection.prepare(
        "SELECT p.id, p.source_snapshot_id, s.content_hash,
                us.id, us.title, us.body, us.acceptance_criteria_json,
                t.id, t.title, t.body, t.task_context_hash, t.planned_contract_goal
         FROM delivery_plans p
         JOIN source_of_truth_snapshots s ON s.id = p.source_snapshot_id
         JOIN user_stories us ON us.delivery_plan_id = p.id
         JOIN internal_tasks t ON t.story_id = us.id AND t.delivery_plan_id = p.id
         WHERE p.id = ?1
         ORDER BY us.sort_order, us.id, t.sort_order, t.id",
    )?;
    let rows = statement.query_map(params![plan_id.as_str()], |row| {
        (0..12)
            .map(|index| row.get::<_, String>(index))
            .collect::<Result<Vec<_>, _>>()
    })?;
    let rows = rows.collect::<Result<Vec<_>, _>>()?;
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(&rows)?)))
}

fn count_for_plan(
    connection: &rusqlite::Connection,
    plan_id: &DeliveryPlanId,
    sql: &str,
) -> Result<i64, DbError> {
    connection
        .query_row(sql, params![plan_id.as_str()], |row| row.get(0))
        .map_err(DbError::from)
}

fn query_ids<T>(
    connection: &rusqlite::Connection,
    sql: &str,
    plan_id: &str,
    make_id: impl Fn(String) -> T,
) -> Result<Vec<T>, DbError> {
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map(params![plan_id], |row| row.get::<_, String>(0))?;
    Ok(rows
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .map(make_id)
        .collect())
}
