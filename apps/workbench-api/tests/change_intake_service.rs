mod support;

use serde_json::json;

use support::acceptance::AcceptanceFixture;
use workbench_api::db::repositories::{
    PolicyAcknowledgementRepository, PolicyPresentationAcknowledgementRepository,
};
use workbench_api::domain::ids::{AcceptanceId, ProjectId};
use workbench_api::policies::change_intake;
use workbench_api::policies::presentation::bundled_presentation;
use workbench_api::services::change_intake_service::ChangeIntakeService;

#[tokio::test]
async fn starts_from_an_integral_change_requested_acceptance_with_dual_acknowledgement() {
    let fixture = AcceptanceFixture::new(true);
    let acceptance_id = request_changes(&fixture).await;
    acknowledge_change_intake(&fixture, &acceptance_id, true, true);

    let session = ChangeIntakeService::new(fixture.database())
        .start(&AcceptanceId::new(&acceptance_id))
        .unwrap();

    assert_eq!(session.acceptance_id.as_str(), acceptance_id);
    assert_eq!(session.demand_id.as_str(), fixture.demand_id);
    assert_eq!(session.task_id.as_str(), fixture.task_id());
    assert_eq!(session.run_id.as_str(), fixture.run_id());
    assert!(session.restarts_session_id.is_none());
    assert_eq!(session.status.as_str(), "created");
    assert_eq!(session.stage.as_str(), "load_context");
    assert_eq!(session.context_hash.len(), 64);
    assert!(fixture.project_root.join(&session.draft_path).is_file());
    assert!(!fixture
        .project_root
        .join(".ai-dev/change-intake")
        .join(session.demand_id.as_str())
        .join(session.id.as_str())
        .join("record.md")
        .exists());
}

#[tokio::test]
async fn rejects_an_accepted_decision_and_missing_change_intake_acknowledgements() {
    let accepted = AcceptanceFixture::new(true);
    let accepted_id = accepted.post(json!({"decision": "accepted"})).await.body["id"]
        .as_str()
        .unwrap()
        .to_string();
    let error = ChangeIntakeService::new(accepted.database())
        .start(&AcceptanceId::new(accepted_id))
        .unwrap_err();
    assert!(error.to_string().contains("change_requested"));

    for (machine, presentation, expected) in [
        (false, true, "machine policy"),
        (true, false, "Chinese policy presentation"),
    ] {
        let fixture = AcceptanceFixture::new(true);
        let acceptance_id = request_changes(&fixture).await;
        acknowledge_change_intake(&fixture, &acceptance_id, machine, presentation);

        let error = ChangeIntakeService::new(fixture.database())
            .start(&AcceptanceId::new(acceptance_id))
            .unwrap_err();

        assert!(error.to_string().contains(expected), "{error}");
        assert_eq!(fixture.count("change_intake_sessions"), 0);
    }
}

#[tokio::test]
async fn rejects_a_drifted_acceptance_projection_and_current_binding() {
    let projection_drift = AcceptanceFixture::new(true);
    let acceptance_id = request_changes(&projection_drift).await;
    acknowledge_change_intake(&projection_drift, &acceptance_id, true, true);
    projection_drift
        .connection()
        .execute(
            "UPDATE acceptance_records SET reason = 'tampered reason' WHERE id = ?1",
            [&acceptance_id],
        )
        .unwrap();

    let error = ChangeIntakeService::new(projection_drift.database())
        .start(&AcceptanceId::new(&acceptance_id))
        .unwrap_err();
    assert!(error.to_string().contains("Acceptance projection"));
    assert_eq!(projection_drift.count("change_intake_sessions"), 0);

    let stale_binding = AcceptanceFixture::new(true);
    let acceptance_id = request_changes(&stale_binding).await;
    acknowledge_change_intake(&stale_binding, &acceptance_id, true, true);
    stale_binding
        .connection()
        .execute(
            "UPDATE source_of_truth_snapshots SET content_hash = 'stale' WHERE status = 'current'",
            [],
        )
        .unwrap();

    let error = ChangeIntakeService::new(stale_binding.database())
        .start(&AcceptanceId::new(acceptance_id))
        .unwrap_err();
    assert!(error.to_string().contains("binding"), "{error}");
    assert_eq!(stale_binding.count("change_intake_sessions"), 0);
}

#[tokio::test]
async fn rejects_an_active_intake_or_active_run_for_the_demand() {
    let active_intake = AcceptanceFixture::new(true);
    let acceptance_id = request_changes(&active_intake).await;
    acknowledge_change_intake(&active_intake, &acceptance_id, true, true);
    let service = ChangeIntakeService::new(active_intake.database());
    service.start(&AcceptanceId::new(&acceptance_id)).unwrap();

    let error = service
        .start(&AcceptanceId::new(&acceptance_id))
        .unwrap_err();
    assert!(error.to_string().contains("active Change Intake"));
    assert_eq!(active_intake.count("change_intake_sessions"), 1);

    let active_run = AcceptanceFixture::new(true);
    let acceptance_id = request_changes(&active_run).await;
    acknowledge_change_intake(&active_run, &acceptance_id, true, true);
    active_run
        .connection()
        .execute(
            "INSERT INTO runs
             (id, task_id, loop_contract_id, source_snapshot_id, source_snapshot_hash,
              task_context_hash, adapter_kind, status, attempt)
             SELECT 'run_active', task_id, loop_contract_id, source_snapshot_id,
                    source_snapshot_hash, task_context_hash, adapter_kind, 'running', attempt + 1
             FROM runs WHERE id = ?1",
            [active_run.run_id()],
        )
        .unwrap();

    let error = ChangeIntakeService::new(active_run.database())
        .start(&AcceptanceId::new(acceptance_id))
        .unwrap_err();
    assert!(error.to_string().contains("active run"));
    assert_eq!(active_run.count("change_intake_sessions"), 0);
}

#[tokio::test]
async fn restarts_after_cancelled_or_policy_violation_history_with_an_explicit_link() {
    for terminal in ["cancelled", "policy_violation"] {
        let fixture = AcceptanceFixture::new(true);
        let acceptance_id = request_changes(&fixture).await;
        acknowledge_change_intake(&fixture, &acceptance_id, true, true);
        let service = ChangeIntakeService::new(fixture.database());
        let first = service.start(&AcceptanceId::new(&acceptance_id)).unwrap();
        fixture
            .connection()
            .execute(
                "UPDATE change_intake_sessions SET status = ?1 WHERE id = ?2",
                [terminal, first.id.as_str()],
            )
            .unwrap();

        let restarted = service.start(&AcceptanceId::new(&acceptance_id)).unwrap();

        assert_eq!(restarted.restarts_session_id.as_ref(), Some(&first.id));
        assert_ne!(restarted.id, first.id);
        assert_eq!(restarted.context_hash, first.context_hash);
    }
}

#[tokio::test]
async fn rejects_completed_history_and_rolls_back_a_draft_when_session_insert_fails() {
    let completed = AcceptanceFixture::new(true);
    let acceptance_id = request_changes(&completed).await;
    acknowledge_change_intake(&completed, &acceptance_id, true, true);
    let service = ChangeIntakeService::new(completed.database());
    let session = service.start(&AcceptanceId::new(&acceptance_id)).unwrap();
    completed
        .connection()
        .execute(
            "UPDATE change_intake_sessions SET status = 'completed' WHERE id = ?1",
            [session.id.as_str()],
        )
        .unwrap();

    let error = service
        .start(&AcceptanceId::new(&acceptance_id))
        .unwrap_err();
    assert!(error.to_string().contains("completed Change Intake"));
    assert_eq!(completed.count("change_intake_sessions"), 1);

    let failed_insert = AcceptanceFixture::new(true);
    let acceptance_id = request_changes(&failed_insert).await;
    acknowledge_change_intake(&failed_insert, &acceptance_id, true, true);
    failed_insert
        .connection()
        .execute_batch(
            "CREATE TRIGGER reject_change_intake_session
             BEFORE INSERT ON change_intake_sessions
             BEGIN SELECT RAISE(FAIL, 'injected change intake insert failure'); END;",
        )
        .unwrap();

    let error = ChangeIntakeService::new(failed_insert.database())
        .start(&AcceptanceId::new(acceptance_id))
        .unwrap_err();

    assert!(error
        .to_string()
        .contains("injected change intake insert failure"));
    assert_eq!(failed_insert.count("change_intake_sessions"), 0);
    let root = failed_insert
        .project_root
        .join(".ai-dev/change-intake")
        .join(&failed_insert.demand_id);
    assert!(!root.exists() || std::fs::read_dir(root).unwrap().next().is_none());
}

async fn request_changes(fixture: &AcceptanceFixture) -> String {
    fixture
        .post(json!({
            "decision": "change_requested",
            "reason": "登录按钮点击后没有进入加载状态"
        }))
        .await
        .body["id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn acknowledge_change_intake(
    fixture: &AcceptanceFixture,
    acceptance_id: &str,
    machine: bool,
    presentation: bool,
) {
    let db = fixture.database();
    let project_id = fixture
        .connection()
        .query_row(
            "SELECT project_id FROM acceptance_records WHERE id = ?1",
            [acceptance_id],
            |row| row.get::<_, String>(0),
        )
        .unwrap();
    let project_id = ProjectId::new(project_id);
    let policy = change_intake::bundled_policy().unwrap();
    if machine {
        PolicyAcknowledgementRepository::new(db.clone())
            .acknowledge(&project_id, &policy.reference())
            .unwrap();
    }
    if presentation {
        let presentation = bundled_presentation("system.change-intake", "1.0.0", "zh-CN")
            .unwrap()
            .unwrap();
        PolicyPresentationAcknowledgementRepository::new(db)
            .acknowledge(&project_id, &presentation.reference)
            .unwrap();
    }
}
