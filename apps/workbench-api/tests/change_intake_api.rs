mod support;

use axum::http::StatusCode;
use serde_json::json;

use support::acceptance::AcceptanceFixture;
use workbench_api::db::repositories::{
    PolicyAcknowledgementRepository, PolicyPresentationAcknowledgementRepository,
};
use workbench_api::domain::ids::{AcceptanceId, ProjectId};
use workbench_api::policies::change_intake;
use workbench_api::policies::presentation::bundled_presentation;

#[tokio::test]
async fn start_get_and_clarification_endpoints_return_a_recoverable_aggregate() {
    let fixture = AcceptanceFixture::new(true);
    let acceptance_id = request_changes(&fixture).await;
    acknowledge_change_intake(&fixture, &acceptance_id);

    let started = fixture
        .post_uri(
            &format!("/api/acceptance-records/{acceptance_id}/change-intakes"),
            json!({}),
        )
        .await;

    assert_eq!(started.status, StatusCode::CREATED, "{}", started.body);
    let intake_id = started.body["session"]["id"].as_str().unwrap();
    assert_eq!(started.body["session"]["status"], "created");
    assert_eq!(started.body["questions"].as_array().unwrap().len(), 6);
    assert_eq!(started.body["interactions"], json!([]));
    assert!(started.body["current_proposal"].is_null());
    assert!(started.body["confirmation"].is_null());
    assert!(started.body["materialization_intent"].is_null());
    assert!(started.body["record"].is_null());
    assert_eq!(started.body["integrity"]["context_current"], true);
    assert_eq!(started.body["execution_allowed"], false);

    let interaction = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/interactions"),
            json!({
                "field": "change_reason",
                "answer": "需要恢复最初确认的三栏工程工作台。"
            }),
        )
        .await;

    assert_eq!(interaction.status, StatusCode::OK, "{}", interaction.body);
    assert_eq!(interaction.body["session"]["status"], "clarifying");
    assert_eq!(
        interaction.body["interactions"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        interaction.body["questions"][0]["answer"],
        "需要恢复最初确认的三栏工程工作台。"
    );
    assert_eq!(interaction.body["questions"][0]["answered"], true);

    let reloaded = fixture
        .get_uri(&format!("/api/change-intakes/{intake_id}"))
        .await;

    assert_eq!(reloaded.status, StatusCode::OK, "{}", reloaded.body);
    assert_eq!(reloaded.body, interaction.body);
}

#[tokio::test]
async fn acceptance_entry_reports_no_session_then_recovers_the_existing_intake() {
    let fixture = AcceptanceFixture::new(true);
    let acceptance_id = request_changes(&fixture).await;
    acknowledge_change_intake(&fixture, &acceptance_id);

    let missing = fixture
        .get_uri(&format!(
            "/api/acceptance-records/{acceptance_id}/change-intakes"
        ))
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND, "{}", missing.body);
    assert_eq!(missing.body["code"], "change_intake_not_found");

    let started = fixture
        .post_uri(
            &format!("/api/acceptance-records/{acceptance_id}/change-intakes"),
            json!({}),
        )
        .await;
    assert_eq!(started.status, StatusCode::CREATED, "{}", started.body);

    let recovered = fixture
        .get_uri(&format!(
            "/api/acceptance-records/{acceptance_id}/change-intakes"
        ))
        .await;
    assert_eq!(recovered.status, StatusCode::OK, "{}", recovered.body);
    assert_eq!(recovered.body, started.body);
}

#[tokio::test]
async fn change_intake_api_returns_stable_machine_error_codes() {
    let missing = AcceptanceFixture::new(true);
    let response = missing
        .post_uri(
            "/api/acceptance-records/acceptance_missing/change-intakes",
            json!({}),
        )
        .await;
    assert_eq!(response.status, StatusCode::NOT_FOUND);
    assert_eq!(response.body["code"], "change_intake_not_found");

    let unacknowledged = AcceptanceFixture::new(true);
    let acceptance_id = request_changes(&unacknowledged).await;
    let response = unacknowledged
        .post_uri(
            &format!("/api/acceptance-records/{acceptance_id}/change-intakes"),
            json!({}),
        )
        .await;
    assert_eq!(response.status, StatusCode::CONFLICT);
    assert_eq!(
        response.body["code"],
        "change_intake_machine_policy_not_acknowledged"
    );

    let fixture = AcceptanceFixture::new(true);
    let acceptance_id = request_changes(&fixture).await;
    acknowledge_change_intake(&fixture, &acceptance_id);
    let started = fixture
        .post_uri(
            &format!("/api/acceptance-records/{acceptance_id}/change-intakes"),
            json!({}),
        )
        .await;
    let intake_id = started.body["session"]["id"].as_str().unwrap();
    let response = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/interactions"),
            json!({"field": "unknown_field", "answer": "无效字段"}),
        )
        .await;
    assert_eq!(response.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        response.body["code"],
        "change_intake_invalid_clarification_field"
    );
}

async fn request_changes(fixture: &AcceptanceFixture) -> String {
    fixture
        .post(json!({
            "decision": "change_requested",
            "reason": "需要恢复最初确认的三栏工程工作台"
        }))
        .await
        .body["id"]
        .as_str()
        .unwrap()
        .to_string()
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
