mod support;

use axum::http::StatusCode;
use serde_json::json;

use support::acceptance::AcceptanceFixture;
use workbench_api::app::AppState;

const TOKEN: &str = "test-workbench-token";
const ORIGIN: &str = "http://127.0.0.1:5173";

#[tokio::test]
async fn accepted_candidate_is_linked_and_positive_feedback_trusts_it() {
    let fixture = AcceptanceFixture::new(true);
    let candidate_id = fixture.accept().await;

    let response = fixture
        .post_feedback(&candidate_id, json!({"value": 1, "note": "Useful"}))
        .await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    assert_eq!(response.body["candidate"]["id"], candidate_id);
    assert_eq!(response.body["candidate"]["status"], "trusted");
    assert_eq!(response.body["candidate"]["source_kind"], "acceptance");
    assert_eq!(
        response.body["candidate"]["metadata"]["run_id"],
        fixture.run_id()
    );
    assert!(response.body["candidate"]["metadata"]["acceptance_id"].is_string());
    assert_eq!(response.body["feedback"]["value"], 1);
    assert_eq!(response.body["feedback"]["note"], "Useful");
    assert_eq!(fixture.count("knowledge_candidates"), 1);
    assert_eq!(fixture.count("feedback"), 1);
}

#[tokio::test]
async fn acceptance_remains_idempotent_after_knowledge_feedback() {
    let fixture = AcceptanceFixture::new(true);
    let first_acceptance = fixture.post(json!({"decision": "accepted"})).await;
    let candidate_id = first_acceptance.body["knowledge_candidate_id"]
        .as_str()
        .unwrap();
    let feedback = fixture
        .post_feedback(candidate_id, json!({"value": 1, "note": "Useful"}))
        .await;

    let repeated_acceptance = fixture.post(json!({"decision": "accepted"})).await;

    assert_eq!(feedback.status, StatusCode::OK);
    assert_eq!(repeated_acceptance.status, StatusCode::OK);
    assert_eq!(first_acceptance.body["id"], repeated_acceptance.body["id"]);
}

#[tokio::test]
async fn negative_feedback_rejects_the_candidate() {
    let fixture = AcceptanceFixture::new(true);
    let candidate_id = fixture.accept().await;

    let response = fixture
        .post_feedback(&candidate_id, json!({"value": -1}))
        .await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    assert_eq!(response.body["candidate"]["status"], "rejected");
    assert_eq!(response.body["feedback"]["value"], -1);
}

#[tokio::test]
async fn feedback_requires_plus_or_minus_one() {
    let fixture = AcceptanceFixture::new(true);
    let candidate_id = fixture.accept().await;

    let response = fixture
        .post_feedback(&candidate_id, json!({"value": 0}))
        .await;

    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fixture.count("feedback"), 0);
}

#[tokio::test]
async fn feedback_rejects_a_candidate_not_created_by_acceptance() {
    let fixture = AcceptanceFixture::new(true);
    fixture
        .connection()
        .execute(
            "INSERT INTO knowledge_candidates
             (id, project_id, title, body, status, source_kind)
             SELECT 'knowledge_unlinked', id, 'Unlinked', 'No acceptance source',
                    'suggested', 'manual'
             FROM projects LIMIT 1",
            [],
        )
        .unwrap();

    let response = fixture
        .post_feedback("knowledge_unlinked", json!({"value": 1}))
        .await;

    assert_eq!(response.status, StatusCode::CONFLICT);
    assert_eq!(fixture.count("feedback"), 0);
}

#[tokio::test]
async fn identical_feedback_is_idempotent_and_any_conflicting_replay_is_rejected() {
    let fixture = AcceptanceFixture::new(true);
    let candidate_id = fixture.accept().await;
    let first = fixture
        .post_feedback(&candidate_id, json!({"value": 1, "note": "Useful"}))
        .await;
    let repeated = fixture
        .post_feedback(&candidate_id, json!({"value": 1, "note": "Useful"}))
        .await;
    let conflicting_value = fixture
        .post_feedback(&candidate_id, json!({"value": -1, "note": "Useful"}))
        .await;
    let conflicting_note = fixture
        .post_feedback(&candidate_id, json!({"value": 1, "note": "Different"}))
        .await;

    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(repeated.status, StatusCode::OK);
    assert_eq!(
        first.body["feedback"]["id"],
        repeated.body["feedback"]["id"]
    );
    assert_eq!(conflicting_value.status, StatusCode::CONFLICT);
    assert_eq!(conflicting_note.status, StatusCode::CONFLICT);
    assert_eq!(fixture.count("feedback"), 1);
}

#[tokio::test]
async fn concurrent_identical_feedback_requests_return_the_same_record() {
    let fixture = AcceptanceFixture::new(true);
    let candidate_id = fixture.accept().await;

    let (first, second) = tokio::join!(
        fixture.post_feedback(&candidate_id, json!({"value": 1, "note": "Useful"})),
        fixture.post_feedback(&candidate_id, json!({"value": 1, "note": "Useful"}))
    );

    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    assert_eq!(second.status, StatusCode::OK, "{}", second.body);
    assert_eq!(first.body["feedback"]["id"], second.body["feedback"]["id"]);
    assert_eq!(fixture.count("feedback"), 1);
    assert_eq!(fixture.status("knowledge_candidates"), "trusted");
}

#[tokio::test]
async fn feedback_appends_one_audit_section_without_rewriting_the_base_projection() {
    let fixture = AcceptanceFixture::new(true);
    let candidate_id = fixture.accept().await;
    let path = candidate_path(&fixture);
    let before = std::fs::read(&path).unwrap();

    let first = fixture
        .post_feedback(&candidate_id, json!({"value": 1, "note": "Useful"}))
        .await;
    let after_first = std::fs::read(&path).unwrap();
    let repeated = fixture
        .post_feedback(&candidate_id, json!({"value": 1, "note": "Useful"}))
        .await;
    let after_repeated = std::fs::read(&path).unwrap();

    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(repeated.status, StatusCode::OK);
    assert!(after_first.starts_with(&before));
    assert_eq!(after_first, after_repeated);
    assert_eq!(
        String::from_utf8(after_first)
            .unwrap()
            .matches("## Feedback")
            .count(),
        1
    );
}

#[tokio::test]
async fn database_failure_restores_exact_candidate_bytes() {
    let fixture = AcceptanceFixture::new(true);
    let candidate_id = fixture.accept().await;
    let path = candidate_path(&fixture);
    let before = std::fs::read(&path).unwrap();
    fixture
        .connection()
        .execute_batch(
            "CREATE TRIGGER fail_feedback_insert
             BEFORE INSERT ON feedback
             BEGIN SELECT RAISE(FAIL, 'injected feedback failure'); END;",
        )
        .unwrap();

    let response = fixture
        .post_feedback(&candidate_id, json!({"value": 1, "note": "Useful"}))
        .await;

    assert_eq!(response.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(std::fs::read(path).unwrap(), before);
    assert_eq!(fixture.count("feedback"), 0);
    assert_eq!(fixture.status("knowledge_candidates"), "suggested");
}

#[tokio::test]
async fn feedback_rejects_a_tampered_candidate_projection_without_overwriting_it() {
    let fixture = AcceptanceFixture::new(true);
    let candidate_id = fixture.accept().await;
    let path = candidate_path(&fixture);
    std::fs::write(&path, "tampered candidate\n").unwrap();

    let response = fixture
        .post_feedback(&candidate_id, json!({"value": 1, "note": "Useful"}))
        .await;

    assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.body);
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "tampered candidate\n"
    );
    assert_eq!(fixture.count("feedback"), 0);
    assert_eq!(fixture.status("knowledge_candidates"), "suggested");
}

#[tokio::test]
async fn startup_reports_feedback_row_or_file_mismatch_as_an_integrity_blocker() {
    let fixture = AcceptanceFixture::new(true);
    let candidate_id = fixture.accept().await;
    let recorded = fixture
        .post_feedback(&candidate_id, json!({"value": 1, "note": "Useful"}))
        .await;
    fixture
        .connection()
        .execute("UPDATE feedback SET value = -1", [])
        .unwrap();

    let state = AppState::new_reconciled(
        fixture.database(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
    )
    .unwrap();

    assert_eq!(recorded.status, StatusCode::OK);
    assert_eq!(state.recovery_report.acceptance_integrity_issues, 1);
}

#[tokio::test]
async fn startup_reports_an_uncommitted_feedback_append_without_rewriting_it() {
    let fixture = AcceptanceFixture::new(true);
    fixture.accept().await;
    let path = candidate_path(&fixture);
    let base = std::fs::read(&path).unwrap();
    let uncommitted = workbench_api::ai_dev_fs::knowledge::append_feedback(
        &base,
        &workbench_api::ai_dev_fs::knowledge::KnowledgeFeedbackProjection {
            feedback_id: "feedback_uncommitted",
            candidate_id: &fixture
                .connection()
                .query_row("SELECT id FROM knowledge_candidates", [], |row| {
                    row.get::<_, String>(0)
                })
                .unwrap(),
            value: 1,
            note: Some("Not committed"),
            created_at: "2026-07-13 00:00:00",
        },
    );
    std::fs::write(&path, &uncommitted).unwrap();

    let state = AppState::new_reconciled(
        fixture.database(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
    )
    .unwrap();

    assert_eq!(state.recovery_report.acceptance_integrity_issues, 1);
    assert_eq!(std::fs::read(path).unwrap(), uncommitted);
    assert_eq!(fixture.count("feedback"), 0);
    assert_eq!(fixture.status("knowledge_candidates"), "suggested");
}

#[tokio::test]
async fn startup_does_not_repair_an_arbitrary_candidate_append() {
    let fixture = AcceptanceFixture::new(true);
    fixture.accept().await;
    let path = candidate_path(&fixture);
    let mut tampered = std::fs::read(&path).unwrap();
    tampered.extend_from_slice(b"\n## Feedback\n\nnot a valid deterministic section\n");
    std::fs::write(&path, &tampered).unwrap();

    let state = AppState::new_reconciled(
        fixture.database(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
    )
    .unwrap();

    assert_eq!(state.recovery_report.acceptance_integrity_issues, 1);
    assert_eq!(std::fs::read(path).unwrap(), tampered);
}

#[tokio::test]
async fn identical_replay_rejects_an_orphaned_candidate_feedback_chain() {
    let fixture = AcceptanceFixture::new(true);
    let candidate_id = fixture.accept().await;
    let first = fixture
        .post_feedback(&candidate_id, json!({"value": 1, "note": "Useful"}))
        .await;
    fixture
        .connection()
        .execute("DELETE FROM acceptance_records", [])
        .unwrap();

    let replay = fixture
        .post_feedback(&candidate_id, json!({"value": 1, "note": "Useful"}))
        .await;
    let state = AppState::new_reconciled(
        fixture.database(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
    )
    .unwrap();

    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(replay.status, StatusCode::CONFLICT, "{}", replay.body);
    assert_eq!(state.recovery_report.acceptance_integrity_issues, 1);
}

#[tokio::test]
async fn invalid_persisted_feedback_value_is_an_integrity_blocker_everywhere() {
    let fixture = AcceptanceFixture::new(true);
    let candidate_id = fixture.accept().await;
    let recorded = fixture
        .post_feedback(&candidate_id, json!({"value": 1, "note": "Useful"}))
        .await;
    fixture
        .connection()
        .execute("UPDATE feedback SET value = 0", [])
        .unwrap();

    let state = AppState::new_reconciled(
        fixture.database(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
    )
    .unwrap();
    let evidence =
        workbench_api::services::evidence_service::EvidenceService::new(fixture.database())
            .task_evidence(&workbench_api::domain::ids::TaskId::new(fixture.task_id()))
            .unwrap();

    assert_eq!(recorded.status, StatusCode::OK);
    assert_eq!(state.recovery_report.acceptance_integrity_issues, 1);
    assert_eq!(evidence.knowledge_candidate_integrity.status, "invalid");
}

#[tokio::test]
async fn a_candidate_cannot_leave_suggested_without_an_immutable_feedback_row() {
    let fixture = AcceptanceFixture::new(true);
    fixture.accept().await;
    fixture
        .connection()
        .execute("UPDATE knowledge_candidates SET status = 'trusted'", [])
        .unwrap();

    let state = AppState::new_reconciled(
        fixture.database(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
    )
    .unwrap();

    assert_eq!(state.recovery_report.acceptance_integrity_issues, 1);
}

fn candidate_path(fixture: &AcceptanceFixture) -> std::path::PathBuf {
    let relative: String = fixture
        .connection()
        .query_row(
            "SELECT json_extract(metadata_json, '$.record_path') FROM knowledge_candidates",
            [],
            |row| row.get(0),
        )
        .unwrap();
    fixture.project_root.join(relative)
}
