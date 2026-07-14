use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{json, Value};

use super::acceptance::AcceptanceFixture;
use workbench_api::agent::change_intake_advisor::{
    ChangeIntakeAdvisor, ChangeIntakeAdvisorError, ChangeIntakeAdvisorInput,
    ChangeIntakeAdvisorOutput,
};
use workbench_api::db::repositories::{
    PolicyAcknowledgementRepository, PolicyPresentationAcknowledgementRepository,
};
use workbench_api::domain::ids::{AcceptanceId, ProjectId};
use workbench_api::policies::change_intake;
use workbench_api::policies::presentation::bundled_presentation;

pub(crate) fn fixture() -> AcceptanceFixture {
    AcceptanceFixture::new_with_change_intake_advisor(true, Arc::new(StaticAdvisor))
}

pub(crate) fn fixture_with_output(output: Value) -> AcceptanceFixture {
    AcceptanceFixture::new_with_change_intake_advisor(true, Arc::new(ConfiguredAdvisor { output }))
}

pub(crate) async fn confirmed_intake(fixture: &AcceptanceFixture) -> String {
    confirmed_intake_for_route(fixture, "implementation_correction", None, None).await
}

pub(crate) async fn confirmed_intake_for_route(
    fixture: &AcceptanceFixture,
    selected_route: &str,
    override_reason: Option<&str>,
    current_delivery_disposition: Option<&str>,
) -> String {
    let acceptance_id = fixture
        .post(json!({
            "decision": "change_requested",
            "reason": "需要修正已确认范围内的实现偏差"
        }))
        .await
        .body["id"]
        .as_str()
        .unwrap()
        .to_string();
    acknowledge_change_intake(fixture, &acceptance_id);
    let started = fixture
        .post_uri(
            &format!("/api/acceptance-records/{acceptance_id}/change-intakes"),
            json!({}),
        )
        .await;
    assert_eq!(started.status, StatusCode::CREATED, "{}", started.body);
    let intake_id = started.body["session"]["id"].as_str().unwrap().to_string();
    for (field, answer) in [
        ("change_reason", "现有实现偏离已确认合同。"),
        ("needed_timing", "当前迭代立即修正。"),
        ("expected_scope", "仅修正实现，不改变需求。"),
        ("expected_outcome", "恢复已确认行为。"),
        ("success_criteria", "原验收标准全部通过。"),
        ("preserved_items", "保留需求、架构和权限边界。"),
    ] {
        let response = fixture
            .post_uri(
                &format!("/api/change-intakes/{intake_id}/interactions"),
                json!({"field": field, "answer": answer}),
            )
            .await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    }
    let analyzed = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/analyze"),
            json!({}),
        )
        .await;
    assert_eq!(analyzed.status, StatusCode::OK, "{}", analyzed.body);
    let confirmed = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/confirm-route"),
            json!({
                "proposal_id": analyzed.body["current_proposal"]["id"],
                "proposal_hash": analyzed.body["current_proposal"]["proposal_hash"],
                "selected_route": selected_route,
                "override_reason": override_reason,
                "current_delivery_disposition": current_delivery_disposition,
                "expected_revision": analyzed.body["session"]["state_revision"]
            }),
        )
        .await;
    assert_eq!(confirmed.status, StatusCode::OK, "{}", confirmed.body);
    intake_id
}

fn acknowledge_change_intake(fixture: &AcceptanceFixture, acceptance_id: &str) {
    let db = fixture.database();
    let policy = change_intake::bundled_policy().unwrap();
    let presentation = bundled_presentation(&policy.policy_id, &policy.version, "zh-CN")
        .unwrap()
        .unwrap();
    let project_id: String = fixture
        .connection()
        .query_row(
            "SELECT project_id FROM acceptance_records WHERE id = ?1",
            [AcceptanceId::new(acceptance_id).as_str()],
            |row| row.get(0),
        )
        .unwrap();
    PolicyAcknowledgementRepository::new(db.clone())
        .acknowledge(&ProjectId::new(&project_id), &policy.reference())
        .unwrap();
    PolicyPresentationAcknowledgementRepository::new(db)
        .acknowledge(&ProjectId::new(project_id), &presentation.reference)
        .unwrap();
}

struct StaticAdvisor;

impl ChangeIntakeAdvisor for StaticAdvisor {
    fn analyze(
        &self,
        input: ChangeIntakeAdvisorInput,
    ) -> Result<ChangeIntakeAdvisorOutput, ChangeIntakeAdvisorError> {
        let mut output: ChangeIntakeAdvisorOutput = serde_json::from_value(valid_output())
            .map_err(|error| ChangeIntakeAdvisorError::InvalidOutput(error.to_string()))?;
        output.context_hash = input.context_hash;
        Ok(output)
    }
}

struct ConfiguredAdvisor {
    output: Value,
}

impl ChangeIntakeAdvisor for ConfiguredAdvisor {
    fn analyze(
        &self,
        input: ChangeIntakeAdvisorInput,
    ) -> Result<ChangeIntakeAdvisorOutput, ChangeIntakeAdvisorError> {
        let mut output: ChangeIntakeAdvisorOutput = serde_json::from_value(self.output.clone())
            .map_err(|error| ChangeIntakeAdvisorError::InvalidOutput(error.to_string()))?;
        output.context_hash = input.context_hash;
        Ok(output)
    }
}

fn valid_output() -> Value {
    json!({
        "context_hash": "a".repeat(64),
        "summary": "修正已确认范围内的实现偏差。",
        "recommended_route": "implementation_correction",
        "rationale": "无需改变产品决定。",
        "impact": {
            "requirements": {"classification": "preserved", "reason": "需求不变。"},
            "architecture": {"classification": "preserved", "reason": "架构不变。"},
            "ui": {"classification": "preserved", "reason": "交互目标不变。"},
            "testing": {"classification": "implementation_gap", "reason": "补齐验证。"},
            "permissions": {"classification": "preserved", "reason": "权限不变。"},
            "decision_boundary": {"classification": "preserved", "reason": "决策边界不变。"}
        },
        "preserved_items": ["需求", "架构", "权限边界"],
        "changed_items": ["实现"],
        "route_blueprints": {
            "implementation_correction": {
                "available": true,
                "unavailable_reason": null,
                "blueprint": {
                    "replacement_story": {
                        "title": "修正实现",
                        "body": "恢复已确认行为",
                        "acceptance_criteria": ["原验收标准通过"]
                    },
                    "replacement_task": {
                        "title": "修正实现偏差",
                        "body": "仅修正实现",
                        "goal": "恢复已确认行为",
                        "verification_commands": ["cargo test"]
                    },
                    "contract_scope": {
                        "allowed_actions": ["修改实现和测试"],
                        "forbidden_actions": ["改变需求和权限"],
                        "human_decision_points": ["需要改变产品决定时停止"]
                    }
                }
            },
            "current_demand_change": {"available": false, "unavailable_reason": "无需变更需求", "domain_plan": null},
            "backlog": {"available": false, "unavailable_reason": "不是未来增强", "draft_demand": null, "requires_correction_blueprint": null},
            "new_demand": {"available": false, "unavailable_reason": "不是独立需求", "draft_demand": null, "requires_correction_blueprint": null}
        },
        "missing_questions": []
    })
}
