mod support;

use serde_json::{json, Value};

use support::change_intake::{confirmed_intake_for_route, fixture_with_output};
use workbench_api::ai_dev_fs::snapshot::{freeze_change_discovery_snapshot, FreezeSnapshotRequest};
use workbench_api::db::repositories::ChangeIntakeRepository;
use workbench_api::db::repositories::SourceOfTruthRepository;
use workbench_api::domain::discovery::{
    DiscoveryDomain, DiscoveryInteractionInput, DiscoverySessionStatus,
};
use workbench_api::domain::ids::ChangeIntakeSessionId;
use workbench_api::domain::ids::{
    ConfirmationRecordId, DiscoverySessionId, SourceOfTruthSnapshotId,
};
use workbench_api::domain::policy::PolicyReference;
use workbench_api::services::change_intake_materializer::ChangeIntakeMaterializer;
use workbench_api::services::discovery_service::DiscoveryService;

#[tokio::test]
async fn current_demand_change_materializes_a_parent_based_discovery_session() {
    let fixture = fixture_with_output(route_output("current_demand_change"));
    let intake_id = confirmed_intake_for_route(&fixture, "current_demand_change", None, None).await;
    let old_snapshot_id: String = fixture
        .connection()
        .query_row(
            "SELECT source_snapshot_id FROM change_intake_sessions WHERE id = ?1",
            [intake_id.as_str()],
            |row| row.get(0),
        )
        .unwrap();

    ChangeIntakeMaterializer::new(fixture.database())
        .materialize(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap();

    let record = ChangeIntakeRepository::new(fixture.database())
        .find_record_for_session(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap()
        .unwrap();
    let discovery_id = record.output_refs["discovery_session_id"].as_str().unwrap();
    let session: (String, String, Option<String>, String) = fixture
        .connection()
        .query_row(
            "SELECT demand_id, status, origin_change_intake_id, policy_id
             FROM discovery_sessions WHERE id = ?1",
            [discovery_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!(session.0, fixture.demand_id);
    assert_eq!(session.1, "created");
    assert_eq!(session.2.as_deref(), Some(intake_id.as_str()));
    assert_eq!(session.3, "system.demand-discovery");

    let domain_rows: Vec<(String, String, Option<String>)> = {
        let connection = fixture.connection();
        let mut statement = connection
            .prepare(
                "SELECT domain, status, reason FROM discovery_domain_statuses
                 WHERE session_id = ?1 ORDER BY domain",
            )
            .unwrap();
        statement
            .query_map([discovery_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    assert_eq!(domain_rows.len(), 11);
    for (domain, status, reason) in domain_rows {
        if matches!(
            domain.as_str(),
            "user_flows" | "ui_ux" | "testing" | "delivery_plan"
        ) {
            assert_eq!(status, "unresolved", "{domain}");
            assert!(
                reason.is_some_and(|value| value.contains("重新")),
                "{domain}"
            );
        } else {
            assert_eq!(status, "confirmed", "{domain}");
            assert!(
                reason.is_some_and(|value| value.contains("继承")),
                "{domain}"
            );
        }
    }
    let demand_status: String = fixture
        .connection()
        .query_row(
            "SELECT status FROM demands WHERE id = ?1",
            [&fixture.demand_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(demand_status, "discovering");
    let current_snapshot_id: String = fixture
        .connection()
        .query_row(
            "SELECT id FROM source_of_truth_snapshots
             WHERE demand_id = ?1 AND status = 'current'",
            [&fixture.demand_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(current_snapshot_id, old_snapshot_id);
    assert_eq!(fixture.count("delivery_plans"), 1);
    assert_eq!(fixture.count("runs"), 1);
    assert!(fixture
        .project_root
        .join(format!(
            ".ai-dev/demands/{}/discovery-sessions/{discovery_id}/source-of-truth-draft/PRD.md",
            fixture.demand_id,
        ))
        .is_file());
}

#[tokio::test]
async fn current_demand_change_copies_the_current_snapshot_into_its_draft() {
    let fixture = fixture_with_output(route_output("current_demand_change"));
    let intake_id = confirmed_intake_for_route(&fixture, "current_demand_change", None, None).await;
    let parent_prd_path: String = fixture
        .connection()
        .query_row(
            "SELECT snapshot.prd_path
             FROM change_intake_sessions intake
             JOIN source_of_truth_snapshots snapshot ON snapshot.id = intake.source_snapshot_id
             WHERE intake.id = ?1",
            [intake_id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    let parent_prd_path = std::path::PathBuf::from(parent_prd_path);
    let parent_prd_path = if parent_prd_path.is_absolute() {
        parent_prd_path
    } else {
        fixture.project_root.join(parent_prd_path)
    };
    let parent_prd = std::fs::read(parent_prd_path).unwrap();

    ChangeIntakeMaterializer::new(fixture.database())
        .materialize(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap();

    let discovery_id: String = fixture
        .connection()
        .query_row(
            "SELECT id FROM discovery_sessions WHERE origin_change_intake_id = ?1",
            [intake_id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    let draft_prd = std::fs::read(fixture.project_root.join(format!(
        ".ai-dev/demands/{}/discovery-sessions/{discovery_id}/source-of-truth-draft/PRD.md",
        fixture.demand_id
    )))
    .unwrap();

    assert_eq!(draft_prd, parent_prd);
}

#[tokio::test]
async fn completed_change_intake_allows_its_discovery_to_continue() {
    let fixture = fixture_with_output(route_output("current_demand_change"));
    let intake_id = confirmed_intake_for_route(&fixture, "current_demand_change", None, None).await;
    ChangeIntakeMaterializer::new(fixture.database())
        .materialize(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap();
    let discovery_id: String = fixture
        .connection()
        .query_row(
            "SELECT id FROM discovery_sessions WHERE origin_change_intake_id = ?1",
            [intake_id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    let discovery_id = DiscoverySessionId::new(discovery_id);
    let discovery = DiscoveryService::new(fixture.database());

    discovery
        .transition(&discovery_id, DiscoverySessionStatus::Clarifying)
        .unwrap();
    discovery
        .record_interaction(
            &discovery_id,
            DiscoveryInteractionInput::new(
                "用户补充",
                json!({"answer": "调整现有交互流程，但保持权限边界不变。"}),
                Some(DiscoveryDomain::UserFlows),
                false,
            ),
        )
        .unwrap();

    assert!(ChangeIntakeMaterializer::new(fixture.database())
        .committed_record_is_current(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap());
    assert!(discovery.validate_artifacts(&discovery_id).unwrap().valid);
}

#[tokio::test]
async fn completed_change_intake_rejects_a_tampered_discovery_policy_reference() {
    let fixture = fixture_with_output(route_output("current_demand_change"));
    let intake_id = confirmed_intake_for_route(&fixture, "current_demand_change", None, None).await;
    ChangeIntakeMaterializer::new(fixture.database())
        .materialize(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap();
    let discovery_id: String = fixture
        .connection()
        .query_row(
            "SELECT id FROM discovery_sessions WHERE origin_change_intake_id = ?1",
            [intake_id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    std::fs::write(
        fixture.project_root.join(format!(
            ".ai-dev/demands/{}/discovery-sessions/{discovery_id}/policy-reference.md",
            fixture.demand_id
        )),
        "# 已被篡改\n",
    )
    .unwrap();

    assert!(!ChangeIntakeMaterializer::new(fixture.database())
        .committed_record_is_current(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap());
}

#[tokio::test]
async fn freezing_change_discovery_supersedes_old_snapshot_contracts_atomically() {
    let fixture = fixture_with_output(route_output("current_demand_change"));
    let intake_id = confirmed_intake_for_route(&fixture, "current_demand_change", None, None).await;
    ChangeIntakeMaterializer::new(fixture.database())
        .materialize(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap();
    let (discovery_id, old_snapshot_id, old_contract_id, project_id): (
        String,
        String,
        String,
        String,
    ) = fixture
        .connection()
        .query_row(
            "SELECT ds.id, intake.source_snapshot_id, intake.loop_contract_id, intake.project_id
             FROM change_intake_sessions intake
             JOIN discovery_sessions ds ON ds.origin_change_intake_id = intake.id
             WHERE intake.id = ?1",
            [intake_id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    let policy = workbench_api::policies::demand_discovery::bundled_policy()
        .unwrap()
        .reference();
    let snapshot_id = SourceOfTruthSnapshotId::generate();
    let confirmation_id = ConfirmationRecordId::generate();
    let frozen = freeze_change_discovery_snapshot(
        &fixture.project_root,
        FreezeSnapshotRequest {
            project_id: &workbench_api::domain::ids::ProjectId::new(project_id),
            demand_id: &workbench_api::domain::ids::DemandId::new(&fixture.demand_id),
            snapshot_id: &snapshot_id,
            parent_snapshot_id: Some(&SourceOfTruthSnapshotId::new(&old_snapshot_id)),
            discovery_session_id: &DiscoverySessionId::new(discovery_id),
            policy: &PolicyReference {
                policy_id: policy.policy_id,
                version: policy.version,
                content_hash: policy.content_hash,
            },
            confirmation_id: confirmation_id.as_str(),
            expected_content_hash: None,
        },
    )
    .unwrap();
    fixture
        .connection()
        .execute(
            "INSERT INTO confirmation_records
             (id, project_id, demand_id, session_id, checkpoint, subject_type,
              subject_id, subject_hash, confirmed_by)
             SELECT ?1, project_id, demand_id, id, 'source_of_truth_freeze_confirmation',
                    'source_of_truth_draft', demand_id, ?2, 'user'
             FROM discovery_sessions WHERE id = ?3",
            rusqlite::params![
                confirmation_id.as_str(),
                frozen.content_hash,
                frozen.discovery_session_id.as_ref().unwrap().as_str()
            ],
        )
        .unwrap();

    SourceOfTruthRepository::new(fixture.database())
        .persist_frozen_current(&frozen, &confirmation_id)
        .unwrap();

    let statuses: (String, String, String) = fixture
        .connection()
        .query_row(
            "SELECT old_snapshot.status, old_contract.status, new_snapshot.status
             FROM source_of_truth_snapshots old_snapshot
             JOIN loop_contracts old_contract ON old_contract.id = ?2
             JOIN source_of_truth_snapshots new_snapshot ON new_snapshot.id = ?3
             WHERE old_snapshot.id = ?1",
            rusqlite::params![old_snapshot_id, old_contract_id, snapshot_id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        statuses,
        ("superseded".into(), "superseded".into(), "current".into())
    );
    let historical_run_contract: String = fixture
        .connection()
        .query_row("SELECT loop_contract_id FROM runs LIMIT 1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(historical_run_contract, old_contract_id);
    assert!(ChangeIntakeMaterializer::new(fixture.database())
        .committed_record_is_current(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap());
}

fn route_output(recommended_route: &str) -> Value {
    json!({
        "context_hash": "a".repeat(64),
        "summary": "当前需求发生实质变化，需要重新发现。",
        "recommended_route": recommended_route,
        "rationale": "变化影响交互和测试方案。",
        "impact": {
            "requirements": {"classification": "material_change", "reason": "用户流程发生变化。"},
            "architecture": {"classification": "preserved", "reason": "架构主体保持不变。"},
            "ui": {"classification": "material_change", "reason": "交互需要重新确认。"},
            "testing": {"classification": "material_change", "reason": "测试方案需要重开。"},
            "permissions": {"classification": "preserved", "reason": "权限边界不变。"},
            "decision_boundary": {"classification": "preserved", "reason": "决策边界不变。"}
        },
        "preserved_items": ["保留架构和权限边界"],
        "changed_items": ["重新确认用户流程和测试"],
        "route_blueprints": {
            "implementation_correction": {"available": false, "unavailable_reason": "不是单纯实现偏差。", "blueprint": null},
            "current_demand_change": {"available": true, "unavailable_reason": null, "domain_plan": domain_plan()},
            "backlog": {"available": true, "unavailable_reason": null, "draft_demand": {"title": "后续体验优化", "raw_text": "将非阻断优化放入待办。"}, "requires_correction_blueprint": correction_blueprint()},
            "new_demand": {"available": true, "unavailable_reason": null, "draft_demand": {"title": "独立体验能力", "raw_text": "建立独立的体验改进需求。"}, "requires_correction_blueprint": correction_blueprint()}
        },
        "missing_questions": []
    })
}

fn domain_plan() -> Value {
    json!({
        "product_intent": inherit(),
        "scope": inherit(),
        "user_flows": reopen(),
        "functional_requirements": inherit(),
        "architecture": inherit(),
        "ui_ux": reopen(),
        "testing": reopen(),
        "security_permissions": inherit(),
        "execution_boundary": inherit(),
        "delivery_plan": reopen(),
        "risks_assumptions": inherit()
    })
}

fn inherit() -> Value {
    json!({"mode": "inherit", "source_status": "confirmed", "inherit_reason": "从当前 Source of Truth 继承。", "draft_delta": null})
}

fn reopen() -> Value {
    json!({"mode": "reopen", "source_status": "confirmed", "inherit_reason": null, "draft_delta": "根据已确认变更重新讨论。"})
}

fn correction_blueprint() -> Value {
    json!({
        "replacement_story": {"title": "修正当前实现", "body": "恢复已确认行为。", "acceptance_criteria": ["原验收标准通过"]},
        "replacement_task": {"title": "修正实现偏差", "body": "只修改实现和测试。", "goal": "恢复已确认行为", "verification_commands": ["cargo test"]},
        "contract_scope": {"allowed_actions": ["修改实现和测试"], "forbidden_actions": ["改变需求和权限"], "human_decision_points": ["需要改变产品决定时停止"]}
    })
}
