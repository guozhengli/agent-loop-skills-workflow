mod support;

use axum::http::StatusCode;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs;

use support::change_intake::{confirmed_intake, fixture};
use workbench_api::db::repositories::ChangeIntakeRepository;
use workbench_api::domain::change_intake::MaterializationIntentStatus;
use workbench_api::domain::ids::ChangeIntakeSessionId;

#[tokio::test]
async fn materialize_prepares_deterministic_owned_outputs_and_commits_once() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;

    let first = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/materialize"),
            json!({}),
        )
        .await;

    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    assert_eq!(first.body["session"]["status"], "completed");
    assert_eq!(first.body["materialization_intent"]["status"], "committed");
    assert_eq!(fixture.count("change_intake_records"), 1);

    let repository = ChangeIntakeRepository::new(fixture.database());
    let intent = repository
        .find_materialization_intent_for_session(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap()
        .unwrap();
    let record = repository
        .find_record_for_session(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap()
        .unwrap();
    assert_eq!(intent.status, MaterializationIntentStatus::Committed);
    assert_eq!(
        intent.installed_hashes.as_ref().unwrap()[&record.record_path],
        record.record_hash
    );
    assert_eq!(intent.output_ids["record_id"], record.id.as_str());
    assert_eq!(intent.expected_state["output_refs"], record.output_refs);
    assert_eq!(intent.owned_paths, vec![record.record_path.clone()]);
    assert!(intent
        .owned_paths
        .iter()
        .all(|path| path.starts_with(&format!(
            ".ai-dev/change-intake/{}/{intake_id}/",
            fixture.demand_id
        ))));
    for forbidden in [
        "acceptance",
        "runs",
        "evidence",
        "source-of-truth-snapshots",
    ] {
        assert!(intent
            .owned_paths
            .iter()
            .all(|path| !path.contains(forbidden)));
    }

    let bytes = fs::read(fixture.project_root.join(&record.record_path)).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("record_hash"));
    assert_eq!(record.record_hash, sha256(&bytes));
    assert_eq!(record.output_refs, intent.output_ids);

    let second = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/materialize"),
            json!({}),
        )
        .await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.body);
    assert_eq!(second.body["record"], first.body["record"]);
    assert_eq!(fixture.count("change_intake_records"), 1);
}

#[tokio::test]
async fn retry_reuses_prepared_ids_after_a_failed_integrity_check() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;

    let prepared =
        workbench_api::services::change_intake_materializer::ChangeIntakeMaterializer::new(
            fixture.database(),
        )
        .prepare(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap();
    let original_ids = prepared.output_ids.clone();
    let record_path = fixture.project_root.join(&prepared.owned_paths[0]);
    fs::create_dir_all(record_path.parent().unwrap()).unwrap();
    fs::write(&record_path, b"user-owned mismatch").unwrap();

    let failed = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/materialize"),
            json!({}),
        )
        .await;
    assert_eq!(failed.status, StatusCode::CONFLICT, "{}", failed.body);
    assert_eq!(failed.body["code"], "change_intake_materialization_failed");
    assert_eq!(fs::read(&record_path).unwrap(), b"user-owned mismatch");

    fs::remove_file(&record_path).unwrap();
    let retried = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/retry-materialization"),
            json!({}),
        )
        .await;
    assert_eq!(retried.status, StatusCode::OK, "{}", retried.body);
    assert_eq!(retried.body["session"]["status"], "completed");

    let intent = ChangeIntakeRepository::new(fixture.database())
        .find_materialization_intent_for_session(&ChangeIntakeSessionId::new(intake_id))
        .unwrap()
        .unwrap();
    assert_eq!(intent.output_ids, original_ids);
    assert_eq!(intent.attempt_count, 1);
}

#[tokio::test]
async fn materialize_rejects_an_intent_with_a_different_subject() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let prepared =
        workbench_api::services::change_intake_materializer::ChangeIntakeMaterializer::new(
            fixture.database(),
        )
        .prepare(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE change_intake_materialization_intents
             SET subject_hash = 'different-subject' WHERE id = ?1",
            [prepared.id.as_str()],
        )
        .unwrap();

    let response = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/materialize"),
            json!({}),
        )
        .await;

    assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.body);
    assert_eq!(
        response.body["code"],
        "change_intake_materialization_conflict"
    );
    assert_eq!(fixture.count("change_intake_records"), 0);
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
