mod support;

use std::os::unix::fs::symlink;

use axum::http::StatusCode;
use serde_json::json;

use support::acceptance::AcceptanceFixture;
use workbench_api::app::AppState;

const TOKEN: &str = "test-workbench-token";
const ORIGIN: &str = "http://127.0.0.1:5173";

#[tokio::test]
async fn startup_completes_an_installed_prepared_acceptance_intent() {
    let fixture = AcceptanceFixture::new(true);
    fixture
        .connection()
        .execute_batch(
            "CREATE TRIGGER fail_acceptance_commit
             BEFORE INSERT ON acceptance_records
             BEGIN SELECT RAISE(FAIL, 'injected acceptance commit failure'); END;",
        )
        .unwrap();

    let failed = fixture.post(json!({"decision": "accepted"})).await;

    assert_eq!(failed.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(fixture.count("acceptance_write_intents"), 1);
    assert_eq!(fixture.count("acceptance_records"), 0);
    assert_eq!(fixture.status("demands"), "awaiting_acceptance");
    fixture
        .connection()
        .execute_batch("DROP TRIGGER fail_acceptance_commit;")
        .unwrap();

    let state = AppState::new_reconciled(
        fixture.database(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
    )
    .unwrap();

    assert_eq!(state.recovery_report.acceptance_intents_completed, 1);
    assert_eq!(fixture.count("acceptance_write_intents"), 0);
    assert_eq!(fixture.count("acceptance_records"), 1);
    assert_eq!(fixture.count("knowledge_candidates"), 1);
    assert_eq!(fixture.status("demands"), "accepted");
}

#[tokio::test]
async fn retry_after_projection_install_failure_reuses_the_intent_ids() {
    let fixture = AcceptanceFixture::new(true);
    let acceptance_root = fixture.project_root.join(".ai-dev/acceptance");
    std::fs::create_dir_all(fixture.project_root.join(".ai-dev")).unwrap();
    std::fs::write(&acceptance_root, "blocks directory creation\n").unwrap();

    let failed = fixture.post(json!({"decision": "accepted"})).await;

    assert_eq!(failed.status, StatusCode::INTERNAL_SERVER_ERROR);
    let first_id: String = fixture
        .connection()
        .query_row(
            "SELECT acceptance_id FROM acceptance_write_intents",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let status: String = fixture
        .connection()
        .query_row("SELECT status FROM acceptance_write_intents", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(status, "failed");
    std::fs::remove_file(&acceptance_root).unwrap();

    let retried = fixture.post(json!({"decision": "accepted"})).await;

    assert_eq!(retried.status, StatusCode::OK, "{}", retried.body);
    assert_eq!(retried.body["id"], first_id);
    assert_eq!(fixture.count("acceptance_write_intents"), 0);
}

#[tokio::test]
async fn knowledge_projection_install_failure_removes_the_uncommitted_acceptance_projection() {
    let fixture = AcceptanceFixture::new(true);
    let knowledge_root = fixture.project_root.join(".ai-dev/knowledge");
    std::fs::create_dir_all(fixture.project_root.join(".ai-dev")).unwrap();
    std::fs::write(&knowledge_root, "blocks directory creation\n").unwrap();

    let failed = fixture.post(json!({"decision": "accepted"})).await;
    let acceptance_path: String = fixture
        .connection()
        .query_row(
            "SELECT json_extract(projection_json, '$.acceptance.path')
             FROM acceptance_write_intents",
            [],
            |row| row.get(0),
        )
        .unwrap();

    assert_eq!(failed.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(!fixture.project_root.join(acceptance_path).exists());
    assert_eq!(fixture.count("acceptance_records"), 0);
    assert_eq!(fixture.status("demands"), "awaiting_acceptance");
}

#[tokio::test]
async fn startup_reports_a_committed_acceptance_projection_integrity_issue() {
    let fixture = AcceptanceFixture::new(true);
    let accepted = fixture.post(json!({"decision": "accepted"})).await;
    let path: String = fixture
        .connection()
        .query_row("SELECT record_path FROM acceptance_records", [], |row| {
            row.get(0)
        })
        .unwrap();
    std::fs::remove_file(fixture.project_root.join(path)).unwrap();

    let state = AppState::new_reconciled(
        fixture.database(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
    )
    .unwrap();

    assert_eq!(accepted.status, StatusCode::OK);
    assert_eq!(state.recovery_report.acceptance_integrity_issues, 1);
    assert_eq!(fixture.status("demands"), "accepted");
}

#[tokio::test]
async fn startup_audits_historical_acceptance_against_its_own_run() {
    let fixture = AcceptanceFixture::new(true);
    let accepted = fixture
        .post(json!({
            "decision": "change_requested",
            "reason": "Adjust the edge behavior"
        }))
        .await;
    let path: String = fixture
        .connection()
        .query_row("SELECT record_path FROM acceptance_records", [], |row| {
            row.get(0)
        })
        .unwrap();
    fixture
        .connection()
        .execute(
            "INSERT INTO runs
             (id, task_id, loop_contract_id, source_snapshot_id, source_snapshot_hash,
              task_context_hash, adapter_kind, status, attempt)
             SELECT 'run_later', task_id, loop_contract_id, source_snapshot_id,
                    source_snapshot_hash, task_context_hash, adapter_kind, 'failed', attempt + 1
             FROM runs WHERE id = ?1",
            [fixture.run_id()],
        )
        .unwrap();

    let healthy = AppState::new_reconciled(
        fixture.database(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
    )
    .unwrap();
    std::fs::remove_file(fixture.project_root.join(path)).unwrap();
    let drifted = AppState::new_reconciled(
        fixture.database(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
    )
    .unwrap();

    assert_eq!(accepted.status, StatusCode::OK);
    assert_eq!(healthy.recovery_report.acceptance_integrity_issues, 0);
    assert_eq!(drifted.recovery_report.acceptance_integrity_issues, 1);
}

#[tokio::test]
async fn startup_reports_acceptance_database_payload_drift() {
    let fixture = AcceptanceFixture::new(true);
    let accepted = fixture
        .post(json!({
            "decision": "change_requested",
            "reason": "Adjust the edge behavior"
        }))
        .await;
    fixture
        .connection()
        .execute(
            "UPDATE acceptance_records SET reason = 'tampered database reason'",
            [],
        )
        .unwrap();

    let state = AppState::new_reconciled(
        fixture.database(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
    )
    .unwrap();

    assert_eq!(accepted.status, StatusCode::OK);
    assert_eq!(state.recovery_report.acceptance_integrity_issues, 1);
}

#[tokio::test]
async fn startup_reports_knowledge_candidate_database_payload_drift() {
    let fixture = AcceptanceFixture::new(true);
    let accepted = fixture.post(json!({"decision": "accepted"})).await;
    fixture
        .connection()
        .execute(
            "UPDATE knowledge_candidates SET body = 'tampered candidate body'",
            [],
        )
        .unwrap();

    let state = AppState::new_reconciled(
        fixture.database(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
    )
    .unwrap();

    assert_eq!(accepted.status, StatusCode::OK);
    assert_eq!(state.recovery_report.acceptance_integrity_issues, 1);
}

#[tokio::test]
async fn startup_rejects_an_installed_intent_when_source_evidence_drifted() {
    let fixture = AcceptanceFixture::new(true);
    fixture
        .connection()
        .execute_batch(
            "CREATE TRIGGER fail_acceptance_commit
             BEFORE INSERT ON acceptance_records
             BEGIN SELECT RAISE(FAIL, 'injected acceptance commit failure'); END;",
        )
        .unwrap();
    let failed = fixture.post(json!({"decision": "accepted"})).await;
    fixture
        .connection()
        .execute_batch("DROP TRIGGER fail_acceptance_commit;")
        .unwrap();
    std::fs::write(
        fixture
            .project_root
            .join(".ai-dev/evidence")
            .join(fixture.task_id())
            .join(fixture.run_id())
            .join("reviewer.md"),
        "tampered after intent preparation\n",
    )
    .unwrap();

    let state = AppState::new_reconciled(
        fixture.database(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
    )
    .unwrap();

    assert_eq!(failed.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(state.recovery_report.acceptance_intents_completed, 0);
    assert_eq!(state.recovery_report.acceptance_intents_failed, 1);
    assert_eq!(fixture.count("acceptance_records"), 0);
    assert_eq!(fixture.status("demands"), "awaiting_acceptance");
}

#[tokio::test]
async fn startup_removes_only_partial_uncommitted_projections() {
    let fixture = AcceptanceFixture::new(true);
    fixture
        .connection()
        .execute_batch(
            "CREATE TRIGGER fail_acceptance_commit
             BEFORE INSERT ON acceptance_records
             BEGIN SELECT RAISE(FAIL, 'injected acceptance commit failure'); END;",
        )
        .unwrap();
    let failed = fixture.post(json!({"decision": "accepted"})).await;
    fixture
        .connection()
        .execute_batch("DROP TRIGGER fail_acceptance_commit;")
        .unwrap();
    let (acceptance_path, knowledge_path): (String, String) = fixture
        .connection()
        .query_row(
            "SELECT json_extract(projection_json, '$.acceptance.path'),
                    json_extract(projection_json, '$.knowledge.path')
             FROM acceptance_write_intents",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    std::fs::remove_file(fixture.project_root.join(&knowledge_path)).unwrap();

    let state = AppState::new_reconciled(
        fixture.database(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
    )
    .unwrap();

    assert_eq!(failed.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(state.recovery_report.acceptance_intents_failed, 1);
    assert!(!fixture.project_root.join(acceptance_path).exists());
    assert!(!fixture.project_root.join(knowledge_path).exists());
    assert_eq!(fixture.count("acceptance_records"), 0);
}

#[tokio::test]
async fn startup_marks_a_semantically_incomplete_accepted_intent_failed() {
    let fixture = AcceptanceFixture::new(true);
    fixture
        .connection()
        .execute_batch(
            "CREATE TRIGGER fail_acceptance_commit
             BEFORE INSERT ON acceptance_records
             BEGIN SELECT RAISE(FAIL, 'injected acceptance commit failure'); END;",
        )
        .unwrap();
    let failed = fixture.post(json!({"decision": "accepted"})).await;
    fixture
        .connection()
        .execute_batch("DROP TRIGGER fail_acceptance_commit;")
        .unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE acceptance_write_intents
             SET knowledge_candidate_id = NULL,
                 projection_json = json_set(
                   json_remove(projection_json, '$.knowledge'),
                   '$.candidate_title', NULL,
                   '$.candidate_body', NULL
                 )",
            [],
        )
        .unwrap();

    let state = AppState::new_reconciled(
        fixture.database(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
    )
    .unwrap();

    assert_eq!(failed.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(state.recovery_report.acceptance_intents_failed, 1);
    assert_eq!(state.recovery_report.acceptance_intent_integrity_issues, 1);
    assert_eq!(fixture.count("acceptance_records"), 0);
    assert_eq!(fixture.status("demands"), "awaiting_acceptance");
}

#[tokio::test]
async fn startup_marks_an_intent_with_a_mismatched_frozen_run_id_failed() {
    let fixture = AcceptanceFixture::new(true);
    fixture
        .connection()
        .execute_batch(
            "CREATE TRIGGER fail_acceptance_commit
             BEFORE INSERT ON acceptance_records
             BEGIN SELECT RAISE(FAIL, 'injected acceptance commit failure'); END;",
        )
        .unwrap();
    let failed = fixture.post(json!({"decision": "accepted"})).await;
    fixture
        .connection()
        .execute_batch("DROP TRIGGER fail_acceptance_commit;")
        .unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE acceptance_write_intents
             SET expected_state_json = json_set(
               expected_state_json,
               '$.run_id',
               'run_not_the_intent_owner'
             )",
            [],
        )
        .unwrap();

    let state = AppState::new_reconciled(
        fixture.database(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
    )
    .unwrap();

    assert_eq!(failed.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(state.recovery_report.acceptance_intents_failed, 1);
    assert_eq!(state.recovery_report.acceptance_intent_integrity_issues, 1);
    assert_eq!(fixture.count("acceptance_records"), 0);
    assert_eq!(fixture.status("demands"), "awaiting_acceptance");
}

#[tokio::test]
async fn startup_never_follows_a_symlinked_acceptance_projection_even_when_hashes_match() {
    let fixture = AcceptanceFixture::new(true);
    fixture
        .connection()
        .execute_batch(
            "CREATE TRIGGER fail_acceptance_commit
             BEFORE INSERT ON acceptance_records
             BEGIN SELECT RAISE(FAIL, 'injected acceptance commit failure'); END;",
        )
        .unwrap();
    let failed = fixture.post(json!({"decision": "accepted"})).await;
    fixture
        .connection()
        .execute_batch("DROP TRIGGER fail_acceptance_commit;")
        .unwrap();
    let acceptance_path: String = fixture
        .connection()
        .query_row(
            "SELECT json_extract(projection_json, '$.acceptance.path')
             FROM acceptance_write_intents",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let acceptance_root = fixture.project_root.join(".ai-dev/acceptance");
    let relative_under_acceptance = std::path::Path::new(&acceptance_path)
        .strip_prefix(".ai-dev/acceptance")
        .unwrap();
    let product_root = fixture.project_root.join("src/acceptance-shadow");
    let product_file = product_root.join(relative_under_acceptance);
    std::fs::create_dir_all(product_file.parent().unwrap()).unwrap();
    std::fs::copy(fixture.project_root.join(&acceptance_path), &product_file).unwrap();
    std::fs::remove_dir_all(&acceptance_root).unwrap();
    symlink(&product_root, &acceptance_root).unwrap();

    let state = AppState::new_reconciled(
        fixture.database(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
    )
    .unwrap();

    assert_eq!(failed.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(state.recovery_report.acceptance_intents_completed, 0);
    assert_eq!(state.recovery_report.acceptance_intents_failed, 1);
    assert_eq!(state.recovery_report.acceptance_intent_integrity_issues, 1);
    assert_eq!(fixture.count("acceptance_records"), 0);
    assert_eq!(fixture.status("demands"), "awaiting_acceptance");
    assert!(product_file.is_file());
}
