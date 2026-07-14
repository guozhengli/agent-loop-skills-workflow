mod support;

use axum::http::StatusCode;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use support::change_intake::{confirmed_intake, fixture};
use workbench_api::db::repositories::ChangeIntakeRepository;
use workbench_api::domain::change_intake::MaterializationIntentStatus;
use workbench_api::domain::ids::ChangeIntakeSessionId;
use workbench_api::services::change_intake_materializer::{
    ChangeIntakeMaterializationHooks, ChangeIntakeMaterializer, ChangeIntakeMaterializerError,
};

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
    assert_eq!(intent.owned_paths[0], record.record_path);
    assert_eq!(
        intent.owned_paths[1],
        format!("{}.{}.tmp", record.record_path, intent.id)
    );
    assert!(intent.owned_paths.iter().all(|path| {
        path.starts_with(&format!(
            ".ai-dev/change-intake/{}/{intake_id}/",
            fixture.demand_id
        )) || path.starts_with(".ai-dev/tasks/")
            || path.starts_with(".ai-dev/loop-contracts/")
    }));
    assert!(intent
        .owned_paths
        .chunks_exact(2)
        .all(|pair| pair[1] == format!("{}.{}.tmp", pair[0], intent.id)));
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

#[tokio::test]
async fn first_materialization_canonical_failure_persists_a_failed_intent() {
    for mutation in [
        FirstCanonicalMutation::ProposalHash,
        FirstCanonicalMutation::SubjectHash,
    ] {
        let fixture = fixture();
        let intake_id = confirmed_intake(&fixture).await;
        let session_id = ChangeIntakeSessionId::new(&intake_id);
        match mutation {
            FirstCanonicalMutation::ProposalHash => fixture
                .connection()
                .execute(
                    "UPDATE change_intake_proposals SET proposal_hash = 'tampered-first-hash'
                     WHERE session_id = ?1",
                    [intake_id.as_str()],
                )
                .unwrap(),
            FirstCanonicalMutation::SubjectHash => fixture
                .connection()
                .execute(
                    "UPDATE change_intake_confirmations SET subject_hash = 'tampered-first-subject'
                     WHERE session_id = ?1",
                    [intake_id.as_str()],
                )
                .unwrap(),
        };

        let result = ChangeIntakeMaterializer::new(fixture.database()).materialize(&session_id);

        assert!(matches!(
            result,
            Err(ChangeIntakeMaterializerError::Integrity(_))
                | Err(ChangeIntakeMaterializerError::Conflict)
        ));
        let repository = ChangeIntakeRepository::new(fixture.database());
        let intent = repository
            .find_materialization_intent_for_session(&session_id)
            .unwrap()
            .expect("canonical failure must leave an owned intent");
        assert_eq!(intent.status, MaterializationIntentStatus::Failed);
        assert_eq!(
            repository
                .find_session(&session_id)
                .unwrap()
                .unwrap()
                .status,
            workbench_api::domain::change_intake::ChangeIntakeStatus::MaterializationFailed
        );
    }
}

#[tokio::test]
async fn materialize_rejects_a_self_consistent_tampered_intent_projection() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let prepared =
        workbench_api::services::change_intake_materializer::ChangeIntakeMaterializer::new(
            fixture.database(),
        )
        .prepare(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap();
    let original_proposal_hash = prepared.expected_state["record"]["proposal_hash"]
        .as_str()
        .unwrap();
    let mut expected_state = prepared.expected_state.clone();
    expected_state["record"]["proposal_hash"] = json!("tampered-proposal-hash");
    let mut projection = prepared.projection.clone();
    let bytes = projection["files"][0]["bytes"]
        .as_str()
        .unwrap()
        .replace(original_proposal_hash, "tampered-proposal-hash");
    let hash = sha256(bytes.as_bytes());
    expected_state["record"]["record_hash"] = json!(hash);
    projection["files"][0]["bytes"] = json!(bytes);
    projection["files"][0]["sha256"] = json!(hash);
    fixture
        .connection()
        .execute(
            "UPDATE change_intake_materialization_intents
             SET expected_state_json = ?1, projection_json = ?2
             WHERE id = ?3",
            rusqlite::params![
                serde_json::to_string(&expected_state).unwrap(),
                serde_json::to_string(&projection).unwrap(),
                prepared.id.as_str(),
            ],
        )
        .unwrap();

    let response = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/materialize"),
            json!({}),
        )
        .await;

    assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.body);
    assert_eq!(fixture.count("change_intake_records"), 0);
}

#[tokio::test]
async fn materialize_recomputes_the_confirmation_subject_hash() {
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
            "UPDATE change_intake_confirmations SET subject_hash = 'tampered-subject'
             WHERE id = ?1",
            [prepared.confirmation_id.as_str()],
        )
        .unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE change_intake_materialization_intents SET subject_hash = 'tampered-subject'
             WHERE id = ?1",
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
    assert_eq!(fixture.count("change_intake_records"), 0);
}

#[tokio::test]
async fn materialize_rejects_installed_hashes_that_do_not_exactly_match_projection() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let prepared =
        workbench_api::services::change_intake_materializer::ChangeIntakeMaterializer::new(
            fixture.database(),
        )
        .prepare(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap();
    let record_path = fixture.project_root.join(&prepared.owned_paths[0]);
    fs::create_dir_all(record_path.parent().unwrap()).unwrap();
    fs::write(
        &record_path,
        prepared.projection["files"][0]["bytes"]
            .as_str()
            .unwrap()
            .as_bytes(),
    )
    .unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE change_intake_materialization_intents
             SET status = 'files_installed', installed_hashes_json = '{\"unexpected\":\"hash\"}'
             WHERE id = ?1",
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
    assert_eq!(fixture.count("change_intake_records"), 0);
}

#[tokio::test]
async fn materialize_does_not_commit_when_the_file_changes_after_audit() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let prepared = ChangeIntakeMaterializer::new(fixture.database())
        .prepare(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap();
    let hooks = Arc::new(ReplaceAfterAudit {
        path: fixture.project_root.join(&prepared.owned_paths[0]),
    });

    let result = ChangeIntakeMaterializer::with_hooks(fixture.database(), hooks)
        .materialize(&ChangeIntakeSessionId::new(intake_id));

    assert!(matches!(
        result,
        Err(ChangeIntakeMaterializerError::Integrity(_))
            | Err(ChangeIntakeMaterializerError::Conflict)
    ));
    assert_eq!(fixture.count("change_intake_records"), 0);
}

#[tokio::test]
async fn materialize_does_not_commit_when_confirmation_snapshot_changes_after_audit() {
    for mutation in [
        ConfirmationMutation::ProposalHash,
        ConfirmationMutation::RecommendedRoute,
        ConfirmationMutation::OverrideReason,
        ConfirmationMutation::Disposition,
        ConfirmationMutation::SelectedBlueprint,
    ] {
        let fixture = fixture();
        let intake_id = confirmed_intake(&fixture).await;
        ChangeIntakeMaterializer::new(fixture.database())
            .prepare(&ChangeIntakeSessionId::new(&intake_id))
            .unwrap();
        let hooks = Arc::new(MutateConfirmationAfterAudit {
            database_path: fixture.database_path(),
            mutation,
        });

        let result = ChangeIntakeMaterializer::with_hooks(fixture.database(), hooks)
            .materialize(&ChangeIntakeSessionId::new(intake_id));

        assert!(
            matches!(
                result,
                Err(ChangeIntakeMaterializerError::Integrity(_))
                    | Err(ChangeIntakeMaterializerError::Conflict)
            ),
            "mutation {mutation:?} unexpectedly committed: {result:?}"
        );
        assert_eq!(fixture.count("change_intake_records"), 0);
    }
}

#[tokio::test]
async fn completed_recovery_seals_a_confirmation_mismatch_as_a_durable_blocker() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let session_id = ChangeIntakeSessionId::new(&intake_id);
    let materializer = ChangeIntakeMaterializer::new(fixture.database());
    materializer.materialize(&session_id).unwrap();
    let repository = ChangeIntakeRepository::new(fixture.database());
    let committed = repository
        .find_materialization_intent_for_session(&session_id)
        .unwrap()
        .unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE change_intake_materialization_intents
             SET status = 'files_installed', state_revision = state_revision + 1
             WHERE id = ?1",
            [committed.id.as_str()],
        )
        .unwrap();
    let hooks = Arc::new(MutateConfirmationBeforeSeal {
        database_path: fixture.database_path(),
    });

    let result =
        ChangeIntakeMaterializer::with_hooks(fixture.database(), hooks).materialize(&session_id);

    assert!(matches!(
        result,
        Err(ChangeIntakeMaterializerError::Integrity(_))
            | Err(ChangeIntakeMaterializerError::Conflict)
    ));
    let retained = repository
        .find_materialization_intent(&committed.id)
        .unwrap()
        .unwrap();
    assert_eq!(retained.status, MaterializationIntentStatus::Committed);
    let session = repository.find_session(&session_id).unwrap().unwrap();
    assert_eq!(
        session.status,
        workbench_api::domain::change_intake::ChangeIntakeStatus::Completed
    );
    assert!(session.blocked_reason.is_some());
    assert_eq!(fixture.count("change_intake_records"), 1);
}

#[tokio::test]
async fn stale_revision_during_claim_is_a_conflict_not_in_progress() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    ChangeIntakeMaterializer::new(fixture.database())
        .prepare(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap();
    let hooks = Arc::new(BumpRevisionBeforeClaim {
        database_path: fixture.database_path(),
    });

    let result = ChangeIntakeMaterializer::with_hooks(fixture.database(), hooks)
        .materialize(&ChangeIntakeSessionId::new(intake_id));

    assert!(matches!(
        result,
        Err(ChangeIntakeMaterializerError::Conflict)
    ));
    assert_eq!(fixture.count("change_intake_records"), 0);
}

#[tokio::test]
async fn prepared_intent_persists_a_deterministic_owned_temp_path() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;

    let prepared = ChangeIntakeMaterializer::new(fixture.database())
        .prepare(&ChangeIntakeSessionId::new(intake_id))
        .unwrap();

    assert_eq!(prepared.owned_paths.len(), 14);
    assert!(prepared
        .owned_paths
        .chunks_exact(2)
        .all(|pair| pair[1] == format!("{}.{}.tmp", pair[0], prepared.id)));
}

#[tokio::test]
async fn files_installed_recovery_cleans_only_the_owned_deterministic_temp() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let prepared = ChangeIntakeMaterializer::new(fixture.database())
        .prepare(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap();
    let temp_path = fixture.project_root.join(&prepared.owned_paths[1]);
    let mut installed_hashes = serde_json::Map::new();
    for file in prepared.projection["files"].as_array().unwrap() {
        let relative_path = file["path"].as_str().unwrap();
        let final_path = fixture.project_root.join(relative_path);
        fs::create_dir_all(final_path.parent().unwrap()).unwrap();
        fs::write(&final_path, file["bytes"].as_str().unwrap().as_bytes()).unwrap();
        installed_hashes.insert(relative_path.to_string(), file["sha256"].clone());
    }
    fs::write(&temp_path, b"owned interrupted write").unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE change_intake_materialization_intents
             SET status = 'files_installed', installed_hashes_json = ?1
             WHERE id = ?2",
            rusqlite::params![
                serde_json::to_string(&serde_json::Value::Object(installed_hashes)).unwrap(),
                prepared.id.as_str(),
            ],
        )
        .unwrap();

    let result = ChangeIntakeMaterializer::new(fixture.database())
        .materialize(&ChangeIntakeSessionId::new(intake_id));

    assert!(result.is_ok());
    assert!(!temp_path.exists());
    assert!(prepared.projection["files"]
        .as_array()
        .unwrap()
        .iter()
        .all(|file| {
            fixture
                .project_root
                .join(file["path"].as_str().unwrap())
                .is_file()
        }));
}

#[tokio::test]
async fn materialization_database_errors_return_a_fixed_chinese_message() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let prepared = ChangeIntakeMaterializer::new(fixture.database())
        .prepare(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE change_intake_materialization_intents
             SET projection_json = 'not-json' WHERE id = ?1",
            [prepared.id.as_str()],
        )
        .unwrap();

    let response = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/materialize"),
            json!({}),
        )
        .await;

    assert_eq!(response.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(response.body["code"], "change_intake_internal_error");
    assert_eq!(response.body["error"], "变更受理服务暂时不可用，请稍后重试");
}

#[tokio::test]
async fn stale_materialization_context_returns_a_fixed_chinese_integrity_message() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let original_raw_text: String = fixture
        .connection()
        .query_row(
            "SELECT raw_text FROM demands WHERE id = ?1",
            [&fixture.demand_id],
            |row| row.get(0),
        )
        .unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE demands SET raw_text = 'tampered after route confirmation' WHERE id = ?1",
            [&fixture.demand_id],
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
        "change_intake_materialization_failed"
    );
    let error = response.body["error"].as_str().unwrap();
    assert_eq!(error, "变更受理物化完整性校验失败，请检查当前上下文后重试");
    assert!(!error
        .chars()
        .any(|character| character.is_ascii_alphabetic()));
    for diagnostic in ["stale", "workflow", "context", "database", "serialization"] {
        assert!(!error.to_ascii_lowercase().contains(diagnostic), "{error}");
    }

    let repository = ChangeIntakeRepository::new(fixture.database());
    let session_id = ChangeIntakeSessionId::new(&intake_id);
    let failed_intent = repository
        .find_materialization_intent_for_session(&session_id)
        .unwrap()
        .expect("candidate intent must be persisted before authority validation");
    assert_eq!(failed_intent.status, MaterializationIntentStatus::Failed);
    let failed_session = repository.find_session(&session_id).unwrap().unwrap();
    assert_eq!(
        failed_session.status,
        workbench_api::domain::change_intake::ChangeIntakeStatus::MaterializationFailed
    );

    fixture
        .connection()
        .execute(
            "UPDATE demands SET raw_text = ?1 WHERE id = ?2",
            rusqlite::params![original_raw_text, fixture.demand_id],
        )
        .unwrap();
    let retried = fixture
        .post_uri(
            &format!("/api/change-intakes/{intake_id}/retry-materialization"),
            json!({}),
        )
        .await;
    assert_eq!(retried.status, StatusCode::OK, "{}", retried.body);
    let committed = repository
        .find_materialization_intent_for_session(&session_id)
        .unwrap()
        .unwrap();
    assert_eq!(committed.id, failed_intent.id);
    assert_eq!(committed.output_ids, failed_intent.output_ids);
    assert_eq!(committed.status, MaterializationIntentStatus::Committed);
}

#[tokio::test]
async fn materialize_fails_owned_intent_when_db_authority_changes_after_external_audit() {
    for mutation in [
        AuthorityMutation::Proposal,
        AuthorityMutation::SessionContext,
        AuthorityMutation::Demand,
        AuthorityMutation::Task,
        AuthorityMutation::Evidence,
        AuthorityMutation::Snapshot,
    ] {
        let fixture = fixture();
        let intake_id = confirmed_intake(&fixture).await;
        let session_id = ChangeIntakeSessionId::new(&intake_id);
        ChangeIntakeMaterializer::new(fixture.database())
            .prepare(&session_id)
            .unwrap();
        let hooks = Arc::new(MutateAuthorityAfterAudit {
            database_path: fixture.database_path(),
            mutation,
        });

        let result = ChangeIntakeMaterializer::with_hooks(fixture.database(), hooks)
            .materialize(&session_id);

        assert!(
            matches!(
                result,
                Err(ChangeIntakeMaterializerError::Integrity(_))
                    | Err(ChangeIntakeMaterializerError::Conflict)
            ),
            "mutation {mutation:?} unexpectedly committed: {result:?}"
        );
        assert_eq!(fixture.count("change_intake_records"), 0);
        let repository = ChangeIntakeRepository::new(fixture.database());
        let failed = repository
            .find_materialization_intent_for_session(&session_id)
            .unwrap()
            .unwrap();
        assert_eq!(failed.status, MaterializationIntentStatus::Failed);
        assert_eq!(
            repository
                .find_session(&session_id)
                .unwrap()
                .unwrap()
                .status,
            workbench_api::domain::change_intake::ChangeIntakeStatus::MaterializationFailed
        );
    }
}

#[tokio::test]
async fn materialize_fails_owned_intent_when_authority_files_change_after_external_audit() {
    for mutation in [
        AuthorityFileMutation::AcceptanceRecord,
        AuthorityFileMutation::MissingAcceptanceRecord,
        AuthorityFileMutation::FrozenSourceOfTruth,
        AuthorityFileMutation::CurrentSourceOfTruth,
    ] {
        let fixture = fixture();
        let intake_id = confirmed_intake(&fixture).await;
        let session_id = ChangeIntakeSessionId::new(&intake_id);
        ChangeIntakeMaterializer::new(fixture.database())
            .prepare(&session_id)
            .unwrap();
        let hooks = Arc::new(MutateAuthorityFileAfterAudit {
            database_path: fixture.database_path(),
            project_root: fixture.project_root.clone(),
            mutation,
        });

        let result = ChangeIntakeMaterializer::with_hooks(fixture.database(), hooks)
            .materialize(&session_id);

        assert!(matches!(
            result,
            Err(ChangeIntakeMaterializerError::Integrity(_))
                | Err(ChangeIntakeMaterializerError::Conflict)
        ));
        assert_eq!(fixture.count("change_intake_records"), 0);
        let repository = ChangeIntakeRepository::new(fixture.database());
        assert_eq!(
            repository
                .find_materialization_intent_for_session(&session_id)
                .unwrap()
                .unwrap()
                .status,
            MaterializationIntentStatus::Failed
        );
        assert_eq!(
            repository
                .find_session(&session_id)
                .unwrap()
                .unwrap()
                .status,
            workbench_api::domain::change_intake::ChangeIntakeStatus::MaterializationFailed
        );
    }
}

#[tokio::test]
async fn aggregate_database_errors_return_a_fixed_chinese_message() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let prepared = ChangeIntakeMaterializer::new(fixture.database())
        .prepare(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE change_intake_materialization_intents
             SET expected_state_json = 'not-json' WHERE id = ?1",
            [prepared.id.as_str()],
        )
        .unwrap();

    let response = fixture
        .get_uri(&format!("/api/change-intakes/{intake_id}"))
        .await;

    assert_eq!(response.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(response.body["code"], "change_intake_internal_error");
    assert_eq!(response.body["error"], "变更受理服务暂时不可用，请稍后重试");
}

struct ReplaceAfterAudit {
    path: PathBuf,
}

impl ChangeIntakeMaterializationHooks for ReplaceAfterAudit {
    fn after_projection_audit(
        &self,
        _intent: &workbench_api::domain::change_intake::MaterializationIntent,
    ) {
        fs::write(&self.path, b"replaced after audit").unwrap();
    }
}

struct BumpRevisionBeforeClaim {
    database_path: PathBuf,
}

impl ChangeIntakeMaterializationHooks for BumpRevisionBeforeClaim {
    fn before_lease_claim(
        &self,
        intent: &workbench_api::domain::change_intake::MaterializationIntent,
    ) {
        rusqlite::Connection::open(&self.database_path)
            .unwrap()
            .execute(
                "UPDATE change_intake_materialization_intents
                 SET state_revision = state_revision + 1 WHERE id = ?1",
                [intent.id.as_str()],
            )
            .unwrap();
    }
}

#[derive(Debug, Clone, Copy)]
enum ConfirmationMutation {
    ProposalHash,
    RecommendedRoute,
    OverrideReason,
    Disposition,
    SelectedBlueprint,
}

struct MutateConfirmationAfterAudit {
    database_path: PathBuf,
    mutation: ConfirmationMutation,
}

impl ChangeIntakeMaterializationHooks for MutateConfirmationAfterAudit {
    fn after_projection_audit(
        &self,
        intent: &workbench_api::domain::change_intake::MaterializationIntent,
    ) {
        let (column, value) = match self.mutation {
            ConfirmationMutation::ProposalHash => ("proposal_hash", "tampered-proposal-hash"),
            ConfirmationMutation::RecommendedRoute => ("recommended_route", "backlog"),
            ConfirmationMutation::OverrideReason => ("override_reason", "并发篡改确认理由"),
            ConfirmationMutation::Disposition => {
                ("current_delivery_disposition", "requires_correction")
            }
            ConfirmationMutation::SelectedBlueprint => {
                ("selected_blueprint_json", "{\"tampered\":true}")
            }
        };
        rusqlite::Connection::open(&self.database_path)
            .unwrap()
            .execute(
                &format!("UPDATE change_intake_confirmations SET {column} = ?1 WHERE id = ?2"),
                rusqlite::params![value, intent.confirmation_id.as_str()],
            )
            .unwrap();
    }
}

struct MutateConfirmationBeforeSeal {
    database_path: PathBuf,
}

#[derive(Debug, Clone, Copy)]
enum AuthorityMutation {
    Proposal,
    SessionContext,
    Demand,
    Task,
    Evidence,
    Snapshot,
}

struct MutateAuthorityAfterAudit {
    database_path: PathBuf,
    mutation: AuthorityMutation,
}

#[derive(Debug, Clone, Copy)]
enum FirstCanonicalMutation {
    ProposalHash,
    SubjectHash,
}

#[derive(Debug, Clone, Copy)]
enum AuthorityFileMutation {
    AcceptanceRecord,
    MissingAcceptanceRecord,
    FrozenSourceOfTruth,
    CurrentSourceOfTruth,
}

struct MutateAuthorityFileAfterAudit {
    database_path: PathBuf,
    project_root: PathBuf,
    mutation: AuthorityFileMutation,
}

impl ChangeIntakeMaterializationHooks for MutateAuthorityFileAfterAudit {
    fn after_projection_audit(
        &self,
        intent: &workbench_api::domain::change_intake::MaterializationIntent,
    ) {
        let connection = rusqlite::Connection::open(&self.database_path).unwrap();
        let path: String = match self.mutation {
            AuthorityFileMutation::AcceptanceRecord
            | AuthorityFileMutation::MissingAcceptanceRecord => connection
                .query_row(
                    "SELECT a.record_path FROM acceptance_records a
                     JOIN change_intake_sessions s ON s.acceptance_id = a.id WHERE s.id = ?1",
                    [intent.session_id.as_str()],
                    |row| row.get(0),
                )
                .unwrap(),
            AuthorityFileMutation::FrozenSourceOfTruth => connection
                .query_row(
                    "SELECT snap.project_sot_path FROM source_of_truth_snapshots snap
                     JOIN change_intake_sessions s ON s.source_snapshot_id = snap.id
                     WHERE s.id = ?1",
                    [intent.session_id.as_str()],
                    |row| row.get(0),
                )
                .unwrap(),
            AuthorityFileMutation::CurrentSourceOfTruth => {
                ".ai-dev/source-of-truth/PROJECT_SOURCE_OF_TRUTH.md".to_string()
            }
        };
        let path = PathBuf::from(path);
        let path = if path.is_absolute() {
            path
        } else {
            self.project_root.join(path)
        };
        match self.mutation {
            AuthorityFileMutation::MissingAcceptanceRecord => fs::remove_file(path).unwrap(),
            _ => fs::write(path, b"tampered authority file after audit").unwrap(),
        }
    }
}

impl ChangeIntakeMaterializationHooks for MutateAuthorityAfterAudit {
    fn after_projection_audit(
        &self,
        intent: &workbench_api::domain::change_intake::MaterializationIntent,
    ) {
        let connection = rusqlite::Connection::open(&self.database_path).unwrap();
        match self.mutation {
            AuthorityMutation::Proposal => {
                connection
                    .execute(
                        "UPDATE change_intake_proposals SET summary = '并发篡改提案'
                         WHERE session_id = ?1",
                        [intent.session_id.as_str()],
                    )
                    .unwrap();
            }
            AuthorityMutation::SessionContext => {
                connection
                    .execute(
                        "UPDATE change_intake_sessions SET context_hash = '并发篡改上下文'
                         WHERE id = ?1",
                        [intent.session_id.as_str()],
                    )
                    .unwrap();
            }
            AuthorityMutation::Demand => {
                connection
                    .execute(
                        "UPDATE demands SET raw_text = '并发篡改旧需求'
                         WHERE id = (SELECT demand_id FROM change_intake_sessions WHERE id = ?1)",
                        [intent.session_id.as_str()],
                    )
                    .unwrap();
            }
            AuthorityMutation::Task => {
                connection
                    .execute(
                        "UPDATE internal_tasks SET status = 'ready'
                         WHERE id = (SELECT task_id FROM change_intake_sessions WHERE id = ?1)",
                        [intent.session_id.as_str()],
                    )
                    .unwrap();
            }
            AuthorityMutation::Evidence => {
                connection
                    .execute(
                        "UPDATE evidence_items SET summary = '并发篡改证据摘要'
                         WHERE run_id = (SELECT run_id FROM change_intake_sessions WHERE id = ?1)",
                        [intent.session_id.as_str()],
                    )
                    .unwrap();
            }
            AuthorityMutation::Snapshot => {
                connection
                    .execute(
                        "UPDATE source_of_truth_snapshots SET content_hash = '并发篡改快照hash'
                         WHERE id = (
                           SELECT source_snapshot_id FROM change_intake_sessions WHERE id = ?1
                         )",
                        [intent.session_id.as_str()],
                    )
                    .unwrap();
            }
        }
    }
}

impl ChangeIntakeMaterializationHooks for MutateConfirmationBeforeSeal {
    fn before_completed_seal(
        &self,
        intent: &workbench_api::domain::change_intake::MaterializationIntent,
    ) {
        rusqlite::Connection::open(&self.database_path)
            .unwrap()
            .execute(
                "UPDATE change_intake_confirmations
                 SET proposal_hash = 'tampered-before-seal' WHERE id = ?1",
                [intent.confirmation_id.as_str()],
            )
            .unwrap();
    }
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
