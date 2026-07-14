mod support;

use serde_json::Value;
use sha2::{Digest, Sha256};

use support::change_intake::{confirmed_intake, fixture};
use workbench_api::db::repositories::ChangeIntakeRepository;
use workbench_api::domain::change_intake::MaterializationIntentStatus;
use workbench_api::domain::ids::{ChangeIntakeSessionId, TaskId};
use workbench_api::services::change_intake_materializer::ChangeIntakeMaterializer;

#[tokio::test]
async fn implementation_correction_materializes_one_deterministic_replacement_chain() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let session_id = ChangeIntakeSessionId::new(&intake_id);
    let old = old_chain(&fixture, &intake_id);

    ChangeIntakeMaterializer::new(fixture.database())
        .materialize(&session_id)
        .unwrap();

    let record = ChangeIntakeRepository::new(fixture.database())
        .find_record_for_session(&session_id)
        .unwrap()
        .unwrap();
    let output = &record.output_refs;
    let plan_id = text(output, "replacement_delivery_plan_id");
    let story_id = text(output, "replacement_story_id");
    let task_id = text(output, "replacement_task_id");
    let contract_id = text(output, "replacement_contract_id");
    assert_eq!(
        output,
        &serde_json::json!({
            "record_id": record.id.as_str(),
            "replacement_delivery_plan_id": plan_id,
            "replacement_story_id": story_id,
            "replacement_task_id": task_id,
            "replacement_contract_id": contract_id,
        })
    );

    let connection = fixture.connection();
    let plan: (
        Option<String>,
        String,
        String,
        String,
        String,
        String,
        String,
    ) = connection
        .query_row(
            "SELECT session_id, demand_id, source_snapshot_id, content_hash, status,
                    origin_kind, replaces_delivery_plan_id
             FROM delivery_plans WHERE id = ?1",
            [plan_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(plan.0, None);
    assert_eq!(plan.1, old.demand_id);
    assert_eq!(plan.2, old.snapshot_id);
    assert_eq!(plan.4, "contracts_generated");
    assert_eq!(plan.5, "change_intake_replacement");
    assert_eq!(plan.6, old.plan_id);

    let story: (String, String, String, String, String, String) = connection
        .query_row(
            "SELECT demand_id, delivery_plan_id, source_snapshot_id, title, body,
                    replaces_story_id
             FROM user_stories WHERE id = ?1 AND origin_change_intake_id = ?2",
            rusqlite::params![story_id, intake_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(story.0, old.demand_id);
    assert_eq!(story.1, plan_id);
    assert_eq!(story.2, old.snapshot_id);
    assert_eq!(story.3, "修正实现");
    assert_eq!(story.4, "恢复已确认行为");
    assert_eq!(story.5, old.story_id);

    let task: (
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
    ) = connection
        .query_row(
            "SELECT story_id, demand_id, project_id, delivery_plan_id, source_snapshot_id,
                    loop_contract_id, title, status, replaces_task_id
             FROM internal_tasks WHERE id = ?1 AND origin_change_intake_id = ?2",
            rusqlite::params![task_id, intake_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(task.0, story_id);
    assert_eq!(task.1, old.demand_id);
    assert_eq!(task.2, old.project_id);
    assert_eq!(task.3, plan_id);
    assert_eq!(task.4, old.snapshot_id);
    assert_eq!(task.5, contract_id);
    assert_eq!(task.6, "修正实现偏差");
    assert_eq!(task.7, "not_started");
    assert_eq!(task.8, old.task_id);

    let contract: (
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
    ) = connection
        .query_row(
            "SELECT task_id, demand_id, project_id, source_snapshot_id, source_snapshot_hash,
                    status, replaces_contract_id, verification_commands_json
             FROM loop_contracts WHERE id = ?1 AND origin_change_intake_id = ?2",
            rusqlite::params![contract_id, intake_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(contract.0, task_id);
    assert_eq!(contract.1, old.demand_id);
    assert_eq!(contract.2, old.project_id);
    assert_eq!(contract.3, old.snapshot_id);
    assert_eq!(contract.4, old.snapshot_hash);
    assert_eq!(contract.5, "draft");
    assert_eq!(contract.6, old.contract_id);
    assert_eq!(contract.7, "[\"cargo test\"]");

    let confirmed_blueprint: Value = connection
        .query_row(
            "SELECT selected_blueprint_json FROM change_intake_confirmations WHERE session_id = ?1",
            [intake_id.as_str()],
            |row| row.get::<_, String>(0),
        )
        .map(|json| serde_json::from_str(&json).unwrap())
        .unwrap();
    assert_eq!(
        plan.3,
        format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&confirmed_blueprint).unwrap())
        )
    );
    assert!(fixture
        .project_root
        .join(format!(".ai-dev/tasks/{task_id}/task.md"))
        .is_file());
    assert!(fixture
        .project_root
        .join(format!(".ai-dev/tasks/{task_id}/task-context.md"))
        .is_file());
    assert!(fixture
        .project_root
        .join(format!(".ai-dev/loop-contracts/{contract_id}.md"))
        .is_file());

    let old_statuses: (String, String, String) = connection
        .query_row(
            "SELECT d.status, t.status, c.status
             FROM demands d JOIN internal_tasks t ON t.id = ?1
             JOIN loop_contracts c ON c.id = ?2 WHERE d.id = ?3",
            rusqlite::params![old.task_id, old.contract_id, old.demand_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        old_statuses,
        (
            "change_requested".into(),
            "change_requested".into(),
            "confirmed".into()
        )
    );
    assert!(
        workbench_api::db::repositories::RunRepository::new(fixture.database())
            .prepare_execution(&TaskId::new(task_id), "codex_cli")
            .is_err()
    );

    let intent = ChangeIntakeRepository::new(fixture.database())
        .find_materialization_intent_for_session(&session_id)
        .unwrap()
        .unwrap();
    assert_eq!(intent.status, MaterializationIntentStatus::Committed);
    assert_eq!(intent.output_ids, record.output_refs);
}

#[tokio::test]
async fn implementation_correction_replay_reuses_the_same_replacement_ids() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let session_id = ChangeIntakeSessionId::new(&intake_id);
    let materializer = ChangeIntakeMaterializer::new(fixture.database());

    materializer.materialize(&session_id).unwrap();
    let first = ChangeIntakeRepository::new(fixture.database())
        .find_record_for_session(&session_id)
        .unwrap()
        .unwrap();
    materializer.materialize(&session_id).unwrap();
    let second = ChangeIntakeRepository::new(fixture.database())
        .find_record_for_session(&session_id)
        .unwrap()
        .unwrap();

    assert_eq!(first.output_refs, second.output_refs);
    for table in [
        "delivery_plans",
        "user_stories",
        "internal_tasks",
        "loop_contracts",
    ] {
        let count: i64 = fixture
            .connection()
            .query_row(
                &format!("SELECT COUNT(*) FROM {table} WHERE origin_change_intake_id = ?1"),
                [intake_id.as_str()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1, "table {table}");
    }
}

struct OldChain {
    project_id: String,
    demand_id: String,
    plan_id: String,
    story_id: String,
    task_id: String,
    contract_id: String,
    snapshot_id: String,
    snapshot_hash: String,
}

fn old_chain(fixture: &support::acceptance::AcceptanceFixture, intake_id: &str) -> OldChain {
    fixture
        .connection()
        .query_row(
            "SELECT s.project_id, s.demand_id, t.delivery_plan_id, t.story_id, s.task_id,
                    s.loop_contract_id, s.source_snapshot_id, snap.content_hash
             FROM change_intake_sessions s
             JOIN internal_tasks t ON t.id = s.task_id
             JOIN source_of_truth_snapshots snap ON snap.id = s.source_snapshot_id
             WHERE s.id = ?1",
            [intake_id],
            |row| {
                Ok(OldChain {
                    project_id: row.get(0)?,
                    demand_id: row.get(1)?,
                    plan_id: row.get(2)?,
                    story_id: row.get(3)?,
                    task_id: row.get(4)?,
                    contract_id: row.get(5)?,
                    snapshot_id: row.get(6)?,
                    snapshot_hash: row.get(7)?,
                })
            },
        )
        .unwrap()
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap()
}
