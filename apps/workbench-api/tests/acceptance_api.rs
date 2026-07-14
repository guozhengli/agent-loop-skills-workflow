mod support;

use axum::http::StatusCode;
use serde_json::json;

use support::acceptance::AcceptanceFixture;

#[tokio::test]
async fn accepted_decision_records_projection_candidate_and_transition() {
    let fixture = AcceptanceFixture::new(true);

    let response = fixture.post(json!({"decision": "accepted"})).await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    assert_eq!(response.body["decision"], "accepted");
    assert_eq!(response.body["presentation"]["locale"], "zh-CN");
    assert!(response.body["presentation_acknowledgement_id"].is_string());
    assert!(response.body["knowledge_candidate_id"].is_string());
    assert_eq!(fixture.status("demands"), "accepted");
    assert_eq!(fixture.status("internal_tasks"), "passed");
    assert_eq!(fixture.status("runs"), "passed");
    assert_eq!(fixture.count("acceptance_records"), 1);
    assert_eq!(fixture.count("knowledge_candidates"), 1);
    assert_eq!(fixture.count("acceptance_write_intents"), 0);
    let acceptance_id = response.body["id"].as_str().unwrap();
    assert!(fixture
        .project_root
        .join(".ai-dev/acceptance")
        .join(&fixture.demand_id)
        .join(format!("{acceptance_id}.md"))
        .is_file());
    let acceptance_path: String = fixture
        .connection()
        .query_row("SELECT record_path FROM acceptance_records", [], |row| {
            row.get(0)
        })
        .unwrap();
    let acceptance = std::fs::read_to_string(fixture.project_root.join(acceptance_path)).unwrap();
    assert!(acceptance.contains("Presentation locale: `zh-CN`"));
    assert!(acceptance.contains("Presentation acknowledgement id:"));
    let candidate_path: String = fixture
        .connection()
        .query_row(
            "SELECT json_extract(metadata_json, '$.record_path')
             FROM knowledge_candidates",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let candidate = std::fs::read_to_string(fixture.project_root.join(candidate_path)).unwrap();
    assert!(candidate.contains("## Evidence References"));
    assert!(candidate.contains("manifest.json"));
    assert!(candidate.contains("change-summary.md"));
    assert!(candidate.contains("reviewer.md"));
}

#[tokio::test]
async fn accepted_candidate_uses_complete_reviewer_content_beyond_the_api_preview_limit() {
    let reviewer_summary = format!("full-review:{}", "x".repeat(300 * 1024));
    let fixture = AcceptanceFixture::new_with_reviewer_summary(true, &reviewer_summary);

    let response = fixture.post(json!({"decision": "accepted"})).await;
    let candidate_body: String = fixture
        .connection()
        .query_row("SELECT body FROM knowledge_candidates", [], |row| {
            row.get(0)
        })
        .unwrap();

    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    assert!(candidate_body.contains(&reviewer_summary));
}

#[tokio::test]
async fn change_requested_requires_a_trimmed_reason() {
    let fixture = AcceptanceFixture::new(true);

    let response = fixture
        .post(json!({"decision": "change_requested", "reason": "   "}))
        .await;

    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fixture.count("acceptance_records"), 0);
}

#[tokio::test]
async fn change_requested_preserves_run_and_evidence_but_changes_task_and_demand() {
    let fixture = AcceptanceFixture::new(true);

    let response = fixture
        .post(json!({"decision": "change_requested", "reason": "Adjust the edge behavior"}))
        .await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    assert_eq!(response.body["decision"], "change_requested");
    assert_eq!(response.body["reason"], "Adjust the edge behavior");
    assert!(response.body["knowledge_candidate_id"].is_null());
    assert_eq!(fixture.status("demands"), "change_requested");
    assert_eq!(fixture.status("internal_tasks"), "change_requested");
    assert_eq!(fixture.status("runs"), "passed");
    assert_eq!(fixture.count("knowledge_candidates"), 0);
    let acceptance_path: String = fixture
        .connection()
        .query_row("SELECT record_path FROM acceptance_records", [], |row| {
            row.get(0)
        })
        .unwrap();
    let acceptance = std::fs::read_to_string(fixture.project_root.join(acceptance_path)).unwrap();
    assert!(acceptance.contains("## Next Required Control-Plane Step"));
    assert!(acceptance.contains("Return this demand to Change Intake"));
}

#[tokio::test]
async fn acceptance_requires_exact_policy_acknowledgement() {
    let fixture = AcceptanceFixture::new(false);

    let response = fixture.post(json!({"decision": "accepted"})).await;

    assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.body);
    assert_eq!(fixture.count("acceptance_records"), 0);
}

#[tokio::test]
async fn acceptance_requires_exact_chinese_presentation_acknowledgement() {
    let fixture = AcceptanceFixture::new_with_acceptance_gates(
        true,
        false,
        "the change satisfies the confirmed contract",
    );

    let response = fixture.post(json!({"decision": "accepted"})).await;

    assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.body);
    assert_eq!(fixture.count("acceptance_records"), 0);
}

#[tokio::test]
async fn acceptance_rejects_tampered_completion_evidence() {
    let fixture = AcceptanceFixture::new(true);
    std::fs::write(
        fixture
            .project_root
            .join(".ai-dev/evidence")
            .join(fixture.task_id())
            .join(fixture.run_id())
            .join("reviewer.md"),
        "tampered\n",
    )
    .unwrap();

    let response = fixture.post(json!({"decision": "accepted"})).await;

    assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.body);
    assert_eq!(fixture.count("acceptance_records"), 0);
}

#[tokio::test]
async fn acceptance_rejects_a_run_that_is_no_longer_latest() {
    let fixture = AcceptanceFixture::new(true);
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

    let response = fixture.post(json!({"decision": "accepted"})).await;

    assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.body);
    assert_eq!(fixture.count("acceptance_records"), 0);
}

#[tokio::test]
async fn acceptance_rejects_wrong_task_or_demand_status() {
    let task_fixture = AcceptanceFixture::new(true);
    task_fixture
        .connection()
        .execute("UPDATE internal_tasks SET status = 'blocked'", [])
        .unwrap();
    let task_response = task_fixture.post(json!({"decision": "accepted"})).await;

    let demand_fixture = AcceptanceFixture::new(true);
    demand_fixture
        .connection()
        .execute("UPDATE demands SET status = 'blocked'", [])
        .unwrap();
    let demand_response = demand_fixture.post(json!({"decision": "accepted"})).await;

    assert_eq!(task_response.status, StatusCode::CONFLICT);
    assert_eq!(demand_response.status, StatusCode::CONFLICT);
    assert_eq!(task_fixture.count("acceptance_records"), 0);
    assert_eq!(demand_fixture.count("acceptance_records"), 0);
}

#[tokio::test]
async fn acceptance_rejects_a_stale_execution_binding() {
    let fixture = AcceptanceFixture::new(true);
    fixture
        .connection()
        .execute(
            "UPDATE runs SET source_snapshot_hash = 'stale-snapshot-hash' WHERE id = ?1",
            [fixture.run_id()],
        )
        .unwrap();

    let response = fixture.post(json!({"decision": "accepted"})).await;

    assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.body);
    assert_eq!(fixture.count("acceptance_records"), 0);
}

#[tokio::test]
async fn acceptance_rejects_missing_required_completion_artifacts() {
    for relative_path in [
        ".ai-dev/evidence/{task}/{run}/manifest.json",
        ".ai-dev/changes/{task}/{run}/change-summary.md",
        ".ai-dev/evidence/{task}/{run}/reviewer.md",
    ] {
        let fixture = AcceptanceFixture::new(true);
        let relative_path = relative_path
            .replace("{task}", fixture.task_id())
            .replace("{run}", fixture.run_id());
        std::fs::remove_file(fixture.project_root.join(relative_path)).unwrap();

        let response = fixture.post(json!({"decision": "accepted"})).await;

        assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.body);
        assert_eq!(fixture.count("acceptance_records"), 0);
    }
}

#[tokio::test]
async fn identical_acceptance_is_idempotent_and_conflicting_replay_is_rejected() {
    let fixture = AcceptanceFixture::new(true);
    let first = fixture.post(json!({"decision": "accepted"})).await;
    let second = fixture.post(json!({"decision": "accepted"})).await;
    let conflict = fixture
        .post(json!({"decision": "change_requested", "reason": "Different"}))
        .await;

    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(second.status, StatusCode::OK);
    assert_eq!(first.body["id"], second.body["id"]);
    assert_eq!(conflict.status, StatusCode::CONFLICT);
    assert_eq!(fixture.count("acceptance_records"), 1);
}

#[tokio::test]
async fn concurrent_identical_acceptance_requests_return_the_same_record() {
    let fixture = AcceptanceFixture::new(true);

    let (first, second) = tokio::join!(
        fixture.post(json!({"decision": "accepted"})),
        fixture.post(json!({"decision": "accepted"}))
    );

    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    assert_eq!(second.status, StatusCode::OK, "{}", second.body);
    assert_eq!(first.body["id"], second.body["id"]);
    assert_eq!(fixture.count("acceptance_records"), 1);
    assert_eq!(fixture.count("knowledge_candidates"), 1);
    assert_eq!(fixture.count("acceptance_write_intents"), 0);
}

#[tokio::test]
async fn identical_retry_rejects_a_missing_committed_knowledge_projection() {
    let fixture = AcceptanceFixture::new(true);
    let accepted = fixture.post(json!({"decision": "accepted"})).await;
    let candidate_path: String = fixture
        .connection()
        .query_row(
            "SELECT json_extract(metadata_json, '$.record_path')
             FROM knowledge_candidates",
            [],
            |row| row.get(0),
        )
        .unwrap();
    std::fs::remove_file(fixture.project_root.join(candidate_path)).unwrap();

    let retried = fixture.post(json!({"decision": "accepted"})).await;

    assert_eq!(accepted.status, StatusCode::OK);
    assert_eq!(retried.status, StatusCode::CONFLICT, "{}", retried.body);
    assert_eq!(fixture.count("acceptance_records"), 1);
}

#[tokio::test]
async fn identical_retry_returns_a_historical_record_after_a_later_run_exists() {
    let fixture = AcceptanceFixture::new(true);
    let first = fixture
        .post(json!({
            "decision": "change_requested",
            "reason": "Adjust the edge behavior"
        }))
        .await;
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

    let retried = fixture
        .post(json!({
            "decision": "change_requested",
            "reason": "Adjust the edge behavior"
        }))
        .await;

    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(retried.status, StatusCode::OK, "{}", retried.body);
    assert_eq!(first.body["id"], retried.body["id"]);
    assert_eq!(fixture.count("acceptance_records"), 1);
}
