use std::path::Path;

use tempfile::TempDir;
use workbench_api::db::repositories::{
    DemandRepository, InternalTaskRepository, LoopContractRepository, ProjectRepository,
    RunRepository, SourceOfTruthRepository, UserStoryRepository,
};
use workbench_api::db::{Database, DbError};
use workbench_api::domain::loop_contract::{LoopContractStatus, NewLoopContract};
use workbench_api::domain::task::{NewInternalTask, TaskStatus};
use workbench_api::services::contract_service::ContractService;

mod support;

use support::change_intake::{confirmed_intake, fixture as change_intake_fixture};
use workbench_api::domain::ids::{ChangeIntakeSessionId, LoopContractId, TaskId};
use workbench_api::services::change_intake_materializer::ChangeIntakeMaterializer;

#[test]
fn unconfirmed_contract_rejects_run_creation() {
    let fixture = Fixture::new();
    let snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &snapshot.id, "Story", "Body")
        .unwrap();
    let task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "task_context_hash_1",
            "Task",
            "Body",
        ))
        .unwrap();
    let contract = fixture
        .contracts
        .create_draft(NewLoopContract::for_task(
            &task,
            &snapshot,
            "Implement the task",
        ))
        .unwrap();
    fixture
        .tasks
        .assign_contract(&task.id, &contract.id)
        .unwrap();

    let error = fixture
        .runs
        .prepare_execution(&task.id, "codex_cli")
        .unwrap_err();

    assert!(error.is_contract_not_confirmed());
}

#[tokio::test]
async fn replacement_contract_confirmation_atomically_transfers_execution_authority() {
    let fixture = change_intake_fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let session_id = ChangeIntakeSessionId::new(&intake_id);
    ChangeIntakeMaterializer::new(fixture.database())
        .materialize(&session_id)
        .unwrap();
    let connection = fixture.connection();
    let (old_contract_id, old_task_id, new_contract_id, new_task_id, demand_id): (
        String,
        String,
        String,
        String,
        String,
    ) = connection
        .query_row(
            "SELECT s.loop_contract_id, s.task_id, c.id, t.id, s.demand_id
             FROM change_intake_sessions s
             JOIN internal_tasks t ON t.origin_change_intake_id = s.id
             JOIN loop_contracts c ON c.id = t.loop_contract_id
             WHERE s.id = ?1",
            [intake_id.as_str()],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .unwrap();

    let before: (String, String, String, String, String) = connection
        .query_row(
            "SELECT old.status, old_task.status, new.status, new_task.status, d.status
             FROM loop_contracts old
             JOIN internal_tasks old_task ON old_task.id = ?2
             JOIN loop_contracts new ON new.id = ?3
             JOIN internal_tasks new_task ON new_task.id = ?4
             JOIN demands d ON d.id = ?5
             WHERE old.id = ?1",
            rusqlite::params![
                old_contract_id,
                old_task_id,
                new_contract_id,
                new_task_id,
                demand_id,
            ],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(
        before,
        (
            "confirmed".into(),
            "change_requested".into(),
            "draft".into(),
            "not_started".into(),
            "change_requested".into(),
        )
    );
    assert!(
        workbench_api::db::repositories::RunRepository::new(fixture.database())
            .prepare_execution(&TaskId::new(&new_task_id), "codex_cli")
            .is_err()
    );

    ContractService::new(fixture.database())
        .confirm(&LoopContractId::new(&new_contract_id))
        .unwrap();

    let after: (String, String, String, String, String) = fixture
        .connection()
        .query_row(
            "SELECT old.status, old_task.status, new.status, new_task.status, d.status
             FROM loop_contracts old
             JOIN internal_tasks old_task ON old_task.id = ?2
             JOIN loop_contracts new ON new.id = ?3
             JOIN internal_tasks new_task ON new_task.id = ?4
             JOIN demands d ON d.id = ?5
             WHERE old.id = ?1",
            rusqlite::params![
                old_contract_id,
                old_task_id,
                new_contract_id,
                new_task_id,
                demand_id,
            ],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(
        after,
        (
            "superseded".into(),
            "change_requested".into(),
            "confirmed".into(),
            "ready".into(),
            "planned".into(),
        )
    );
    let run = workbench_api::db::repositories::RunRepository::new(fixture.database())
        .prepare_execution(&TaskId::new(new_task_id), "codex_cli")
        .unwrap();
    assert_eq!(run.loop_contract_id, LoopContractId::new(new_contract_id));
}

#[tokio::test]
async fn failed_replacement_confirmation_rolls_back_every_authority_transition() {
    let fixture = change_intake_fixture();
    let intake_id = confirmed_intake(&fixture).await;
    ChangeIntakeMaterializer::new(fixture.database())
        .materialize(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap();
    let connection = fixture.connection();
    let (old_contract_id, new_contract_id, new_task_id, demand_id): (
        String,
        String,
        String,
        String,
    ) = connection
        .query_row(
            "SELECT s.loop_contract_id, c.id, t.id, s.demand_id
             FROM change_intake_sessions s
             JOIN internal_tasks t ON t.origin_change_intake_id = s.id
             JOIN loop_contracts c ON c.id = t.loop_contract_id
             WHERE s.id = ?1",
            [intake_id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    connection
        .execute_batch(&format!(
            "CREATE TRIGGER fail_replacement_task_promotion
             BEFORE UPDATE OF status ON internal_tasks
             WHEN OLD.id = '{}' AND NEW.status = 'ready'
             BEGIN SELECT RAISE(FAIL, 'injected replacement promotion failure'); END;",
            new_task_id
        ))
        .unwrap();

    assert!(ContractService::new(fixture.database())
        .confirm(&LoopContractId::new(&new_contract_id))
        .is_err());

    let retained: (String, String, String, String) = fixture
        .connection()
        .query_row(
            "SELECT old.status, new.status, task.status, demand.status
             FROM loop_contracts old
             JOIN loop_contracts new ON new.id = ?2
             JOIN internal_tasks task ON task.id = ?3
             JOIN demands demand ON demand.id = ?4
             WHERE old.id = ?1",
            rusqlite::params![old_contract_id, new_contract_id, new_task_id, demand_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        retained,
        (
            "confirmed".into(),
            "draft".into(),
            "not_started".into(),
            "change_requested".into(),
        )
    );
}

#[tokio::test]
async fn replacement_confirmation_rejects_tampered_record_output_refs() {
    let fixture = change_intake_fixture();
    let intake_id = confirmed_intake(&fixture).await;
    ChangeIntakeMaterializer::new(fixture.database())
        .materialize(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap();
    let new_contract_id: String = fixture
        .connection()
        .query_row(
            "SELECT id FROM loop_contracts WHERE origin_change_intake_id = ?1",
            [intake_id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE change_intake_records
             SET output_refs_json = json_set(
               output_refs_json, '$.replacement_contract_id', 'contract_tampered'
             )
             WHERE session_id = ?1",
            [intake_id.as_str()],
        )
        .unwrap();

    let result =
        ContractService::new(fixture.database()).confirm(&LoopContractId::new(&new_contract_id));

    assert!(result.is_err());
    let statuses: (String, String) = fixture
        .connection()
        .query_row(
            "SELECT c.status, t.status FROM loop_contracts c
             JOIN internal_tasks t ON t.id = c.task_id WHERE c.id = ?1",
            [new_contract_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(statuses, ("draft".into(), "not_started".into()));
}

#[tokio::test]
async fn replacement_confirmation_rejects_old_task_outside_change_requested() {
    let fixture = change_intake_fixture();
    let intake_id = confirmed_intake(&fixture).await;
    ChangeIntakeMaterializer::new(fixture.database())
        .materialize(&ChangeIntakeSessionId::new(&intake_id))
        .unwrap();
    let (new_contract_id, old_task_id): (String, String) = fixture
        .connection()
        .query_row(
            "SELECT c.id, t.replaces_task_id
             FROM loop_contracts c JOIN internal_tasks t ON t.id = c.task_id
             WHERE c.origin_change_intake_id = ?1",
            [intake_id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE internal_tasks SET status = 'ready' WHERE id = ?1",
            [old_task_id],
        )
        .unwrap();

    let result =
        ContractService::new(fixture.database()).confirm(&LoopContractId::new(&new_contract_id));

    assert!(result.is_err());
    let new_status: String = fixture
        .connection()
        .query_row(
            "SELECT status FROM loop_contracts WHERE id = ?1",
            [new_contract_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(new_status, "draft");
}

#[tokio::test]
async fn confirmed_replacement_remains_valid_during_startup_recovery() {
    let fixture = change_intake_fixture();
    let intake_id = confirmed_intake(&fixture).await;
    let session_id = ChangeIntakeSessionId::new(&intake_id);
    let materializer = ChangeIntakeMaterializer::new(fixture.database());
    materializer.materialize(&session_id).unwrap();
    let new_contract_id: String = fixture
        .connection()
        .query_row(
            "SELECT id FROM loop_contracts WHERE origin_change_intake_id = ?1",
            [intake_id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    ContractService::new(fixture.database())
        .confirm(&LoopContractId::new(new_contract_id))
        .unwrap();

    let report = materializer.reconcile_startup().unwrap();

    assert_eq!(report.failed, 0);
    assert_eq!(report.integrity_issues, 0);
    assert!(materializer
        .committed_record_is_current(&session_id)
        .unwrap());
}

#[test]
fn incomplete_contract_cannot_be_confirmed() {
    let fixture = Fixture::new();
    let snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &snapshot.id, "Story", "Body")
        .unwrap();
    let task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "task_context_hash_1",
            "Task",
            "Body",
        ))
        .unwrap();
    let mut incomplete = NewLoopContract::for_task(&task, &snapshot, "Only a goal");
    incomplete.inputs.clear();
    let contract = fixture.contracts.create_draft(incomplete).unwrap();

    let error = fixture.contracts.confirm(&contract.id).unwrap_err();

    assert!(error.is_contract_not_ready());
}

#[test]
fn contract_without_verification_registry_cannot_be_confirmed() {
    let fixture = Fixture::new();
    let snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &snapshot.id, "Story", "Body")
        .unwrap();
    let task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "task_context_hash_1",
            "Task",
            "Body",
        ))
        .unwrap();
    let mut draft = NewLoopContract::for_task(&task, &snapshot, "Implement the task");
    draft.verification_commands.clear();
    let contract = fixture.contracts.create_draft(draft).unwrap();

    let error = fixture.contracts.confirm(&contract.id).unwrap_err();

    assert!(error.is_contract_not_ready());
}

#[test]
fn contract_with_unstructured_verification_command_cannot_be_confirmed() {
    let fixture = Fixture::new();
    let snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &snapshot.id, "Story", "Body")
        .unwrap();
    let task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "task_context_hash_1",
            "Task",
            "Body",
        ))
        .unwrap();
    let mut draft = NewLoopContract::for_task(&task, &snapshot, "Implement the task");
    draft.verification_commands = vec!["cargo test; rm -rf /".to_string()];
    let contract = fixture.contracts.create_draft(draft).unwrap();

    let error = fixture.contracts.confirm(&contract.id).unwrap_err();

    assert!(error.is_contract_not_ready());
}

#[test]
fn stale_snapshot_rejects_contract_confirmation() {
    let fixture = Fixture::new();
    let first_snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &first_snapshot.id, "Story", "Body")
        .unwrap();
    let task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &first_snapshot.id,
            "task_context_hash_1",
            "Task",
            "Body",
        ))
        .unwrap();
    let contract = fixture
        .contracts
        .create_draft(NewLoopContract::for_task(
            &task,
            &first_snapshot,
            "Implement the task",
        ))
        .unwrap();
    fixture
        .tasks
        .assign_contract(&task.id, &contract.id)
        .unwrap();

    fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_2")
        .unwrap();

    let error = fixture.contracts.confirm(&contract.id).unwrap_err();
    assert!(error.is_stale_contract_binding());
}

#[test]
fn stale_task_context_rejects_run_creation() {
    let fixture = Fixture::new();
    let snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &snapshot.id, "Story", "Body")
        .unwrap();
    let task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "task_context_hash_1",
            "Task",
            "Body",
        ))
        .unwrap();
    let contract = fixture
        .contracts
        .create_draft(NewLoopContract::for_task(
            &task,
            &snapshot,
            "Implement the task",
        ))
        .unwrap();
    fixture
        .tasks
        .assign_contract(&task.id, &contract.id)
        .unwrap();
    fixture.contracts.confirm(&contract.id).unwrap();

    fixture
        .tasks
        .update_context_hash(&task.id, "task_context_hash_2")
        .unwrap();

    let error = fixture
        .runs
        .prepare_execution(&task.id, "codex_cli")
        .unwrap_err();
    assert!(error.is_stale_contract_binding());
}

#[test]
fn contract_cannot_authorize_a_different_task() {
    let fixture = Fixture::new();
    let snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &snapshot.id, "Story", "Body")
        .unwrap();
    let authorized_task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "shared_context_hash",
            "Authorized task",
            "Body",
        ))
        .unwrap();
    let other_task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "shared_context_hash",
            "Other task",
            "Body",
        ))
        .unwrap();
    let contract = fixture
        .contracts
        .create_draft(NewLoopContract::for_task(
            &authorized_task,
            &snapshot,
            "Implement only the authorized task",
        ))
        .unwrap();
    fixture
        .tasks
        .assign_contract(&authorized_task.id, &contract.id)
        .unwrap();
    fixture.contracts.confirm(&contract.id).unwrap();
    fixture
        .tasks
        .assign_contract(&other_task.id, &contract.id)
        .unwrap();

    let error = fixture
        .runs
        .prepare_execution(&other_task.id, "codex_cli")
        .unwrap_err();

    assert!(error.is_stale_contract_binding());
}

#[test]
fn current_confirmed_binding_allows_run_creation() {
    let fixture = Fixture::new();
    let snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &snapshot.id, "Story", "Body")
        .unwrap();
    let task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "task_context_hash_1",
            "Task",
            "Body",
        ))
        .unwrap();
    let contract = fixture
        .contracts
        .create_draft(NewLoopContract::for_task(
            &task,
            &snapshot,
            "Implement the task",
        ))
        .unwrap();
    fixture
        .tasks
        .assign_contract(&task.id, &contract.id)
        .unwrap();
    fixture.contracts.confirm(&contract.id).unwrap();
    DemandRepository::new(Database::open(&fixture.database_path).unwrap())
        .set_status(
            &fixture.demand.id,
            workbench_api::domain::demand::DemandStatus::Planned,
        )
        .unwrap();

    let run = fixture
        .runs
        .prepare_execution(&task.id, "codex_cli")
        .unwrap();

    assert_eq!(run.source_snapshot_id, snapshot.id);
    assert_eq!(run.source_snapshot_hash, snapshot.content_hash);
    assert_eq!(run.task_context_hash, task.task_context_hash);
    assert_eq!(run.status, workbench_api::domain::run::RunStatus::Preparing);
    assert_eq!(
        fixture.tasks.find(&task.id).unwrap().unwrap().status,
        TaskStatus::Running
    );
}

#[test]
fn confirmation_atomically_promotes_the_bound_task_to_ready() {
    let fixture = Fixture::new();
    let (task, contract) = fixture.bound_draft_contract();

    assert_eq!(
        fixture.tasks.find(&task.id).unwrap().unwrap().status,
        TaskStatus::NotStarted
    );

    fixture.contracts.confirm(&contract.id).unwrap();

    assert_eq!(
        fixture
            .contracts
            .find(&contract.id)
            .unwrap()
            .unwrap()
            .status,
        LoopContractStatus::Confirmed
    );
    assert_eq!(
        fixture.tasks.find(&task.id).unwrap().unwrap().status,
        TaskStatus::Ready
    );
}

#[test]
fn task_promotion_failure_rolls_back_contract_confirmation() {
    let fixture = Fixture::new();
    let (task, contract) = fixture.bound_draft_contract();
    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    connection
        .execute_batch(&format!(
            "CREATE TRIGGER fail_contract_task_promotion
             BEFORE UPDATE OF status ON internal_tasks
             WHEN OLD.id = '{}'
              AND OLD.status = 'not_started'
              AND NEW.status = 'ready'
             BEGIN
               SELECT RAISE(FAIL, 'injected task promotion failure');
             END;",
            task.id.as_str()
        ))
        .unwrap();

    let error = fixture.contracts.confirm(&contract.id).unwrap_err();

    assert!(matches!(error, DbError::Sqlite(_)));
    assert_eq!(
        fixture
            .contracts
            .find(&contract.id)
            .unwrap()
            .unwrap()
            .status,
        LoopContractStatus::Draft
    );
    assert_eq!(
        fixture.tasks.find(&task.id).unwrap().unwrap().status,
        TaskStatus::NotStarted
    );
}

#[test]
fn repeated_confirmation_does_not_regress_a_running_task() {
    let fixture = Fixture::new();
    let (task, contract) = fixture.bound_draft_contract();
    fixture.contracts.confirm(&contract.id).unwrap();
    fixture
        .tasks
        .transition(&task.id, TaskStatus::Ready, TaskStatus::Running)
        .unwrap();

    fixture.contracts.confirm(&contract.id).unwrap();

    assert_eq!(
        fixture.tasks.find(&task.id).unwrap().unwrap().status,
        TaskStatus::Running
    );
}

#[test]
fn repeated_confirmation_repairs_historical_confirmed_not_started_binding() {
    let fixture = Fixture::new();
    let (task, contract) = fixture.bound_draft_contract();
    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    connection
        .execute(
            "UPDATE loop_contracts
             SET status = 'confirmed', confirmed_at = CURRENT_TIMESTAMP
             WHERE id = ?1",
            [contract.id.as_str()],
        )
        .unwrap();

    fixture.contracts.confirm(&contract.id).unwrap();

    assert_eq!(
        fixture.tasks.find(&task.id).unwrap().unwrap().status,
        TaskStatus::Ready
    );
}

#[test]
fn historical_confirmed_not_started_binding_is_not_promoted_when_stale() {
    let fixture = Fixture::new();
    let (task, contract) = fixture.bound_draft_contract();
    let connection = rusqlite::Connection::open(&fixture.database_path).unwrap();
    connection
        .execute(
            "UPDATE loop_contracts
             SET status = 'confirmed', confirmed_at = CURRENT_TIMESTAMP
             WHERE id = ?1",
            [contract.id.as_str()],
        )
        .unwrap();
    fixture
        .snapshots
        .create_current(&fixture.demand.id, "replacement_snapshot_hash")
        .unwrap();

    let error = fixture.contracts.confirm(&contract.id).unwrap_err();

    assert!(error.is_stale_contract_binding());
    assert_eq!(
        fixture.tasks.find(&task.id).unwrap().unwrap().status,
        TaskStatus::NotStarted
    );
}

#[test]
fn verification_commands_are_immutable_after_contract_confirmation() {
    let fixture = Fixture::new();
    let snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &snapshot.id, "Story", "Body")
        .unwrap();
    let task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "task_context_hash_1",
            "Task",
            "Body",
        ))
        .unwrap();
    let contract = fixture
        .contracts
        .create_draft(NewLoopContract::for_task(
            &task,
            &snapshot,
            "Implement the task",
        ))
        .unwrap();
    fixture
        .tasks
        .assign_contract(&task.id, &contract.id)
        .unwrap();
    fixture.contracts.confirm(&contract.id).unwrap();

    let error = fixture
        .contracts
        .set_verification_commands(&contract.id, &["make test".to_string()])
        .unwrap_err();

    assert!(error.is_contract_not_ready());
    let review = fixture.contracts.review(&contract.id).unwrap().unwrap();
    assert_eq!(review.task_id, task.id);
    assert_eq!(review.terms.verification_commands, vec!["cargo test"]);
    assert!(review.execution_authorized);
}

#[test]
fn rejected_contract_cannot_be_reconfirmed() {
    let fixture = Fixture::new();
    let snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &snapshot.id, "Story", "Body")
        .unwrap();
    let task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "task_context_hash_1",
            "Task",
            "Body",
        ))
        .unwrap();
    let contract = fixture
        .contracts
        .create_draft(NewLoopContract::for_task(
            &task,
            &snapshot,
            "Implement task",
        ))
        .unwrap();
    fixture
        .contracts
        .set_status(&contract.id, LoopContractStatus::Rejected)
        .unwrap();

    let error = fixture.contracts.confirm(&contract.id).unwrap_err();

    assert!(error.is_contract_not_ready());
}

#[test]
fn public_contract_service_requires_completed_delivery_plan_provenance() {
    let fixture = Fixture::new();
    let snapshot = fixture
        .snapshots
        .create_current(&fixture.demand.id, "snapshot_hash_1")
        .unwrap();
    let story = fixture
        .stories
        .create(&fixture.demand.id, &snapshot.id, "Story", "Body")
        .unwrap();
    let task = fixture
        .tasks
        .create(NewInternalTask::new(
            &fixture.project.id,
            &fixture.demand.id,
            &story.id,
            &snapshot.id,
            "task_context_hash_1",
            "Task",
            "Body",
        ))
        .unwrap();
    let contract = fixture
        .contracts
        .create_draft(NewLoopContract::for_task(
            &task,
            &snapshot,
            "Implement task",
        ))
        .unwrap();

    let error = fixture.contract_service.confirm(&contract.id).unwrap_err();

    assert!(error.is_discovery_gate_not_satisfied());
}

struct Fixture {
    _temp: TempDir,
    database_path: std::path::PathBuf,
    project: workbench_api::domain::project::Project,
    demand: workbench_api::domain::demand::Demand,
    snapshots: SourceOfTruthRepository,
    stories: UserStoryRepository,
    tasks: InternalTaskRepository,
    contracts: LoopContractRepository,
    contract_service: ContractService,
    runs: RunRepository,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let database_path = temp.path().join("workbench.db");
        let db = Database::open(&database_path).unwrap();
        let projects = ProjectRepository::new(db.clone());
        let demands = DemandRepository::new(db.clone());
        let project = projects
            .create("Demo", Path::new("/workspace/demo"))
            .unwrap();
        let demand = demands
            .create(&project.id, "Demand", "Build the workbench")
            .unwrap();

        Self {
            _temp: temp,
            database_path,
            project,
            demand,
            snapshots: SourceOfTruthRepository::new(db.clone()),
            stories: UserStoryRepository::new(db.clone()),
            tasks: InternalTaskRepository::new(db.clone()),
            contracts: LoopContractRepository::new(db.clone()),
            contract_service: ContractService::new(db.clone()),
            runs: RunRepository::new(db),
        }
    }

    fn bound_draft_contract(
        &self,
    ) -> (
        workbench_api::domain::task::InternalTask,
        workbench_api::domain::loop_contract::LoopContract,
    ) {
        let snapshot = self
            .snapshots
            .create_current(&self.demand.id, "snapshot_hash_for_confirmation")
            .unwrap();
        let story = self
            .stories
            .create(&self.demand.id, &snapshot.id, "Story", "Body")
            .unwrap();
        let task = self
            .tasks
            .create(NewInternalTask::new(
                &self.project.id,
                &self.demand.id,
                &story.id,
                &snapshot.id,
                "task_context_hash_for_confirmation",
                "Task",
                "Body",
            ))
            .unwrap();
        let contract = self
            .contracts
            .create_draft(NewLoopContract::for_task(
                &task,
                &snapshot,
                "Implement the task",
            ))
            .unwrap();
        self.tasks.assign_contract(&task.id, &contract.id).unwrap();
        (task, contract)
    }
}
