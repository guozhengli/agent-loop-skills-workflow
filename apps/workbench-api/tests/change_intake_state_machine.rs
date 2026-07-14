mod support;

use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use serde_json::{json, Value};

use support::acceptance::AcceptanceFixture;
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

#[tokio::test]
async fn analyze_persists_a_valid_proposal_only_after_all_six_answers() {
    let fixture = fixture_with_output(valid_implementation_output());
    let (acceptance_id, intake_id) = start_intake(&fixture).await;

    let incomplete = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/analyze"),
            json!({}),
        )
        .await;
    assert_eq!(incomplete.status, StatusCode::CONFLICT);
    assert_eq!(
        incomplete.body["code"],
        "change_intake_clarification_incomplete"
    );

    answer_all(&fixture, &intake_id).await;
    let analyzed = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/analyze"),
            json!({}),
        )
        .await;

    assert_eq!(analyzed.status, StatusCode::OK, "{}", analyzed.body);
    assert_eq!(
        analyzed.body["session"]["status"],
        "awaiting_route_confirmation"
    );
    assert_eq!(analyzed.body["session"]["stage"], "user_confirmation");
    assert_eq!(
        analyzed.body["current_proposal"]["recommended_route"],
        "implementation_correction"
    );
    assert_eq!(
        analyzed.body["current_proposal"]["advisor_kind"],
        "codex_cli"
    );
    assert_eq!(
        analyzed.body["current_proposal"]["context_hash"],
        analyzed.body["session"]["context_hash"]
    );
    assert_eq!(
        analyzed.body["current_proposal"]["proposal_hash"]
            .as_str()
            .unwrap()
            .len(),
        64
    );
    assert_eq!(fixture.count("change_intake_proposals"), 1);

    let reloaded = fixture
        .get_uri(&format!("/api/change-intakes/{intake_id}"))
        .await;
    assert_eq!(reloaded.body, analyzed.body);
    assert!(!acceptance_id.is_empty());
}

#[tokio::test]
async fn invalid_advisor_output_blocks_without_creating_a_default_proposal() {
    let mut output = valid_implementation_output();
    output["impact"]["requirements"]["classification"] = json!("material_change");
    let fixture = fixture_with_output(output);
    let (_, intake_id) = start_intake(&fixture).await;
    answer_all(&fixture, &intake_id).await;

    let response = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/analyze"),
            json!({}),
        )
        .await;

    assert_eq!(response.status, StatusCode::CONFLICT);
    assert_eq!(
        response.body["code"],
        "change_intake_advisor_invalid_output"
    );
    assert_eq!(fixture.count("change_intake_proposals"), 0);
    let reloaded = fixture
        .get_uri(&format!("/api/change-intakes/{intake_id}"))
        .await;
    assert_eq!(reloaded.body["session"]["status"], "blocked");
    assert!(reloaded.body["current_proposal"].is_null());
}

#[tokio::test]
async fn unanswered_proposal_questions_keep_the_session_blocked() {
    let mut output = valid_implementation_output();
    output["missing_questions"] = json!(["还需要确认是否允许改变主导航。"]);
    let fixture = fixture_with_output(output);
    let (_, intake_id) = start_intake(&fixture).await;
    answer_all(&fixture, &intake_id).await;

    let response = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/analyze"),
            json!({}),
        )
        .await;

    assert_eq!(response.status, StatusCode::CONFLICT);
    assert_eq!(
        response.body["code"],
        "change_intake_advisor_invalid_output"
    );
    assert_eq!(fixture.count("change_intake_proposals"), 0);
    assert_eq!(
        fixture
            .get_uri(&format!("/api/change-intakes/{intake_id}"))
            .await
            .body["session"]["status"],
        "blocked"
    );
}

#[tokio::test]
async fn implementation_correction_cannot_expand_permissions_or_decision_boundary() {
    for field in ["permissions", "decision_boundary"] {
        let mut output = valid_implementation_output();
        output["impact"][field]["classification"] = json!("implementation_gap");
        let fixture = fixture_with_output(output);
        let (_, intake_id) = start_intake(&fixture).await;
        answer_all(&fixture, &intake_id).await;

        let response = fixture
            .post_uri(
                &format!("/api/change-intakes/{intake_id}/analyze"),
                json!({}),
            )
            .await;

        assert_eq!(response.status, StatusCode::CONFLICT);
        assert_eq!(
            response.body["code"],
            "change_intake_advisor_invalid_output"
        );
        assert_eq!(fixture.count("change_intake_proposals"), 0);
    }
}

#[tokio::test]
async fn route_confirmation_requires_available_current_proposal_and_is_idempotent() {
    let fixture = fixture_with_output(valid_implementation_output());
    let (_, intake_id) = start_intake(&fixture).await;
    answer_all(&fixture, &intake_id).await;
    let analyzed = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/analyze"),
            json!({}),
        )
        .await;
    let proposal_id = analyzed.body["current_proposal"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let proposal_hash = analyzed.body["current_proposal"]["proposal_hash"]
        .as_str()
        .unwrap()
        .to_string();
    let revision = analyzed.body["session"]["state_revision"].as_i64().unwrap();

    let unavailable = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/confirm-route"),
            json!({
                "proposal_id": proposal_id,
                "proposal_hash": proposal_hash,
                "selected_route": "current_demand_change",
                "override_reason": "用户希望重新打开需求讨论。",
                "current_delivery_disposition": null,
                "expected_revision": revision
            }),
        )
        .await;
    assert_eq!(unavailable.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(unavailable.body["code"], "change_intake_route_unavailable");

    let missing_override = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/confirm-route"),
            json!({
                "proposal_id": proposal_id,
                "proposal_hash": proposal_hash,
                "selected_route": "backlog",
                "override_reason": null,
                "current_delivery_disposition": "close_unaccepted",
                "expected_revision": revision
            }),
        )
        .await;
    assert_eq!(missing_override.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        missing_override.body["code"],
        "change_intake_override_reason_required"
    );

    let missing_disposition = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/confirm-route"),
            json!({
                "proposal_id": proposal_id,
                "proposal_hash": proposal_hash,
                "selected_route": "backlog",
                "override_reason": "该增强不阻断当前交付，应转入待办。",
                "current_delivery_disposition": null,
                "expected_revision": revision
            }),
        )
        .await;
    assert_eq!(missing_disposition.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        missing_disposition.body["code"],
        "change_intake_delivery_disposition_required"
    );

    let request = json!({
        "proposal_id": proposal_id,
        "proposal_hash": proposal_hash,
        "selected_route": "implementation_correction",
        "override_reason": null,
        "current_delivery_disposition": null,
        "expected_revision": revision
    });
    let confirmed = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/confirm-route"),
            request.clone(),
        )
        .await;
    assert_eq!(confirmed.status, StatusCode::OK, "{}", confirmed.body);
    assert_eq!(confirmed.body["session"]["status"], "materializing");
    assert_eq!(
        confirmed.body["confirmation"]["selected_route"],
        "implementation_correction"
    );
    assert_eq!(
        confirmed.body["confirmation"]["subject_hash"]
            .as_str()
            .unwrap()
            .len(),
        64
    );

    let replay = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/confirm-route"),
            request,
        )
        .await;
    assert_eq!(replay.status, StatusCode::OK, "{}", replay.body);
    assert_eq!(replay.body["confirmation"], confirmed.body["confirmation"]);
    assert_eq!(fixture.count("change_intake_confirmations"), 1);

    let conflicting = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/confirm-route"),
            json!({
                "proposal_id": proposal_id,
                "proposal_hash": proposal_hash,
                "selected_route": "backlog",
                "override_reason": "改变路线。",
                "current_delivery_disposition": "close_unaccepted",
                "expected_revision": revision
            }),
        )
        .await;
    assert_eq!(conflicting.status, StatusCode::CONFLICT);
    assert_eq!(
        conflicting.body["code"],
        "change_intake_confirmation_conflict"
    );
}

#[tokio::test]
async fn route_confirmation_rejects_context_drift_after_proposal_generation() {
    let fixture = fixture_with_output(valid_implementation_output());
    let (_, intake_id) = start_intake(&fixture).await;
    answer_all(&fixture, &intake_id).await;
    let analyzed = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/analyze"),
            json!({}),
        )
        .await;
    fixture
        .connection()
        .execute(
            "UPDATE demands SET raw_text = 'proposal 生成后发生漂移' WHERE id = ?1",
            [&fixture.demand_id],
        )
        .unwrap();

    let response = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/confirm-route"),
            json!({
                "proposal_id": analyzed.body["current_proposal"]["id"],
                "proposal_hash": analyzed.body["current_proposal"]["proposal_hash"],
                "selected_route": "implementation_correction",
                "override_reason": null,
                "current_delivery_disposition": null,
                "expected_revision": analyzed.body["session"]["state_revision"]
            }),
        )
        .await;

    assert_eq!(response.status, StatusCode::CONFLICT);
    assert_eq!(response.body["code"], "change_intake_context_stale");
    assert_eq!(fixture.count("change_intake_confirmations"), 0);
}

#[tokio::test]
async fn pause_resume_cancel_use_revision_cas_and_stale_resume_reopens_clarification() {
    let fixture = fixture_with_output(valid_implementation_output());
    let (_, intake_id) = start_intake(&fixture).await;
    answer_all(&fixture, &intake_id).await;
    let analyzed = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/analyze"),
            json!({}),
        )
        .await;
    let revision = analyzed.body["session"]["state_revision"].as_i64().unwrap();
    let original_context = analyzed.body["session"]["context_hash"]
        .as_str()
        .unwrap()
        .to_string();

    let paused = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/pause"),
            json!({"expected_revision": revision}),
        )
        .await;
    assert_eq!(paused.status, StatusCode::OK, "{}", paused.body);
    assert_eq!(paused.body["session"]["status"], "paused");
    assert_eq!(
        paused.body["session"]["resume_status"],
        "awaiting_route_confirmation"
    );

    let stale_pause = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/pause"),
            json!({"expected_revision": revision}),
        )
        .await;
    assert_eq!(stale_pause.status, StatusCode::CONFLICT);
    assert_eq!(stale_pause.body["code"], "change_intake_state_conflict");

    fixture
        .connection()
        .execute(
            "UPDATE demands SET raw_text = '用户暂停期间更新了当前需求说明' WHERE id = ?1",
            [&fixture.demand_id],
        )
        .unwrap();
    let paused_revision = paused.body["session"]["state_revision"].as_i64().unwrap();
    let resumed = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/resume"),
            json!({"expected_revision": paused_revision}),
        )
        .await;
    assert_eq!(resumed.status, StatusCode::OK, "{}", resumed.body);
    assert_eq!(resumed.body["session"]["status"], "clarifying");
    assert!(resumed.body["session"]["resume_status"].is_null());
    assert!(resumed.body["current_proposal"].is_null());
    assert_ne!(
        resumed.body["session"]["context_hash"],
        json!(original_context)
    );
    assert_eq!(fixture.count("change_intake_proposals"), 1);

    let cancelled = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/cancel"),
            json!({
                "expected_revision": resumed.body["session"]["state_revision"]
            }),
        )
        .await;
    assert_eq!(cancelled.status, StatusCode::OK, "{}", cancelled.body);
    assert_eq!(cancelled.body["session"]["status"], "cancelled");
}

#[tokio::test]
async fn incomplete_created_session_can_pause_and_resume_to_clarifying() {
    let fixture = fixture_with_output(valid_implementation_output());
    let (_, intake_id) = start_intake(&fixture).await;
    let initial = fixture
        .get_uri(&format!("/api/change-intakes/{intake_id}"))
        .await;

    let paused = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/pause"),
            json!({"expected_revision": initial.body["session"]["state_revision"]}),
        )
        .await;
    assert_eq!(paused.status, StatusCode::OK, "{}", paused.body);
    assert_eq!(paused.body["session"]["resume_status"], "clarifying");

    let resumed = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/resume"),
            json!({"expected_revision": paused.body["session"]["state_revision"]}),
        )
        .await;
    assert_eq!(resumed.status, StatusCode::OK, "{}", resumed.body);
    assert_eq!(resumed.body["session"]["status"], "clarifying");
    assert_eq!(resumed.body["questions"][0]["answered"], false);
}

#[tokio::test]
async fn materializing_sessions_reject_pause_and_cancel() {
    let fixture = fixture_with_output(valid_implementation_output());
    let (_, intake_id) = start_intake(&fixture).await;
    answer_all(&fixture, &intake_id).await;
    let analyzed = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/analyze"),
            json!({}),
        )
        .await;
    let request = json!({
        "proposal_id": analyzed.body["current_proposal"]["id"],
        "proposal_hash": analyzed.body["current_proposal"]["proposal_hash"],
        "selected_route": "implementation_correction",
        "override_reason": null,
        "current_delivery_disposition": null,
        "expected_revision": analyzed.body["session"]["state_revision"]
    });
    let confirmed = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/confirm-route"),
            request,
        )
        .await;
    let revision = confirmed.body["session"]["state_revision"].clone();

    for action in ["pause", "cancel"] {
        let response = fixture
            .post_uri(
                &format!("/api/change-intakes/{intake_id}/{action}"),
                json!({"expected_revision": revision}),
            )
            .await;
        assert_eq!(response.status, StatusCode::CONFLICT);
        assert_eq!(response.body["code"], "change_intake_materializing_locked");
    }
}

#[tokio::test]
async fn policy_violation_is_terminal_and_context_drift_blocks_analysis() {
    let violation = Arc::new(FailingAdvisor(ChangeIntakeAdvisorError::PolicyViolation(
        "attempted tool call".to_string(),
    )));
    let fixture = AcceptanceFixture::new_with_change_intake_advisor(true, violation);
    let (_, intake_id) = start_intake(&fixture).await;
    answer_all(&fixture, &intake_id).await;
    let response = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/analyze"),
            json!({}),
        )
        .await;
    assert_eq!(response.status, StatusCode::FORBIDDEN);
    assert_eq!(response.body["code"], "change_intake_policy_violation");
    assert_eq!(
        fixture
            .get_uri(&format!("/api/change-intakes/{intake_id}"))
            .await
            .body["session"]["status"],
        "policy_violation"
    );

    let stale = fixture_with_output(valid_implementation_output());
    let (_, stale_id) = start_intake(&stale).await;
    answer_all(&stale, &stale_id).await;
    stale
        .connection()
        .execute(
            "UPDATE demands SET raw_text = 'tampered after intake start' WHERE id = ?1",
            [&stale.demand_id],
        )
        .unwrap();
    let response = stale
        .post_uri(
            &format!("/api/change-intakes/{stale_id}/analyze"),
            json!({}),
        )
        .await;
    assert_eq!(response.status, StatusCode::CONFLICT);
    assert_eq!(response.body["code"], "change_intake_context_stale");
    assert_eq!(stale.count("change_intake_proposals"), 0);
}

#[tokio::test]
async fn context_drift_during_advisor_call_blocks_without_persisting_a_proposal() {
    let shared_db_path = Arc::new(Mutex::new(None));
    let advisor = Arc::new(DriftingAdvisor {
        database_path: shared_db_path.clone(),
        output: serde_json::from_value(valid_implementation_output()).unwrap(),
    });
    let fixture = AcceptanceFixture::new_with_change_intake_advisor(true, advisor);
    *shared_db_path.lock().unwrap() = Some(fixture.database_path());
    let (_, intake_id) = start_intake(&fixture).await;
    answer_all(&fixture, &intake_id).await;

    let response = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/analyze"),
            json!({}),
        )
        .await;

    assert_eq!(response.status, StatusCode::CONFLICT);
    assert_eq!(response.body["code"], "change_intake_context_stale");
    assert_eq!(fixture.count("change_intake_proposals"), 0);
    let reloaded = fixture
        .get_uri(&format!("/api/change-intakes/{intake_id}"))
        .await;
    assert_eq!(reloaded.body["session"]["status"], "blocked");
}

#[tokio::test]
async fn materialization_failed_session_rejects_cancel_and_requires_retry() {
    let fixture = fixture_with_output(valid_implementation_output());
    let (_, intake_id) = start_intake(&fixture).await;
    fixture
        .connection()
        .execute(
            "UPDATE change_intake_sessions
             SET status = 'materialization_failed', stage = 'materialize'
             WHERE id = ?1",
            [&intake_id],
        )
        .unwrap();
    let current = fixture
        .get_uri(&format!("/api/change-intakes/{intake_id}"))
        .await;

    let response = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/cancel"),
            json!({"expected_revision": current.body["session"]["state_revision"]}),
        )
        .await;

    assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.body);
    assert_eq!(response.body["code"], "change_intake_materializing_locked");
    assert_eq!(
        fixture
            .get_uri(&format!("/api/change-intakes/{intake_id}"))
            .await
            .body["session"]["status"],
        "materialization_failed"
    );
}

#[tokio::test]
async fn manual_proposals_use_the_same_route_and_verification_validation() {
    let blocked = Arc::new(FailingAdvisor(ChangeIntakeAdvisorError::Runtime(
        "advisor unavailable".to_string(),
    )));
    let fixture = AcceptanceFixture::new_with_change_intake_advisor(true, blocked);
    let (_, intake_id) = start_intake(&fixture).await;
    answer_all(&fixture, &intake_id).await;
    fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/analyze"),
            json!({}),
        )
        .await;

    let mut invalid = valid_implementation_output();
    let context_hash = fixture
        .get_uri(&format!("/api/change-intakes/{intake_id}"))
        .await
        .body["session"]["context_hash"]
        .as_str()
        .unwrap()
        .to_string();
    invalid["context_hash"] = json!(context_hash);
    invalid["route_blueprints"]["implementation_correction"]["blueprint"]["replacement_task"]
        ["verification_commands"] = json!(["curl https://example.invalid"]);
    let response = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/manual-proposals"),
            invalid,
        )
        .await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(response.body["code"], "change_intake_proposal_invalid");
    assert_eq!(fixture.count("change_intake_proposals"), 0);

    let mut valid = valid_implementation_output();
    let context_hash = fixture
        .get_uri(&format!("/api/change-intakes/{intake_id}"))
        .await
        .body["session"]["context_hash"]
        .as_str()
        .unwrap()
        .to_string();
    valid["context_hash"] = json!(context_hash);
    let response = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/manual-proposals"),
            valid,
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    assert_eq!(response.body["current_proposal"]["advisor_kind"], "user");
    assert_eq!(fixture.count("change_intake_proposals"), 1);
}

struct FailingAdvisor(ChangeIntakeAdvisorError);

impl ChangeIntakeAdvisor for FailingAdvisor {
    fn analyze(
        &self,
        _input: ChangeIntakeAdvisorInput,
    ) -> Result<ChangeIntakeAdvisorOutput, ChangeIntakeAdvisorError> {
        Err(match &self.0 {
            ChangeIntakeAdvisorError::PolicyViolation(message) => {
                ChangeIntakeAdvisorError::PolicyViolation(message.clone())
            }
            ChangeIntakeAdvisorError::Runtime(message) => {
                ChangeIntakeAdvisorError::Runtime(message.clone())
            }
            _ => ChangeIntakeAdvisorError::Runtime(self.0.to_string()),
        })
    }
}

struct DriftingAdvisor {
    database_path: Arc<Mutex<Option<std::path::PathBuf>>>,
    output: ChangeIntakeAdvisorOutput,
}

impl ChangeIntakeAdvisor for DriftingAdvisor {
    fn analyze(
        &self,
        input: ChangeIntakeAdvisorInput,
    ) -> Result<ChangeIntakeAdvisorOutput, ChangeIntakeAdvisorError> {
        let database_path = self.database_path.lock().unwrap().as_ref().unwrap().clone();
        rusqlite::Connection::open(database_path)
            .unwrap()
            .execute(
                "UPDATE demands SET raw_text = 'advisor call changed the context'",
                [],
            )
            .unwrap();
        let mut output = self.output.clone();
        output.context_hash = input.context_hash;
        Ok(output)
    }
}

fn fixture_with_output(output: Value) -> AcceptanceFixture {
    let output: ChangeIntakeAdvisorOutput = serde_json::from_value(output).unwrap();
    AcceptanceFixture::new_with_change_intake_advisor(true, Arc::new(ContextBindingAdvisor(output)))
}

struct ContextBindingAdvisor(ChangeIntakeAdvisorOutput);

impl ChangeIntakeAdvisor for ContextBindingAdvisor {
    fn analyze(
        &self,
        input: ChangeIntakeAdvisorInput,
    ) -> Result<ChangeIntakeAdvisorOutput, ChangeIntakeAdvisorError> {
        let mut output = self.0.clone();
        output.context_hash = input.context_hash;
        Ok(output)
    }
}

async fn start_intake(fixture: &AcceptanceFixture) -> (String, String) {
    let acceptance_id = fixture
        .post(json!({
            "decision": "change_requested",
            "reason": "需要恢复最初确认的三栏工程工作台"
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
    let intake_id = started.body["session"]["id"].as_str().unwrap().to_string();
    (acceptance_id, intake_id)
}

async fn answer_all(fixture: &AcceptanceFixture, intake_id: &str) {
    for (field, answer) in [
        ("change_reason", "需要恢复最初确认的三栏工程工作台。"),
        ("needed_timing", "本轮立即处理。"),
        ("expected_scope", "仅修正中心详情与右侧检查器。"),
        ("expected_outcome", "主壳层与最初原型一致。"),
        ("success_criteria", "三栏布局保留且交互可用。"),
        ("preserved_items", "不得替换左侧项目导航和顶栏。"),
    ] {
        let response = fixture
            .post_uri(
                &format!("/api/change-intakes/{intake_id}/interactions"),
                json!({"field": field, "answer": answer}),
            )
            .await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    }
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

fn valid_implementation_output() -> Value {
    json!({
        "context_hash": "a".repeat(64),
        "summary": "建议按原需求修正当前实现",
        "recommended_route": "implementation_correction",
        "rationale": "产品目标未变化，偏差来自实现层",
        "impact": {
            "requirements": {"classification":"preserved","reason":"原需求保持不变"},
            "architecture": {"classification":"preserved","reason":"现有架构无需变化"},
            "ui": {"classification":"implementation_gap","reason":"详情没有嵌入三栏主壳层"},
            "testing": {"classification":"implementation_gap","reason":"需要补充布局回归测试"},
            "permissions": {"classification":"preserved","reason":"不需要扩大权限"},
            "decision_boundary": {"classification":"preserved","reason":"继续遵守用户确认门禁"}
        },
        "preserved_items": ["保留左侧项目导航"],
        "changed_items": ["将详情嵌入中心工作区"],
        "route_blueprints": {
            "implementation_correction": {"available":true,"unavailable_reason":null,"blueprint":correction_blueprint()},
            "current_demand_change": {"available":false,"unavailable_reason":"没有发现当前需求发生实质变化","domain_plan":null},
            "backlog": {"available":true,"unavailable_reason":null,"draft_demand":{"title":"后续优化工作台详情","raw_text":"将非阻断增强放入待办。"},"requires_correction_blueprint":correction_blueprint()},
            "new_demand": {"available":true,"unavailable_reason":null,"draft_demand":{"title":"独立的变更受理体验","raw_text":"在主壳层内设计独立详情能力。"},"requires_correction_blueprint":correction_blueprint()}
        },
        "missing_questions": []
    })
}

fn correction_blueprint() -> Value {
    json!({
        "replacement_story":{"title":"恢复三栏工作台详情","body":"把详情嵌入已确认的主壳层。","acceptance_criteria":["三栏同时可见"]},
        "replacement_task":{"title":"修正详情布局","body":"复用主壳层组件。","goal":"界面与确认原型一致","verification_commands":["npm test"]},
        "contract_scope":{"allowed_actions":["修改详情组件和测试"],"forbidden_actions":["替换主壳层"],"human_decision_points":["改变原始目标时询问用户"]}
    })
}
