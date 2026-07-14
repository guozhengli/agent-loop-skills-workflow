mod support;

use std::fs;
use std::sync::{Arc, Barrier};
use std::thread;

use axum::http::StatusCode;
use serde_json::json;

use support::acceptance::AcceptanceFixture;
use support::change_intake::{confirmed_intake, fixture};
use workbench_api::ai_dev_fs::snapshot::{
    freeze_snapshot, project_current_snapshot, FreezeSnapshotRequest,
};
use workbench_api::app::AppState;
use workbench_api::db::repositories::{ChangeIntakeRepository, SourceOfTruthRepository};
use workbench_api::domain::change_intake::{ChangeIntakeStatus, MaterializationIntentStatus};
use workbench_api::domain::ids::{
    ChangeIntakeSessionId, ConfirmationRecordId, DemandId, DiscoverySessionId, ProjectId,
    SourceOfTruthSnapshotId,
};
use workbench_api::domain::policy::PolicyReference;
use workbench_api::orchestration::runtime::{
    RuntimeCapabilities, RuntimeError, RuntimeOrphanReport, TaskRuntimeBundle, TaskRuntimeFactory,
};
use workbench_api::services::change_intake_materializer::{
    ChangeIntakeMaterializationHooks, ChangeIntakeMaterializer, MaterializationOutcome,
};

const TOKEN: &str = "test-workbench-token";
const ORIGIN: &str = "http://127.0.0.1:5173";

#[tokio::test]
async fn lease_renewal_rejects_stale_revision_and_expired_lease_can_be_taken_over() {
    let fixture = fixture();
    confirmed_intake(&fixture).await;
    let seeded = seed_prepared_intent(&fixture);
    let repository = ChangeIntakeRepository::new(fixture.database());

    let owner_a = repository
        .claim_intent_lease(&seeded.id, "owner_a", "2099-01-01T00:00:00Z", 0)
        .unwrap();
    assert!(repository
        .renew_intent_lease(
            &seeded.id,
            "owner_a",
            "2099-01-01T00:01:00Z",
            owner_a.state_revision - 1,
        )
        .is_err());
    let renewed = repository
        .renew_intent_lease(
            &seeded.id,
            "owner_a",
            "2099-01-01T00:01:00Z",
            owner_a.state_revision,
        )
        .unwrap();
    assert!(repository
        .claim_intent_lease(
            &seeded.id,
            "owner_b",
            "2099-01-01T00:02:00Z",
            renewed.state_revision,
        )
        .is_err());

    fixture
        .connection()
        .execute(
            "UPDATE change_intake_materialization_intents
             SET lease_expires_at = '2000-01-01T00:00:00Z'
             WHERE id = ?1",
            [seeded.id.as_str()],
        )
        .unwrap();
    let taken = repository
        .claim_intent_lease(
            &seeded.id,
            "owner_b",
            "2099-01-01T00:02:00Z",
            renewed.state_revision,
        )
        .unwrap();
    assert_eq!(taken.owner_token.as_deref(), Some("owner_b"));
}

#[tokio::test]
async fn startup_recovery_and_api_respect_the_same_live_lease_owner() {
    let fixture = fixture();
    confirmed_intake(&fixture).await;
    let seeded = seed_prepared_intent(&fixture);
    let repository = ChangeIntakeRepository::new(fixture.database());
    repository
        .claim_intent_lease(&seeded.id, "api_owner", "2099-01-01T00:00:00Z", 0)
        .unwrap();

    let api = fixture
        .post_uri(
            &format!("/api/change-intakes/{}/materialize", seeded.session_id),
            json!({}),
        )
        .await;
    assert_eq!(api.status, StatusCode::ACCEPTED, "{}", api.body);
    assert_eq!(api.body["materialization_intent"]["status"], "prepared");

    let state = AppState::with_runtime_factory_reconciled(
        fixture.database(),
        TOKEN.to_string(),
        ORIGIN.parse().unwrap(),
        Arc::new(NoRunsFactory),
    )
    .unwrap();
    assert_eq!(state.recovery_report.change_intake_in_progress, 1);
    let after = repository
        .find_materialization_intent(&seeded.id)
        .unwrap()
        .unwrap();
    assert_eq!(after.owner_token.as_deref(), Some("api_owner"));
    assert_eq!(after.status, MaterializationIntentStatus::Prepared);
}

#[tokio::test]
async fn two_database_connections_allow_only_one_materialization_owner() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let session_id = ChangeIntakeSessionId::new(&intake_id);
    ChangeIntakeMaterializer::new(fixture.database())
        .prepare(&session_id)
        .unwrap();
    let claimed = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let hooks = Arc::new(BlockAfterClaim {
        claimed: claimed.clone(),
        release: release.clone(),
    });
    let database_path = fixture.database_path();
    let worker_session = session_id.clone();
    let worker = thread::spawn(move || {
        let db = workbench_api::db::Database::open(&database_path).unwrap();
        ChangeIntakeMaterializer::with_hooks(db, hooks).materialize(&worker_session)
    });

    claimed.wait();
    let contender_db = workbench_api::db::Database::open(&fixture.database_path()).unwrap();
    let contender = ChangeIntakeMaterializer::new(contender_db)
        .reconcile_startup()
        .unwrap();
    assert_eq!(contender.in_progress, 1);
    assert_eq!(fixture.count("change_intake_records"), 0);

    release.wait();
    assert_eq!(
        worker.join().unwrap().unwrap(),
        MaterializationOutcome::Completed
    );
    assert_eq!(fixture.count("change_intake_records"), 1);
    let intent = ChangeIntakeRepository::new(fixture.database())
        .find_materialization_intent_for_session(&session_id)
        .unwrap()
        .unwrap();
    assert_eq!(intent.status, MaterializationIntentStatus::Committed);
}

#[tokio::test]
async fn recovery_finishes_partial_files_and_database_commit_before_intent_update() {
    let fixture = fixture();
    confirmed_intake(&fixture).await;
    let seeded = seed_prepared_intent(&fixture);
    let first_path = fixture.project_root.join(&seeded.owned_paths[0]);
    let bytes = seeded.projection["files"][0]["bytes"]
        .as_str()
        .unwrap()
        .as_bytes();
    fs::create_dir_all(first_path.parent().unwrap()).unwrap();
    fs::write(&first_path, bytes).unwrap();

    let report = ChangeIntakeMaterializer::new(fixture.database())
        .reconcile_startup()
        .unwrap();
    assert_eq!(report.committed, 1);
    let repository = ChangeIntakeRepository::new(fixture.database());
    let committed = repository
        .find_materialization_intent(&seeded.id)
        .unwrap()
        .unwrap();
    assert_eq!(committed.status, MaterializationIntentStatus::Committed);

    fixture
        .connection()
        .execute(
            "UPDATE change_intake_materialization_intents
             SET status = 'files_installed', owner_token = NULL, lease_expires_at = NULL,
                 state_revision = state_revision + 1
             WHERE id = ?1",
            [seeded.id.as_str()],
        )
        .unwrap();
    let second = ChangeIntakeMaterializer::new(fixture.database())
        .reconcile_startup()
        .unwrap();
    assert_eq!(second.committed, 1);
    assert_eq!(fixture.count("change_intake_records"), 1);
}

#[tokio::test]
async fn completed_record_with_prepared_intent_recovers_without_reinserting() {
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
             SET status = 'prepared', installed_hashes_json = NULL,
                 owner_token = NULL, lease_expires_at = NULL,
                 state_revision = state_revision + 1
             WHERE id = ?1",
            [committed.id.as_str()],
        )
        .unwrap();

    let report = materializer.reconcile_startup().unwrap();

    assert_eq!(report.committed, 1);
    assert_eq!(fixture.count("change_intake_records"), 1);
    let recovered = repository
        .find_materialization_intent(&committed.id)
        .unwrap()
        .unwrap();
    assert_eq!(recovered.status, MaterializationIntentStatus::Committed);
    assert!(recovered.installed_hashes.is_some());
}

#[tokio::test]
async fn startup_quarantines_malformed_intent_json_without_aborting_recovery() {
    let fixture = fixture();
    confirmed_intake(&fixture).await;
    let seeded = seed_prepared_intent(&fixture);
    fixture
        .connection()
        .execute(
            "UPDATE change_intake_materialization_intents
             SET projection_json = 'not-json' WHERE id = ?1",
            [seeded.id.as_str()],
        )
        .unwrap();

    let report = ChangeIntakeMaterializer::new(fixture.database())
        .reconcile_startup()
        .unwrap();

    assert_eq!(report.failed, 1);
    assert_eq!(report.integrity_issues, 1);
    assert_eq!(fixture.count("change_intake_records"), 0);
    let (intent_status, failure_reason): (String, Option<String>) = fixture
        .connection()
        .query_row(
            "SELECT status, failure_reason FROM change_intake_materialization_intents
             WHERE id = ?1",
            [seeded.id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(intent_status, "failed");
    assert!(failure_reason.as_deref().is_some_and(contains_chinese));
    let session = ChangeIntakeRepository::new(fixture.database())
        .find_session(&seeded.session_id)
        .unwrap()
        .unwrap();
    assert_eq!(session.status, ChangeIntakeStatus::MaterializationFailed);
}

#[tokio::test]
async fn startup_leaves_malformed_intent_with_a_live_lease_in_progress() {
    let fixture = fixture();
    confirmed_intake(&fixture).await;
    let seeded = seed_prepared_intent(&fixture);
    fixture
        .connection()
        .execute(
            "UPDATE change_intake_materialization_intents
             SET projection_json = 'not-json', owner_token = 'live-owner',
                 lease_expires_at = '2099-01-01T00:00:00Z'
             WHERE id = ?1",
            [seeded.id.as_str()],
        )
        .unwrap();

    let report = ChangeIntakeMaterializer::new(fixture.database())
        .reconcile_startup()
        .unwrap();

    assert_eq!(report.in_progress, 1);
    assert_eq!(report.failed, 0);
    let (status, owner): (String, Option<String>) = fixture
        .connection()
        .query_row(
            "SELECT status, owner_token FROM change_intake_materialization_intents
             WHERE id = ?1",
            [seeded.id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(status, "prepared");
    assert_eq!(owner.as_deref(), Some("live-owner"));
}

#[tokio::test]
async fn completed_session_with_malformed_live_leased_intent_remains_in_progress() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let session_id = ChangeIntakeSessionId::new(&intake_id);
    let materializer = ChangeIntakeMaterializer::new(fixture.database());
    materializer.materialize(&session_id).unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE change_intake_materialization_intents
             SET status = 'prepared', projection_json = 'not-json',
                 installed_hashes_json = NULL, owner_token = 'live-owner',
                 lease_expires_at = '2099-01-01T00:00:00Z',
                 state_revision = state_revision + 1
             WHERE session_id = ?1",
            [intake_id.as_str()],
        )
        .unwrap();

    let report = materializer.reconcile_startup().unwrap();

    assert_eq!(report.in_progress, 1);
    assert_eq!(report.failed, 0);
    let session = ChangeIntakeRepository::new(fixture.database())
        .find_session(&session_id)
        .unwrap()
        .unwrap();
    assert!(session.blocked_reason.is_none());
}

#[tokio::test]
async fn startup_blocks_malformed_committed_intent_json_idempotently() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let session_id = ChangeIntakeSessionId::new(&intake_id);
    let materializer = ChangeIntakeMaterializer::new(fixture.database());
    materializer.materialize(&session_id).unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE change_intake_materialization_intents
             SET expected_state_json = 'not-json' WHERE session_id = ?1",
            [intake_id.as_str()],
        )
        .unwrap();

    let first = materializer.reconcile_startup().unwrap();
    assert_eq!(first.failed, 1);
    assert_eq!(first.integrity_issues, 1);
    let repository = ChangeIntakeRepository::new(fixture.database());
    let blocked = repository.find_session(&session_id).unwrap().unwrap();
    assert_eq!(blocked.status, ChangeIntakeStatus::Completed);
    assert!(blocked
        .blocked_reason
        .as_deref()
        .is_some_and(contains_chinese));
    let revision = blocked.state_revision;

    let second = materializer.reconcile_startup().unwrap();
    assert_eq!(second.failed, 1);
    assert_eq!(
        repository
            .find_session(&session_id)
            .unwrap()
            .unwrap()
            .state_revision,
        revision
    );
}

#[tokio::test]
async fn committed_history_allows_legal_contract_and_snapshot_supersession() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let session_id = ChangeIntakeSessionId::new(&intake_id);
    let materializer = ChangeIntakeMaterializer::new(fixture.database());
    materializer.materialize(&session_id).unwrap();
    advance_completed_history(&fixture, &intake_id);

    let report = materializer.reconcile_startup().unwrap();

    assert_eq!(report.failed, 0);
    assert_eq!(report.integrity_issues, 0);
    let session = ChangeIntakeRepository::new(fixture.database())
        .find_session(&session_id)
        .unwrap()
        .unwrap();
    assert!(session.blocked_reason.is_none());
    let view = workbench_api::services::change_intake_service::ChangeIntakeService::new(
        fixture.database(),
    )
    .workbench(&session_id)
    .unwrap();
    assert!(view.integrity.record_current);
}

#[tokio::test]
async fn completed_prepared_intent_recovers_after_legal_history_progression() {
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
             SET status = 'prepared', installed_hashes_json = NULL,
                 owner_token = NULL, lease_expires_at = NULL,
                 state_revision = state_revision + 1
             WHERE id = ?1",
            [committed.id.as_str()],
        )
        .unwrap();
    advance_completed_history(&fixture, &intake_id);

    let report = materializer.reconcile_startup().unwrap();

    assert_eq!(report.committed, 1);
    assert_eq!(report.failed, 0);
    assert!(repository
        .find_session(&session_id)
        .unwrap()
        .unwrap()
        .blocked_reason
        .is_none());
    assert_eq!(
        repository
            .find_materialization_intent(&committed.id)
            .unwrap()
            .unwrap()
            .status,
        MaterializationIntentStatus::Committed
    );
}

#[tokio::test]
async fn completed_recovery_rejects_canonical_chain_tampering_even_with_refreshed_authority_hash() {
    for mutation in [
        CompletedCanonicalMutation::ProposalSummary,
        CompletedCanonicalMutation::ConfirmationBlueprint,
        CompletedCanonicalMutation::ConfirmationRecommendedRoute,
        CompletedCanonicalMutation::ConfirmationOverrideReason,
    ] {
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
                 SET status = 'prepared', installed_hashes_json = NULL,
                     owner_token = NULL, lease_expires_at = NULL,
                     state_revision = state_revision + 1
                 WHERE id = ?1",
                [committed.id.as_str()],
            )
            .unwrap();
        mutate_completed_canonical_chain(&fixture, &intake_id, mutation);
        let refreshed = workbench_api::change_intake_authority::raw_committed_authority_digest(
            &fixture.database(),
            &session_id,
        )
        .unwrap();
        fixture
            .connection()
            .execute(
                "UPDATE change_intake_materialization_intents
                 SET expected_state_json = json_set(
                   expected_state_json, '$.authority_hash', ?1
                 ) WHERE id = ?2",
                rusqlite::params![refreshed, committed.id.as_str()],
            )
            .unwrap();

        let report = materializer.reconcile_startup().unwrap();

        assert_eq!(report.failed, 1, "mutation {mutation:?}");
        assert_eq!(report.integrity_issues, 1, "mutation {mutation:?}");
        assert!(repository
            .find_session(&session_id)
            .unwrap()
            .unwrap()
            .blocked_reason
            .as_deref()
            .is_some_and(contains_chinese));
    }
}

#[tokio::test]
async fn committed_history_rejects_illegal_workflow_state_regressions() {
    for mutation in [
        IllegalHistoryMutation::DemandDraft,
        IllegalHistoryMutation::DemandCancelled,
        IllegalHistoryMutation::TaskReady,
        IllegalHistoryMutation::ContractDraft,
        IllegalHistoryMutation::ContractRejected,
        IllegalHistoryMutation::SnapshotDraft,
        IllegalHistoryMutation::SnapshotFrozen,
    ] {
        let fixture = fixture();
        let intake_id = confirmed_intake(&fixture).await;
        let session_id = ChangeIntakeSessionId::new(&intake_id);
        let materializer = ChangeIntakeMaterializer::new(fixture.database());
        materializer.materialize(&session_id).unwrap();
        mutate_illegal_history(&fixture, &intake_id, mutation);

        let report = materializer.reconcile_startup().unwrap();

        assert_eq!(report.failed, 1, "mutation {mutation:?}");
        assert_eq!(report.integrity_issues, 1, "mutation {mutation:?}");
        assert!(ChangeIntakeRepository::new(fixture.database())
            .find_session(&session_id)
            .unwrap()
            .unwrap()
            .blocked_reason
            .as_deref()
            .is_some_and(contains_chinese));
    }
}

#[tokio::test]
async fn superseded_historical_snapshot_requires_a_new_current_snapshot() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let session_id = ChangeIntakeSessionId::new(&intake_id);
    let materializer = ChangeIntakeMaterializer::new(fixture.database());
    materializer.materialize(&session_id).unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE source_of_truth_snapshots SET status = 'superseded'
             WHERE id = (SELECT source_snapshot_id FROM change_intake_sessions WHERE id = ?1)",
            [intake_id.as_str()],
        )
        .unwrap();

    let report = materializer.reconcile_startup().unwrap();

    assert_eq!(report.failed, 1);
    assert_eq!(report.integrity_issues, 1);
    assert!(ChangeIntakeRepository::new(fixture.database())
        .find_session(&session_id)
        .unwrap()
        .unwrap()
        .blocked_reason
        .as_deref()
        .is_some_and(contains_chinese));
}

#[tokio::test]
async fn committed_history_still_blocks_tampered_frozen_authority_after_supersession() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let session_id = ChangeIntakeSessionId::new(&intake_id);
    let materializer = ChangeIntakeMaterializer::new(fixture.database());
    materializer.materialize(&session_id).unwrap();
    advance_completed_history(&fixture, &intake_id);
    let frozen_path: String = fixture
        .connection()
        .query_row(
            "SELECT snap.project_sot_path FROM source_of_truth_snapshots snap
             JOIN change_intake_sessions s ON s.source_snapshot_id = snap.id
             WHERE s.id = ?1",
            [intake_id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    fs::write(frozen_path, b"tampered historical authority").unwrap();

    let report = materializer.reconcile_startup().unwrap();

    assert_eq!(report.failed, 1);
    assert_eq!(report.integrity_issues, 1);
    assert!(ChangeIntakeRepository::new(fixture.database())
        .find_session(&session_id)
        .unwrap()
        .unwrap()
        .blocked_reason
        .as_deref()
        .is_some_and(contains_chinese));
}

#[tokio::test]
async fn mismatched_owned_file_fails_closed_without_deleting_history_or_the_mismatch() {
    let fixture = fixture();
    confirmed_intake(&fixture).await;
    let seeded = seed_prepared_intent(&fixture);
    let record_path = fixture.project_root.join(&seeded.owned_paths[0]);
    fs::create_dir_all(record_path.parent().unwrap()).unwrap();
    fs::write(&record_path, b"do not delete me").unwrap();

    let historic = fixture.project_root.join(".ai-dev/acceptance/historic.md");
    fs::create_dir_all(historic.parent().unwrap()).unwrap();
    fs::write(&historic, b"historic acceptance").unwrap();

    let report = ChangeIntakeMaterializer::new(fixture.database())
        .reconcile_startup()
        .unwrap();
    assert_eq!(report.failed, 1);
    assert_eq!(report.integrity_issues, 1);
    assert_eq!(fs::read(&record_path).unwrap(), b"do not delete me");
    assert_eq!(fs::read(&historic).unwrap(), b"historic acceptance");

    let session = ChangeIntakeRepository::new(fixture.database())
        .find_session(&seeded.session_id)
        .unwrap()
        .unwrap();
    assert_eq!(session.status, ChangeIntakeStatus::MaterializationFailed);
}

#[tokio::test]
async fn committed_file_corruption_creates_a_durable_session_blocker() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let materializer = ChangeIntakeMaterializer::new(fixture.database());
    materializer
        .materialize(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap();
    let repository = ChangeIntakeRepository::new(fixture.database());
    let intent = repository
        .find_materialization_intent_for_session(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap()
        .unwrap();
    fs::write(
        fixture.project_root.join(&intent.owned_paths[0]),
        b"corrupted committed record",
    )
    .unwrap();
    let before_block = workbench_api::services::change_intake_service::ChangeIntakeService::new(
        fixture.database(),
    )
    .workbench(&ChangeIntakeSessionId::new(&intake_id))
    .unwrap();
    assert!(!before_block.integrity.record_current);

    let first_report = materializer.reconcile_startup().unwrap();

    assert_eq!(first_report.failed, 1);
    assert_eq!(first_report.integrity_issues, 1);
    let first_session = repository
        .find_session(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap()
        .unwrap();
    assert_eq!(first_session.status, ChangeIntakeStatus::Completed);
    assert!(first_session
        .blocked_reason
        .as_deref()
        .is_some_and(contains_chinese));
    let first_revision = first_session.state_revision;

    let second_report = materializer.reconcile_startup().unwrap();

    assert_eq!(second_report.failed, 1);
    assert_eq!(second_report.integrity_issues, 1);
    let second_session = repository
        .find_session(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap()
        .unwrap();
    assert_eq!(second_session.status, ChangeIntakeStatus::Completed);
    assert_eq!(second_session.state_revision, first_revision);
    assert_eq!(second_session.blocked_reason, first_session.blocked_reason);
    let retained = repository
        .find_materialization_intent(&intent.id)
        .unwrap()
        .unwrap();
    assert_eq!(retained.status, MaterializationIntentStatus::Committed);
    fixture
        .connection()
        .execute(
            "INSERT INTO change_intake_sessions
             (id, project_id, demand_id, acceptance_id, run_id, task_id, loop_contract_id,
              source_snapshot_id, restarts_session_id, policy_id, policy_version, policy_hash,
              policy_acknowledgement_id, presentation_locale, presentation_version,
              presentation_hash, presentation_acknowledgement_id, status, stage, context_hash,
              clarification_json, current_proposal_id, selected_route,
              current_delivery_disposition, blocked_reason, state_revision, draft_path)
             SELECT 'ci_followup', project_id, demand_id, acceptance_id, run_id, task_id,
                    loop_contract_id, source_snapshot_id, id, policy_id, policy_version,
                    policy_hash, policy_acknowledgement_id, presentation_locale,
                    presentation_version, presentation_hash, presentation_acknowledgement_id,
                    'created', 'load_context', context_hash, '{}', NULL, NULL, NULL, NULL, 0,
                    '.ai-dev/change-intake/followup/draft.md'
             FROM change_intake_sessions WHERE id = ?1",
            [intake_id.as_str()],
        )
        .unwrap();
    let view = workbench_api::services::change_intake_service::ChangeIntakeService::new(
        fixture.database(),
    )
    .workbench(&ChangeIntakeSessionId::new(intake_id))
    .unwrap();
    assert!(!view.integrity.record_current);
    assert!(!view.execution_allowed);
}

#[tokio::test]
async fn committed_intent_without_installed_hashes_creates_an_idempotent_integrity_blocker() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let session_id = ChangeIntakeSessionId::new(&intake_id);
    let materializer = ChangeIntakeMaterializer::new(fixture.database());
    materializer.materialize(&session_id).unwrap();
    let repository = ChangeIntakeRepository::new(fixture.database());
    let intent = repository
        .find_materialization_intent_for_session(&session_id)
        .unwrap()
        .unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE change_intake_materialization_intents
             SET installed_hashes_json = NULL
             WHERE id = ?1",
            [intent.id.as_str()],
        )
        .unwrap();

    let first_report = materializer.reconcile_startup().unwrap();

    assert_eq!(first_report.failed, 1);
    assert_eq!(first_report.integrity_issues, 1);
    let first_session = repository.find_session(&session_id).unwrap().unwrap();
    assert_eq!(first_session.status, ChangeIntakeStatus::Completed);
    assert!(first_session
        .blocked_reason
        .as_deref()
        .is_some_and(contains_chinese));
    let first_revision = first_session.state_revision;
    let first_view = workbench_api::services::change_intake_service::ChangeIntakeService::new(
        fixture.database(),
    )
    .workbench(&session_id)
    .unwrap();
    assert!(!first_view.integrity.record_current);

    let second_report = materializer.reconcile_startup().unwrap();

    assert_eq!(second_report.failed, 1);
    assert_eq!(second_report.integrity_issues, 1);
    let second_session = repository.find_session(&session_id).unwrap().unwrap();
    assert_eq!(second_session.status, ChangeIntakeStatus::Completed);
    assert_eq!(second_session.state_revision, first_revision);
    assert_eq!(second_session.blocked_reason, first_session.blocked_reason);
    let second_view = workbench_api::services::change_intake_service::ChangeIntakeService::new(
        fixture.database(),
    )
    .workbench(&session_id)
    .unwrap();
    assert!(!second_view.integrity.record_current);
}

#[tokio::test]
async fn committed_record_row_corruption_creates_a_durable_session_blocker() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let materializer = ChangeIntakeMaterializer::new(fixture.database());
    materializer
        .materialize(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE change_intake_records SET proposal_hash = 'corrupted-row'
             WHERE session_id = ?1",
            [intake_id.as_str()],
        )
        .unwrap();

    let report = materializer.reconcile_startup().unwrap();

    assert_eq!(report.failed, 1);
    assert_eq!(report.integrity_issues, 1);
    assert_eq!(fixture.count("change_intake_records"), 1);
    let repository = ChangeIntakeRepository::new(fixture.database());
    let session = repository
        .find_session(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap()
        .unwrap();
    assert_eq!(session.status, ChangeIntakeStatus::Completed);
    assert!(session
        .blocked_reason
        .as_deref()
        .is_some_and(contains_chinese));
    let intent = repository
        .find_materialization_intent_for_session(&ChangeIntakeSessionId::new(intake_id))
        .unwrap()
        .unwrap();
    assert_eq!(intent.status, MaterializationIntentStatus::Committed);
}

#[tokio::test]
async fn stale_files_installed_intent_with_mismatched_record_becomes_a_durable_blocker() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let materializer = ChangeIntakeMaterializer::new(fixture.database());
    materializer
        .materialize(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap();
    let repository = ChangeIntakeRepository::new(fixture.database());
    let intent = repository
        .find_materialization_intent_for_session(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap()
        .unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE change_intake_materialization_intents
             SET status = 'files_installed', state_revision = state_revision + 1
             WHERE id = ?1",
            [intent.id.as_str()],
        )
        .unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE change_intake_records SET context_hash = 'corrupted-row'
             WHERE session_id = ?1",
            [intake_id.as_str()],
        )
        .unwrap();

    let report = materializer.reconcile_startup().unwrap();

    assert_eq!(report.failed, 1);
    assert_eq!(report.integrity_issues, 1);
    assert_eq!(fixture.count("change_intake_records"), 1);
    let session = repository
        .find_session(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap()
        .unwrap();
    assert_eq!(session.status, ChangeIntakeStatus::Completed);
    assert!(session
        .blocked_reason
        .as_deref()
        .is_some_and(contains_chinese));
    let retained = repository
        .find_materialization_intent(&intent.id)
        .unwrap()
        .unwrap();
    assert_eq!(retained.status, MaterializationIntentStatus::Committed);
}

#[tokio::test]
async fn completed_prepared_intent_with_mismatched_record_becomes_a_durable_blocker() {
    let fixture = fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let session_id = ChangeIntakeSessionId::new(&intake_id);
    let materializer = ChangeIntakeMaterializer::new(fixture.database());
    materializer.materialize(&session_id).unwrap();
    let repository = ChangeIntakeRepository::new(fixture.database());
    let intent = repository
        .find_materialization_intent_for_session(&session_id)
        .unwrap()
        .unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE change_intake_materialization_intents
             SET status = 'prepared', installed_hashes_json = NULL,
                 owner_token = NULL, lease_expires_at = NULL,
                 state_revision = state_revision + 1
             WHERE id = ?1",
            [intent.id.as_str()],
        )
        .unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE change_intake_records SET context_hash = 'corrupted-prepared-row'
             WHERE session_id = ?1",
            [intake_id.as_str()],
        )
        .unwrap();

    let report = materializer.reconcile_startup().unwrap();

    assert_eq!(report.failed, 1);
    assert_eq!(report.integrity_issues, 1);
    let session = repository.find_session(&session_id).unwrap().unwrap();
    assert_eq!(session.status, ChangeIntakeStatus::Completed);
    assert!(session
        .blocked_reason
        .as_deref()
        .is_some_and(contains_chinese));
    let sealed = repository
        .find_materialization_intent(&intent.id)
        .unwrap()
        .unwrap();
    assert_eq!(sealed.status, MaterializationIntentStatus::Committed);
}

#[tokio::test]
async fn completed_prepared_intent_with_db_authority_mismatch_becomes_an_idempotent_blocker() {
    for mutation in [
        CompletedAuthorityMutation::Proposal,
        CompletedAuthorityMutation::Confirmation,
        CompletedAuthorityMutation::Context,
    ] {
        let fixture = fixture();
        let intake_id = confirmed_intake(&fixture).await;
        let session_id = ChangeIntakeSessionId::new(&intake_id);
        let materializer = ChangeIntakeMaterializer::new(fixture.database());
        materializer.materialize(&session_id).unwrap();
        let repository = ChangeIntakeRepository::new(fixture.database());
        let intent = repository
            .find_materialization_intent_for_session(&session_id)
            .unwrap()
            .unwrap();
        fixture
            .connection()
            .execute(
                "UPDATE change_intake_materialization_intents
                 SET status = 'prepared', installed_hashes_json = NULL,
                     owner_token = NULL, lease_expires_at = NULL,
                     state_revision = state_revision + 1 WHERE id = ?1",
                [intent.id.as_str()],
            )
            .unwrap();
        match mutation {
            CompletedAuthorityMutation::Proposal => fixture
                .connection()
                .execute(
                    "UPDATE change_intake_proposals SET summary = 'tampered completed proposal'
                     WHERE session_id = ?1",
                    [intake_id.as_str()],
                )
                .unwrap(),
            CompletedAuthorityMutation::Confirmation => fixture
                .connection()
                .execute(
                    "UPDATE change_intake_confirmations SET subject_hash = 'tampered completed subject'
                     WHERE session_id = ?1",
                    [intake_id.as_str()],
                )
                .unwrap(),
            CompletedAuthorityMutation::Context => fixture
                .connection()
                .execute(
                    "UPDATE change_intake_sessions SET context_hash = 'tampered completed context'
                     WHERE id = ?1",
                    [intake_id.as_str()],
                )
                .unwrap(),
        };

        let first = materializer.reconcile_startup().unwrap();
        assert_eq!(first.failed, 1);
        assert_eq!(first.integrity_issues, 1);
        let blocked = repository.find_session(&session_id).unwrap().unwrap();
        assert_eq!(blocked.status, ChangeIntakeStatus::Completed);
        assert!(blocked
            .blocked_reason
            .as_deref()
            .is_some_and(contains_chinese));
        assert_eq!(
            repository
                .find_materialization_intent(&intent.id)
                .unwrap()
                .unwrap()
                .status,
            MaterializationIntentStatus::Committed
        );
        let revision = blocked.state_revision;

        let second = materializer.reconcile_startup().unwrap();
        assert_eq!(second.failed, 1);
        assert_eq!(
            repository
                .find_session(&session_id)
                .unwrap()
                .unwrap()
                .state_revision,
            revision
        );
    }
}

#[derive(Debug, Clone, Copy)]
enum CompletedAuthorityMutation {
    Proposal,
    Confirmation,
    Context,
}

#[derive(Debug, Clone, Copy)]
enum IllegalHistoryMutation {
    DemandDraft,
    DemandCancelled,
    TaskReady,
    ContractDraft,
    ContractRejected,
    SnapshotDraft,
    SnapshotFrozen,
}

#[derive(Debug, Clone, Copy)]
enum CompletedCanonicalMutation {
    ProposalSummary,
    ConfirmationBlueprint,
    ConfirmationRecommendedRoute,
    ConfirmationOverrideReason,
}

fn contains_chinese(value: &str) -> bool {
    value.chars().any(|character| {
        matches!(
            character as u32,
            0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff
        )
    })
}

fn advance_completed_history(fixture: &AcceptanceFixture, intake_id: &str) {
    fixture
        .connection()
        .execute(
            "UPDATE demands SET status = 'planned'
             WHERE id = (SELECT demand_id FROM change_intake_sessions WHERE id = ?1)",
            [intake_id],
        )
        .unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE loop_contracts SET status = 'superseded'
             WHERE id = (SELECT loop_contract_id FROM change_intake_sessions WHERE id = ?1)",
            [intake_id],
        )
        .unwrap();
    create_successor_snapshot(fixture, intake_id);
}

fn create_successor_snapshot(fixture: &AcceptanceFixture, intake_id: &str) {
    let (
        project_id,
        demand_id,
        discovery_session_id,
        policy_id,
        policy_version,
        policy_hash,
        confirmation_id,
    ): (String, String, String, String, String, String, String) = fixture
        .connection()
        .query_row(
            "SELECT p.id, snap.demand_id, snap.discovery_session_id, snap.policy_id,
                    snap.policy_version, snap.policy_hash, snap.confirmation_id
             FROM change_intake_sessions s
             JOIN projects p ON p.id = s.project_id
             JOIN source_of_truth_snapshots snap ON snap.id = s.source_snapshot_id
             WHERE s.id = ?1",
            [intake_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                ))
            },
        )
        .unwrap();
    let snapshot_id = SourceOfTruthSnapshotId::generate();
    let snapshot = freeze_snapshot(
        &fixture.project_root,
        FreezeSnapshotRequest {
            project_id: &ProjectId::new(project_id),
            demand_id: &DemandId::new(&demand_id),
            snapshot_id: &snapshot_id,
            parent_snapshot_id: None,
            discovery_session_id: &DiscoverySessionId::new(discovery_session_id),
            policy: &PolicyReference {
                policy_id,
                version: policy_version,
                content_hash: policy_hash,
            },
            confirmation_id: &confirmation_id,
            expected_content_hash: None,
        },
    )
    .unwrap();
    project_current_snapshot(&fixture.project_root, &snapshot).unwrap();
    SourceOfTruthRepository::new(fixture.database())
        .persist_frozen_current(&snapshot, &ConfirmationRecordId::new(confirmation_id))
        .unwrap();
}

fn mutate_illegal_history(
    fixture: &AcceptanceFixture,
    intake_id: &str,
    mutation: IllegalHistoryMutation,
) {
    let (table, status, id_column) = match mutation {
        IllegalHistoryMutation::DemandDraft => ("demands", "draft", "demand_id"),
        IllegalHistoryMutation::DemandCancelled => ("demands", "cancelled", "demand_id"),
        IllegalHistoryMutation::TaskReady => ("internal_tasks", "ready", "task_id"),
        IllegalHistoryMutation::ContractDraft => ("loop_contracts", "draft", "loop_contract_id"),
        IllegalHistoryMutation::ContractRejected => {
            ("loop_contracts", "rejected", "loop_contract_id")
        }
        IllegalHistoryMutation::SnapshotDraft => {
            ("source_of_truth_snapshots", "draft", "source_snapshot_id")
        }
        IllegalHistoryMutation::SnapshotFrozen => {
            ("source_of_truth_snapshots", "frozen", "source_snapshot_id")
        }
    };
    fixture
        .connection()
        .execute(
            &format!(
                "UPDATE {table} SET status = ?1
                 WHERE id = (SELECT {id_column} FROM change_intake_sessions WHERE id = ?2)"
            ),
            rusqlite::params![status, intake_id],
        )
        .unwrap();
}

fn mutate_completed_canonical_chain(
    fixture: &AcceptanceFixture,
    intake_id: &str,
    mutation: CompletedCanonicalMutation,
) {
    match mutation {
        CompletedCanonicalMutation::ProposalSummary => fixture
            .connection()
            .execute(
                "UPDATE change_intake_proposals SET summary = '篡改后的提案摘要'
                 WHERE session_id = ?1",
                [intake_id],
            )
            .unwrap(),
        CompletedCanonicalMutation::ConfirmationBlueprint => fixture
            .connection()
            .execute(
                "UPDATE change_intake_confirmations
                 SET selected_blueprint_json = '{\"tampered\":true}'
                 WHERE session_id = ?1",
                [intake_id],
            )
            .unwrap(),
        CompletedCanonicalMutation::ConfirmationRecommendedRoute => fixture
            .connection()
            .execute(
                "UPDATE change_intake_confirmations SET recommended_route = 'backlog'
                 WHERE session_id = ?1",
                [intake_id],
            )
            .unwrap(),
        CompletedCanonicalMutation::ConfirmationOverrideReason => fixture
            .connection()
            .execute(
                "UPDATE change_intake_confirmations SET override_reason = '篡改后的覆盖理由'
                 WHERE session_id = ?1",
                [intake_id],
            )
            .unwrap(),
    };
}

struct BlockAfterClaim {
    claimed: Arc<Barrier>,
    release: Arc<Barrier>,
}

impl ChangeIntakeMaterializationHooks for BlockAfterClaim {
    fn after_lease_claimed(
        &self,
        _intent: &workbench_api::domain::change_intake::MaterializationIntent,
    ) {
        self.claimed.wait();
        self.release.wait();
    }
}

fn seed_prepared_intent(
    fixture: &AcceptanceFixture,
) -> workbench_api::domain::change_intake::MaterializationIntent {
    let session_id: String = fixture
        .connection()
        .query_row("SELECT id FROM change_intake_sessions LIMIT 1", [], |row| {
            row.get(0)
        })
        .unwrap_or_else(|_| panic!("recovery fixture requires a confirmed Change Intake session"));
    ChangeIntakeMaterializer::new(fixture.database())
        .prepare(&ChangeIntakeSessionId::new(session_id))
        .unwrap()
}

struct NoRunsFactory;

impl TaskRuntimeFactory for NoRunsFactory {
    fn check_capabilities(&self) -> Result<RuntimeCapabilities, RuntimeError> {
        Ok(RuntimeCapabilities {
            adapter_kind: "none".to_string(),
            maker_available: false,
            verifier_available: false,
            checker_available: false,
        })
    }

    fn create_bundle(
        &self,
        _run_id: &workbench_api::domain::ids::RunId,
    ) -> Result<TaskRuntimeBundle, RuntimeError> {
        Err(RuntimeError::Unavailable(RuntimeCapabilities {
            adapter_kind: "none".to_string(),
            maker_available: false,
            verifier_available: false,
            checker_available: false,
        }))
    }

    fn reconcile_orphans(&self) -> Result<RuntimeOrphanReport, RuntimeError> {
        Ok(RuntimeOrphanReport::default())
    }
}
