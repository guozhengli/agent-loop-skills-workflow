mod support;

use serde_json::{json, Value};

use support::change_intake::{
    confirmed_intake, confirmed_intake_for_route, fixture, fixture_with_output,
};
use workbench_api::agent::adapter::{ActionClass, ActionRequest, AgentProposal, IterationResult};
use workbench_api::agent::fake::{
    FakeIteration, ScriptedFakeAdapter, ScriptedReviewer, ScriptedVerificationRunner,
};
use workbench_api::db::repositories::ChangeIntakeRepository;
use workbench_api::db::Database;
use workbench_api::domain::ids::{ChangeIntakeSessionId, LoopContractId, TaskId};
use workbench_api::orchestration::coordinator::LoopCoordinator;
use workbench_api::orchestration::disposition::CoordinatorDisposition;
use workbench_api::orchestration::reviewer::{ReviewerResult, VerificationResult};
use workbench_api::services::change_intake_materializer::ChangeIntakeMaterializer;
use workbench_api::services::contract_service::ContractService;

#[tokio::test]
async fn replacement_route_closes_a_new_fake_backed_task_loop_without_rewriting_history() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let session_id = ChangeIntakeSessionId::new(&intake_id);
    let old_history = history_snapshot(&fixture);

    ChangeIntakeMaterializer::new(fixture.database())
        .materialize(&session_id)
        .unwrap();
    let record = ChangeIntakeRepository::new(fixture.database())
        .find_record_for_session(&session_id)
        .unwrap()
        .unwrap();
    let replacement_task_id = record.output_refs["replacement_task_id"]
        .as_str()
        .unwrap()
        .to_string();
    let replacement_contract_id = record.output_refs["replacement_contract_id"]
        .as_str()
        .unwrap()
        .to_string();

    let reopened = Database::open(&fixture.database_path()).unwrap();
    assert!(ChangeIntakeMaterializer::new(reopened.clone())
        .committed_record_is_current(&session_id)
        .unwrap());
    ContractService::new(reopened.clone())
        .confirm(&LoopContractId::new(&replacement_contract_id))
        .unwrap();
    let contract_states: (String, String, String) = fixture
        .connection()
        .query_row(
            "SELECT old_contract.status, replacement.status, task.status
             FROM change_intake_sessions intake
             JOIN loop_contracts old_contract ON old_contract.id = intake.loop_contract_id
             JOIN loop_contracts replacement ON replacement.id = ?2
             JOIN internal_tasks task ON task.id = replacement.task_id
             WHERE intake.id = ?1",
            rusqlite::params![intake_id, replacement_contract_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        contract_states,
        ("superseded".into(), "confirmed".into(), "ready".into())
    );

    let historical_evidence = fixture
        .get_uri(&format!("/api/tasks/{}/evidence", fixture.task_id()))
        .await;
    assert_eq!(
        historical_evidence.body["completion_integrity"]["status"], "valid",
        "{}",
        historical_evidence.body
    );
    assert_eq!(
        historical_evidence.body["acceptance_integrity"]["status"], "valid",
        "{}",
        historical_evidence.body
    );
    assert_eq!(historical_evidence.body["bindings"]["current"], false);

    let mut maker = ScriptedFakeAdapter::new(vec![FakeIteration::new(
        AgentProposal::new(
            "完成已确认的实现修正",
            vec![ActionRequest::new(
                ActionClass::ModifyProjectFiles,
                "src/replacement.rs",
            )],
        ),
        IterationResult::changed("replacement-v1", vec!["src/replacement.rs"])
            .with_summary("已完成替代任务")
            .with_change_summary("恢复已确认行为")
            .recommending_completion(),
    )]);
    let mut verifier = ScriptedVerificationRunner::new(vec![VerificationResult::passed(
        "替代任务的确定性验证通过",
    )]);
    let mut reviewer =
        ScriptedReviewer::new(vec![ReviewerResult::approved("替代任务符合已确认合同")]);
    let outcome = LoopCoordinator::new(reopened)
        .run_task(
            &TaskId::new(&replacement_task_id),
            &mut maker,
            &mut verifier,
            &mut reviewer,
        )
        .unwrap();

    assert_eq!(outcome.disposition, CoordinatorDisposition::Passed);
    assert_eq!(outcome.run.status.as_str(), "passed");
    let workflow_states: (String, String) = fixture
        .connection()
        .query_row(
            "SELECT demand.status, task.status
             FROM internal_tasks task
             JOIN demands demand ON demand.id = task.demand_id
             WHERE task.id = ?1",
            [replacement_task_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        workflow_states,
        ("awaiting_acceptance".into(), "passed".into())
    );
    assert_eq!(history_snapshot(&fixture), old_history);
}

#[tokio::test]
async fn current_demand_change_starts_only_a_parent_based_discovery() {
    let fixture = fixture_with_output(current_demand_change_output());
    let intake_id = confirmed_intake_for_route(&fixture, "current_demand_change", None, None).await;
    let before = object_counts(&fixture);

    ChangeIntakeMaterializer::new(fixture.database())
        .materialize(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap();

    let after = object_counts(&fixture);
    assert_eq!(after.discovery_sessions, before.discovery_sessions + 1);
    assert_eq!(after.delivery_plans, before.delivery_plans);
    assert_eq!(after.tasks, before.tasks);
    assert_eq!(after.contracts, before.contracts);
    assert_eq!(after.snapshots, before.snapshots);
    assert_eq!(after.runs, before.runs);
    let record = ChangeIntakeRepository::new(fixture.database())
        .find_record_for_session(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap()
        .unwrap();
    let discovery_id = record.output_refs["discovery_session_id"].as_str().unwrap();
    let discovery: (String, Option<String>, i64) = fixture
        .connection()
        .query_row(
            "SELECT status, origin_change_intake_id,
                    (SELECT COUNT(*) FROM discovery_domain_statuses domains
                     WHERE domains.session_id = discovery_sessions.id)
             FROM discovery_sessions WHERE id = ?1",
            [discovery_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(discovery.0, "created");
    assert_eq!(discovery.1.as_deref(), Some(intake_id.as_str()));
    assert_eq!(discovery.2, 11);
    assert!(fixture
        .project_root
        .join(format!(
            ".ai-dev/demands/{}/discovery-sessions/{discovery_id}/source-of-truth-draft/PRD.md",
            fixture.demand_id
        ))
        .is_file());
}

#[tokio::test]
async fn deferred_routes_create_only_a_linked_draft_demand_and_record() {
    for (route, expected_status) in [("backlog", "backlog"), ("new_demand", "draft")] {
        let fixture = fixture_with_output(deferred_output(route));
        let intake_id = confirmed_intake_for_route(
            &fixture,
            route,
            Some("用户确认将变化作为独立后续需求处理。"),
            Some("close_unaccepted"),
        )
        .await;
        let before = object_counts(&fixture);

        ChangeIntakeMaterializer::new(fixture.database())
            .materialize(&ChangeIntakeSessionId::new(&intake_id))
            .unwrap();

        let after = object_counts(&fixture);
        assert_eq!(after.demands, before.demands + 1, "{route}");
        assert_eq!(
            after.discovery_sessions, before.discovery_sessions,
            "{route}"
        );
        assert_eq!(after.delivery_plans, before.delivery_plans, "{route}");
        assert_eq!(after.tasks, before.tasks, "{route}");
        assert_eq!(after.contracts, before.contracts, "{route}");
        assert_eq!(after.snapshots, before.snapshots, "{route}");
        assert_eq!(after.runs, before.runs, "{route}");
        let record = ChangeIntakeRepository::new(fixture.database())
            .find_record_for_session(&ChangeIntakeSessionId::new(&intake_id))
            .unwrap()
            .unwrap();
        let draft_demand_id = record.output_refs["draft_demand_id"].as_str().unwrap();
        let states: (String, i64, Option<String>, Option<String>, String, String) = fixture
            .connection()
            .query_row(
                "SELECT draft.status, draft.is_current, draft.origin_change_intake_id,
                        draft.parent_demand_id, original.status, task.status
                 FROM demands draft
                 JOIN change_intake_sessions intake ON intake.id = ?2
                 JOIN demands original ON original.id = intake.demand_id
                 JOIN internal_tasks task ON task.id = intake.task_id
                 WHERE draft.id = ?1",
                rusqlite::params![draft_demand_id, intake_id],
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
        assert_eq!(states.0, expected_status, "{route}");
        assert_eq!(states.1, 0, "{route}");
        assert_eq!(states.2.as_deref(), Some(intake_id.as_str()), "{route}");
        assert_eq!(
            states.3.as_deref(),
            Some(fixture.demand_id.as_str()),
            "{route}"
        );
        assert_eq!(states.4, "change_requested", "{route}");
        assert_eq!(states.5, "change_requested", "{route}");
        assert!(ChangeIntakeMaterializer::new(fixture.database())
            .committed_record_is_current(&ChangeIntakeSessionId::new(&intake_id))
            .unwrap());
    }
}

#[derive(Debug, PartialEq, Eq)]
struct HistorySnapshot {
    acceptance: String,
    run: String,
    evidence: String,
    acceptance_file: Vec<u8>,
}

fn history_snapshot(fixture: &support::acceptance::AcceptanceFixture) -> HistorySnapshot {
    let connection = fixture.connection();
    let acceptance = connection
        .query_row(
            "SELECT json_object(
               'id', id, 'project_id', project_id, 'demand_id', demand_id,
               'task_id', task_id, 'run_id', run_id, 'policy_id', policy_id,
               'policy_version', policy_version, 'policy_hash', policy_hash,
               'policy_acknowledgement_id', policy_acknowledgement_id,
               'decision', decision, 'reason', reason,
               'source_snapshot_id', source_snapshot_id,
               'source_snapshot_hash', source_snapshot_hash,
               'task_context_hash', task_context_hash,
               'loop_contract_id', loop_contract_id, 'loop_contract_hash', loop_contract_hash,
               'evidence_manifest_hash', evidence_manifest_hash,
               'change_summary_hash', change_summary_hash,
               'reviewer_result_hash', reviewer_result_hash,
               'knowledge_candidate_id', knowledge_candidate_id,
               'record_path', record_path, 'record_hash', record_hash,
               'created_at', created_at, 'presentation_locale', presentation_locale,
               'presentation_version', presentation_version,
               'presentation_hash', presentation_hash,
               'presentation_acknowledgement_id', presentation_acknowledgement_id)
             FROM acceptance_records WHERE run_id = ?1",
            [fixture.run_id()],
            |row| row.get::<_, String>(0),
        )
        .unwrap();
    let run = connection
        .query_row(
            "SELECT json_object(
               'id', id, 'task_id', task_id, 'loop_contract_id', loop_contract_id,
               'source_snapshot_id', source_snapshot_id,
               'source_snapshot_hash', source_snapshot_hash,
               'task_context_hash', task_context_hash, 'adapter_kind', adapter_kind,
               'status', status, 'attempt', attempt, 'started_at', started_at,
               'finished_at', finished_at, 'exit_code', exit_code, 'summary', summary,
               'stop_reason', stop_reason, 'token_usage_json', token_usage_json,
               'metadata_json', metadata_json,
               'cancellation_requested_at', cancellation_requested_at)
             FROM runs WHERE id = ?1",
            [fixture.run_id()],
            |row| row.get::<_, String>(0),
        )
        .unwrap();
    let evidence = connection
        .query_row(
            "SELECT COALESCE(json_group_array(json_object(
               'id', id, 'project_id', project_id, 'demand_id', demand_id,
               'task_id', task_id, 'run_id', run_id, 'kind', kind, 'title', title,
               'status', status, 'command', command, 'artifact_path', artifact_path,
               'summary', summary, 'metadata_json', metadata_json,
               'created_at', created_at)), '[]')
             FROM (SELECT * FROM evidence_items WHERE run_id = ?1 ORDER BY id)",
            [fixture.run_id()],
            |row| row.get::<_, String>(0),
        )
        .unwrap();
    let record_path: String = connection
        .query_row(
            "SELECT record_path FROM acceptance_records WHERE run_id = ?1",
            [fixture.run_id()],
            |row| row.get(0),
        )
        .unwrap();
    HistorySnapshot {
        acceptance,
        run,
        evidence,
        acceptance_file: std::fs::read(fixture.project_root.join(record_path)).unwrap(),
    }
}

#[derive(Debug, PartialEq, Eq)]
struct ObjectCounts {
    demands: i64,
    discovery_sessions: i64,
    delivery_plans: i64,
    tasks: i64,
    contracts: i64,
    snapshots: i64,
    runs: i64,
}

fn object_counts(fixture: &support::acceptance::AcceptanceFixture) -> ObjectCounts {
    ObjectCounts {
        demands: fixture.count("demands"),
        discovery_sessions: fixture.count("discovery_sessions"),
        delivery_plans: fixture.count("delivery_plans"),
        tasks: fixture.count("internal_tasks"),
        contracts: fixture.count("loop_contracts"),
        snapshots: fixture.count("source_of_truth_snapshots"),
        runs: fixture.count("runs"),
    }
}

fn current_demand_change_output() -> Value {
    json!({
        "context_hash": "a".repeat(64),
        "summary": "当前需求发生实质变化，需要重新发现。",
        "recommended_route": "current_demand_change",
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
            "backlog": {"available": false, "unavailable_reason": "不是待办路线。", "draft_demand": null, "requires_correction_blueprint": null},
            "new_demand": {"available": false, "unavailable_reason": "不是独立需求。", "draft_demand": null, "requires_correction_blueprint": null}
        },
        "missing_questions": []
    })
}

fn deferred_output(route: &str) -> Value {
    json!({
        "context_hash": "a".repeat(64),
        "summary": "建议将变化转为后续需求。",
        "recommended_route": route,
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
