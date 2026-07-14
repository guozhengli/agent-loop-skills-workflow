mod support;

use serde_json::{json, Value};

use support::change_intake::{confirmed_intake_for_route, fixture_with_output};
use workbench_api::db::repositories::ChangeIntakeRepository;
use workbench_api::domain::ids::ChangeIntakeSessionId;
use workbench_api::services::change_intake_materializer::ChangeIntakeMaterializer;

#[tokio::test]
async fn backlog_close_unaccepted_creates_only_a_deterministic_backlog_demand() {
    assert_deferred_route("backlog", "backlog", "close_unaccepted", false).await;
}

#[tokio::test]
async fn new_demand_close_unaccepted_creates_only_a_deterministic_draft_demand() {
    assert_deferred_route("new_demand", "draft", "close_unaccepted", false).await;
}

#[tokio::test]
async fn deferred_requires_correction_also_materializes_a_locked_replacement_chain() {
    assert_deferred_route("backlog", "backlog", "requires_correction", true).await;
}

async fn assert_deferred_route(
    route: &str,
    expected_status: &str,
    disposition: &str,
    expect_replacement: bool,
) {
    let fixture = fixture_with_output(route_output(route));
    let intake_id = confirmed_intake_for_route(
        &fixture,
        route,
        Some("用户确认将变化转为独立的后续需求。"),
        Some(disposition),
    )
    .await;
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
    let target_id = first.output_refs["draft_demand_id"].as_str().unwrap();
    let target: (String, String, i64, Option<String>, Option<String>) = fixture
        .connection()
        .query_row(
            "SELECT title, status, is_current, origin_change_intake_id, parent_demand_id
             FROM demands WHERE id = ?1",
            [target_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(
        target.0,
        if route == "backlog" {
            "后续体验优化"
        } else {
            "独立体验能力"
        }
    );
    assert_eq!(target.1, expected_status);
    assert_eq!(target.2, 0);
    assert_eq!(target.3.as_deref(), Some(intake_id.as_str()));
    assert_eq!(target.4.as_deref(), Some(fixture.demand_id.as_str()));

    let old: (String, String, String) = fixture
        .connection()
        .query_row(
            "SELECT d.status, t.status, c.status
             FROM demands d
             JOIN change_intake_sessions intake ON intake.demand_id = d.id
             JOIN internal_tasks t ON t.id = intake.task_id
             JOIN loop_contracts c ON c.id = intake.loop_contract_id
             WHERE intake.id = ?1",
            [intake_id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        old,
        (
            "change_requested".into(),
            "change_requested".into(),
            "confirmed".into()
        )
    );
    assert_eq!(fixture.count("discovery_sessions"), 1);
    let replacement_count: i64 = fixture
        .connection()
        .query_row(
            "SELECT COUNT(*) FROM internal_tasks WHERE origin_change_intake_id = ?1",
            [intake_id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(replacement_count, i64::from(expect_replacement));
    if expect_replacement {
        assert!(first.output_refs.get("replacement_contract_id").is_some());
    } else {
        assert!(first.output_refs.get("replacement_contract_id").is_none());
    }
}

fn route_output(recommended_route: &str) -> Value {
    json!({
        "context_hash": "a".repeat(64),
        "summary": "建议将变化转为后续需求。",
        "recommended_route": recommended_route,
        "rationale": "变化不应直接改写当前已确认需求。",
        "impact": {
            "requirements": {"classification": "material_change", "reason": "变化属于新的产品目标。"},
            "architecture": {"classification": "preserved", "reason": "当前架构保持不变。"},
            "ui": {"classification": "material_change", "reason": "新体验独立规划。"},
            "testing": {"classification": "material_change", "reason": "新需求需要独立测试。"},
            "permissions": {"classification": "preserved", "reason": "权限边界不变。"},
            "decision_boundary": {"classification": "preserved", "reason": "决策边界不变。"}
        },
        "preserved_items": ["保留当前交付历史"],
        "changed_items": ["创建独立后续需求"],
        "route_blueprints": {
            "implementation_correction": {"available": false, "unavailable_reason": "不是单纯实现偏差。", "blueprint": null},
            "current_demand_change": {"available": false, "unavailable_reason": "不直接修改当前需求。", "domain_plan": null},
            "backlog": {"available": true, "unavailable_reason": null, "draft_demand": {"title": "后续体验优化", "raw_text": "将非阻断优化放入待办。"}, "requires_correction_blueprint": correction_blueprint()},
            "new_demand": {"available": true, "unavailable_reason": null, "draft_demand": {"title": "独立体验能力", "raw_text": "建立独立的体验改进需求。"}, "requires_correction_blueprint": correction_blueprint()}
        },
        "missing_questions": []
    })
}

fn correction_blueprint() -> Value {
    json!({
        "replacement_story": {"title": "修正当前实现", "body": "恢复已确认行为。", "acceptance_criteria": ["原验收标准通过"]},
        "replacement_task": {"title": "修正实现偏差", "body": "只修改实现和测试。", "goal": "恢复已确认行为", "verification_commands": ["cargo test"]},
        "contract_scope": {"allowed_actions": ["修改实现和测试"], "forbidden_actions": ["改变需求和权限"], "human_decision_points": ["需要改变产品决定时停止"]}
    })
}
