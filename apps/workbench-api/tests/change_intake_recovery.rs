mod support;

use std::fs;
use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;

use support::acceptance::AcceptanceFixture;
use support::change_intake::{confirmed_intake, fixture};
use workbench_api::app::AppState;
use workbench_api::db::repositories::ChangeIntakeRepository;
use workbench_api::domain::change_intake::{ChangeIntakeStatus, MaterializationIntentStatus};
use workbench_api::domain::ids::ChangeIntakeSessionId;
use workbench_api::orchestration::runtime::{
    RuntimeCapabilities, RuntimeError, RuntimeOrphanReport, TaskRuntimeBundle, TaskRuntimeFactory,
};
use workbench_api::services::change_intake_materializer::ChangeIntakeMaterializer;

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
