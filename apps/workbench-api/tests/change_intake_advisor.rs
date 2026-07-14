use serde_json::{json, Value};
use workbench_api::agent::change_intake_advisor::{
    ChangeIntakeAdvisor, ChangeIntakeAdvisorInput, ChangeIntakeAdvisorOutput,
    ChangeIntakeAdvisorTask, ChangeIntakeClarification, ChangeRequestContext,
    ScriptedChangeIntakeAdvisor,
};
use workbench_api::agent::task_context::SourceOfTruthDocument;
use workbench_api::domain::loop_contract::TaskLoopContractTerms;
use workbench_api::domain::policy::PolicyReference;

#[test]
fn scripted_advisor_returns_the_same_complete_all_route_output() {
    let input = valid_input();
    let output = valid_output();
    let advisor = ScriptedChangeIntakeAdvisor::fixed(output.clone());

    let first = advisor.analyze(input.clone()).unwrap();
    let second = advisor.analyze(input).unwrap();

    assert_eq!(first, output);
    assert_eq!(second, output);
    assert!(first.route_blueprints.implementation_correction.available);
    assert!(first.route_blueprints.current_demand_change.available);
    assert!(first.route_blueprints.backlog.available);
    assert!(first.route_blueprints.new_demand.available);
}

#[test]
fn output_validation_requires_chinese_user_text_and_exact_context_binding() {
    let input = valid_input();
    valid_output().validate_for(&input).unwrap();

    let mut english = valid_output();
    english.summary = "English only summary".to_string();
    assert!(english
        .validate_for(&input)
        .unwrap_err()
        .to_string()
        .contains("Chinese"));

    let mut stale = valid_output();
    stale.context_hash = "f".repeat(64);
    assert!(stale
        .validate_for(&input)
        .unwrap_err()
        .to_string()
        .contains("context hash"));
}

#[test]
fn output_validation_requires_complete_available_and_unavailable_routes() {
    let input = valid_input();
    let mut missing_blueprint = valid_output();
    missing_blueprint
        .route_blueprints
        .implementation_correction
        .blueprint = None;
    assert!(missing_blueprint.validate_for(&input).is_err());

    let mut unavailable_without_reason = valid_output();
    let route = &mut unavailable_without_reason
        .route_blueprints
        .current_demand_change;
    route.available = false;
    route.unavailable_reason = None;
    route.domain_plan = None;
    assert!(unavailable_without_reason.validate_for(&input).is_err());

    let mut unavailable_with_blueprint = valid_output();
    let route = &mut unavailable_with_blueprint.route_blueprints.backlog;
    route.available = false;
    route.unavailable_reason = Some("该路线当前不可用".to_string());
    assert!(unavailable_with_blueprint.validate_for(&input).is_err());

    let mut backlog_without_correction = valid_output();
    backlog_without_correction
        .route_blueprints
        .backlog
        .requires_correction_blueprint = None;
    assert!(backlog_without_correction.validate_for(&input).is_err());

    let mut unavailable_recommendation = valid_output();
    let route = &mut unavailable_recommendation
        .route_blueprints
        .implementation_correction;
    route.available = false;
    route.unavailable_reason = Some("当前没有可执行的实现修正蓝图".to_string());
    route.blueprint = None;
    assert!(unavailable_recommendation.validate_for(&input).is_err());
}

#[test]
fn current_demand_route_validates_all_eleven_discovery_domain_modes() {
    let input = valid_input();
    let mut invalid_inherit = valid_output();
    let plan = invalid_inherit
        .route_blueprints
        .current_demand_change
        .domain_plan
        .as_mut()
        .unwrap();
    plan.product_intent.inherit_reason = None;
    assert!(invalid_inherit.validate_for(&input).is_err());

    let mut invalid_reopen = valid_output();
    let plan = invalid_reopen
        .route_blueprints
        .current_demand_change
        .domain_plan
        .as_mut()
        .unwrap();
    plan.ui_ux.draft_delta = None;
    assert!(invalid_reopen.validate_for(&input).is_err());
}

#[test]
fn control_packet_rejects_sensitive_documents_redacts_tokens_and_is_bounded() {
    let mut input = valid_input();
    input.source_of_truth[0].content = "需求 token=private-value sk-advisor-secret".to_string();
    let packet = String::from_utf8(input.sanitized_control_packet().unwrap()).unwrap();
    assert!(!packet.contains("private-value"));
    assert!(!packet.contains("sk-advisor-secret"));
    assert!(packet.contains("[REDACTED]"));

    let mut sensitive = valid_input();
    sensitive.source_of_truth[0].name = ".env".to_string();
    assert!(sensitive.sanitized_control_packet().is_err());

    let mut oversized = valid_input();
    oversized.source_of_truth[0].content = "需求".repeat(200_000);
    assert!(oversized
        .sanitized_control_packet()
        .unwrap_err()
        .to_string()
        .contains("input limit"));

    let mut invalid_binding = valid_input();
    invalid_binding.task.source_snapshot_hash = "not-a-hash".to_string();
    assert!(invalid_binding.sanitized_control_packet().is_err());

    let mut missing_acceptance = valid_input();
    missing_acceptance
        .acceptance_change_request
        .acceptance_id
        .clear();
    assert!(missing_acceptance.sanitized_control_packet().is_err());
}

fn valid_input() -> ChangeIntakeAdvisorInput {
    ChangeIntakeAdvisorInput {
        session_id: "change_intake_session_fixture".to_string(),
        context_hash: "a".repeat(64),
        policy: PolicyReference {
            policy_id: "system.change-intake".to_string(),
            version: "1.0.0".to_string(),
            content_hash: "b".repeat(64),
        },
        source_of_truth: vec![SourceOfTruthDocument {
            name: "PRD.md".to_string(),
            content: "# 当前需求\n保持本地工程工作台。".to_string(),
        }],
        task: ChangeIntakeAdvisorTask {
            task_id: "task_fixture".to_string(),
            title: "修正工作台详情交互".to_string(),
            body: "保持三栏主壳层并补齐验收后的变更处理。".to_string(),
            source_snapshot_id: "sot_fixture".to_string(),
            source_snapshot_hash: "c".repeat(64),
            task_context_hash: "d".repeat(64),
        },
        loop_contract: TaskLoopContractTerms::for_task(
            "在已确认边界内修正实现",
            &["三栏主壳层保持不变".to_string()],
        ),
        acceptance_change_request: ChangeRequestContext {
            acceptance_id: "acceptance_fixture".to_string(),
            reason: "详情页与最初原型差距较大".to_string(),
        },
        change_summary: "已完成基础三栏界面，但详情交互仍需修正。".to_string(),
        reviewer_summary: "证据完整，UI 行为与确认原型存在偏差。".to_string(),
        evidence_summaries: vec!["前端测试通过，浏览器截图显示布局偏差。".to_string()],
        clarification: ChangeIntakeClarification {
            change_reason: "恢复最初确认的三栏工程工作台。".to_string(),
            needed_timing: "本轮立即处理。".to_string(),
            expected_scope: "仅修正中心详情与右侧检查器。".to_string(),
            expected_outcome: "主壳层与最初原型一致。".to_string(),
            success_criteria: "三栏布局保留且交互可用。".to_string(),
            preserved_items: "不得替换左侧项目导航和顶栏。".to_string(),
        },
    }
}

fn valid_output() -> ChangeIntakeAdvisorOutput {
    serde_json::from_value(valid_output_json()).unwrap()
}

fn valid_output_json() -> Value {
    let inherit = || {
        json!({
            "mode": "inherit",
            "source_status": "confirmed",
            "inherit_reason": "该领域保持原确认内容",
            "draft_delta": null
        })
    };
    let reopen = || {
        json!({
            "mode": "reopen",
            "source_status": "confirmed",
            "inherit_reason": null,
            "draft_delta": "重新确认三栏界面的详细交互"
        })
    };
    json!({
        "context_hash": "a".repeat(64),
        "summary": "建议先按原需求修正当前实现",
        "recommended_route": "implementation_correction",
        "rationale": "用户确认的产品目标未变化，偏差来自实现层",
        "impact": {
            "requirements": {"classification": "preserved", "reason": "原需求保持不变"},
            "architecture": {"classification": "preserved", "reason": "现有架构无需变化"},
            "ui": {"classification": "implementation_gap", "reason": "当前详情没有嵌入原三栏主壳层"},
            "testing": {"classification": "implementation_gap", "reason": "需要补充主壳层回归测试"},
            "permissions": {"classification": "preserved", "reason": "不需要扩大权限"},
            "decision_boundary": {"classification": "preserved", "reason": "继续遵守用户确认门禁"}
        },
        "preserved_items": ["保留左侧项目导航", "保留右侧检查器"],
        "changed_items": ["将变更受理详情嵌入中心工作区"],
        "route_blueprints": {
            "implementation_correction": {
                "available": true,
                "unavailable_reason": null,
                "blueprint": correction_blueprint()
            },
            "current_demand_change": {
                "available": true,
                "unavailable_reason": null,
                "domain_plan": {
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
                }
            },
            "backlog": {
                "available": true,
                "unavailable_reason": null,
                "draft_demand": {
                    "title": "后续优化工作台详情",
                    "raw_text": "将非阻断的详情增强放入待办。"
                },
                "requires_correction_blueprint": correction_blueprint()
            },
            "new_demand": {
                "available": true,
                "unavailable_reason": null,
                "draft_demand": {
                    "title": "独立的变更受理体验",
                    "raw_text": "在不替换主壳层的前提下设计独立详情能力。"
                },
                "requires_correction_blueprint": correction_blueprint()
            }
        },
        "missing_questions": []
    })
}

fn correction_blueprint() -> Value {
    json!({
        "replacement_story": {
            "title": "恢复三栏工作台详情",
            "body": "把变更受理详情嵌入已确认的主壳层。",
            "acceptance_criteria": ["左侧导航、中心详情和右侧检查器同时可见"]
        },
        "replacement_task": {
            "title": "修正变更受理详情布局",
            "body": "复用现有主壳层组件完成详情交互。",
            "goal": "界面与最初确认原型一致",
            "verification_commands": ["npm test", "npm run build"]
        },
        "contract_scope": {
            "allowed_actions": ["修改变更受理详情组件和对应测试"],
            "forbidden_actions": ["替换主壳层或扩大产品范围"],
            "human_decision_points": ["需要改变原始界面目标时询问用户"]
        }
    })
}
