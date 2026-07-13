#![cfg(unix)]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use rusqlite::Connection;
use sha2::{Digest, Sha256};
use workbench_api::ai_dev_fs::file_transaction::{capture, install_temp, remove, restore};
use workbench_api::app::AppState;
use workbench_api::db::Database;
use workbench_api::db::DbError;
use workbench_api::domain::ids::RunId;
use workbench_api::services::evidence_service::EvidenceService;

#[test]
fn file_transaction_installs_and_restores_exact_bytes() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    let path = project.join(".ai-dev/evidence/task/run/reviewer.md");
    let snapshot = capture(&project, &path).unwrap();

    install_temp(&project, &path, b"review evidence\n").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"review evidence\n");

    restore(&project, &snapshot).unwrap();
    assert!(!path.exists());
}

#[test]
fn file_transaction_rejects_a_symlinked_destination_parent() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    let outside = root.path().join("outside");
    fs::create_dir(&project).unwrap();
    fs::create_dir(&outside).unwrap();
    fs::create_dir(project.join(".ai-dev")).unwrap();
    symlink(&outside, project.join(".ai-dev/evidence")).unwrap();
    let path = project.join(".ai-dev/evidence/task/run/reviewer.md");

    let error = install_temp(&project, &path, b"must not escape\n").unwrap_err();

    assert!(error.to_string().contains("workflow context"));
    assert!(!outside.join("task/run/reviewer.md").exists());
}

#[test]
fn file_transaction_remove_rejects_an_internal_symlinked_destination_parent() {
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("project");
    let product_dir = project.join("src");
    fs::create_dir_all(project.join(".ai-dev")).unwrap();
    fs::create_dir_all(&product_dir).unwrap();
    let product_file = product_dir.join("keep.md");
    fs::write(&product_file, "must remain\n").unwrap();
    symlink(&product_dir, project.join(".ai-dev/acceptance")).unwrap();

    let error = remove(&project, &project.join(".ai-dev/acceptance/keep.md")).unwrap_err();

    assert!(matches!(error, DbError::ContextMismatch));
    assert_eq!(fs::read_to_string(product_file).unwrap(), "must remain\n");
}

#[test]
fn file_transaction_remove_and_restore_reject_dangling_symlinks() {
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("project");
    fs::create_dir_all(project.join(".ai-dev")).unwrap();

    let remove_path = project.join(".ai-dev/remove.md");
    symlink(project.join("missing-remove-target"), &remove_path).unwrap();
    let remove_error = remove(&project, &remove_path).unwrap_err();

    let restore_path = project.join(".ai-dev/restore.md");
    let snapshot = capture(&project, &restore_path).unwrap();
    symlink(project.join("missing-restore-target"), &restore_path).unwrap();
    let restore_error = restore(&project, &snapshot).unwrap_err();

    assert!(matches!(remove_error, DbError::ContextMismatch));
    assert!(matches!(restore_error, DbError::ContextMismatch));
    assert!(fs::symlink_metadata(remove_path)
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(fs::symlink_metadata(restore_path)
        .unwrap()
        .file_type()
        .is_symlink());
}

#[test]
fn finalizer_writes_and_verifies_idempotent_completion_evidence() {
    let fixture = CompletionFixture::new();
    let service = EvidenceService::new(fixture.db.clone());

    let first = service
        .finalize(&RunId::new("run_final"), "iteration_final")
        .unwrap();
    let first_bytes = fixture.final_bytes();
    let second = service
        .finalize(&RunId::new("run_final"), "iteration_final")
        .unwrap();

    assert_eq!(first, second);
    assert_eq!(first_bytes, fixture.final_bytes());
    assert_eq!(fixture.count("change_summaries"), 1);
    assert_eq!(
        fixture.count_where("evidence_items", "kind = 'evidence_manifest'"),
        1
    );
    for legacy in ["evidence.md", "test-output.md", "browser-check.md"] {
        assert_eq!(
            fs::read(fixture.evidence_dir().join(legacy)).unwrap(),
            format!("legacy {legacy}\n").as_bytes()
        );
    }

    let reviewer = fs::read_to_string(fixture.evidence_dir().join("reviewer.md")).unwrap();
    assert!(reviewer.contains("approved"));
    assert!(reviewer.contains("Criterion A"));
    let change_summary =
        fs::read_to_string(fixture.changes_dir().join("change-summary.md")).unwrap();
    assert!(change_summary.contains("Implemented feature A"));
    let file_changes = fs::read_to_string(fixture.changes_dir().join("file-changes.md")).unwrap();
    assert!(file_changes.contains("src/actual.rs"));
    assert!(!file_changes.contains("maker-only.rs"));

    let manifest_bytes = fs::read(fixture.evidence_dir().join("manifest.json")).unwrap();
    assert_eq!(sha256(&manifest_bytes), first.manifest_hash);
    let manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes).unwrap();
    for artifact in manifest["artifacts"].as_array().unwrap() {
        let path = fixture.project.join(artifact["path"].as_str().unwrap());
        assert_eq!(sha256(&fs::read(path).unwrap()), artifact["sha256"]);
    }
    service.integrity_check(&RunId::new("run_final")).unwrap();
}

#[test]
fn finalizer_restores_files_when_database_commit_fails() {
    let fixture = CompletionFixture::new();
    fixture
        .connection()
        .execute_batch(
            "CREATE TRIGGER fail_change_summary BEFORE INSERT ON change_summaries
         BEGIN SELECT RAISE(ABORT, 'injected completion failure'); END;",
        )
        .unwrap();
    let service = EvidenceService::new(fixture.db.clone());

    let error = service
        .finalize(&RunId::new("run_final"), "iteration_final")
        .unwrap_err();

    assert!(error.to_string().contains("injected completion failure"));
    assert!(!fixture.evidence_dir().join("reviewer.md").exists());
    assert!(!fixture.evidence_dir().join("manifest.json").exists());
    assert!(!fixture.changes_dir().join("change-summary.md").exists());
    assert!(!fixture.changes_dir().join("file-changes.md").exists());
    assert_eq!(fixture.count("change_summaries"), 0);
}

#[test]
fn integrity_check_detects_artifact_drift_without_repairing_it() {
    let fixture = CompletionFixture::new();
    let service = EvidenceService::new(fixture.db.clone());
    service
        .finalize(&RunId::new("run_final"), "iteration_final")
        .unwrap();
    fixture
        .connection()
        .execute_batch(
            "UPDATE runs SET status = 'passed' WHERE id = 'run_final';
             UPDATE internal_tasks SET status = 'passed' WHERE id = 'task_final';
             UPDATE demands SET status = 'awaiting_acceptance' WHERE id = 'demand_final';",
        )
        .unwrap();
    let reviewer = fixture.evidence_dir().join("reviewer.md");
    fs::write(&reviewer, "tampered\n").unwrap();

    let error = service
        .integrity_check(&RunId::new("run_final"))
        .unwrap_err();
    let finalize_error = service
        .finalize(&RunId::new("run_final"), "iteration_final")
        .unwrap_err();

    assert!(error.to_string().contains("integrity"));
    assert!(finalize_error.to_string().contains("integrity"));
    assert_eq!(fs::read_to_string(reviewer).unwrap(), "tampered\n");
    let issues = service.audit_passed_runs().unwrap();
    let replayed_issues = service.audit_passed_runs().unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(replayed_issues.len(), 1);
    assert_eq!(issues[0].run_id, RunId::new("run_final"));
    assert_eq!(
        fixture.count_where(
            "run_events",
            "event_type = 'completion_evidence_integrity_failed'"
        ),
        1
    );
}

#[test]
fn integrity_check_rejects_manifest_binding_drift_even_with_updated_hash_metadata() {
    let fixture = CompletionFixture::new();
    let service = EvidenceService::new(fixture.db.clone());
    service
        .finalize(&RunId::new("run_final"), "iteration_final")
        .unwrap();
    fixture
        .connection()
        .execute_batch(
            "UPDATE runs SET status = 'passed' WHERE id = 'run_final';
             UPDATE internal_tasks SET status = 'passed' WHERE id = 'task_final';
             UPDATE demands SET status = 'awaiting_acceptance' WHERE id = 'demand_final';",
        )
        .unwrap();
    let manifest_path = fixture.evidence_dir().join("manifest.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    manifest["task_id"] = serde_json::json!("task_tampered");
    let mut manifest_bytes = serde_json::to_vec_pretty(&manifest).unwrap();
    manifest_bytes.push(b'\n');
    fs::write(&manifest_path, &manifest_bytes).unwrap();
    fixture
        .connection()
        .execute(
            "UPDATE evidence_items
             SET metadata_json = json_set(metadata_json, '$.manifest_hash', ?1)
             WHERE run_id = 'run_final' AND kind = 'evidence_manifest'",
            [sha256(&manifest_bytes)],
        )
        .unwrap();

    let error = service
        .integrity_check(&RunId::new("run_final"))
        .unwrap_err();

    assert!(error.to_string().contains("bindings"));
}

#[test]
fn app_startup_audits_historical_passed_runs_idempotently() {
    let fixture = CompletionFixture::new();
    fixture
        .connection()
        .execute_batch(
            "UPDATE runs SET status = 'passed' WHERE id = 'run_final';
             UPDATE internal_tasks SET status = 'passed' WHERE id = 'task_final';
             UPDATE demands SET status = 'awaiting_acceptance' WHERE id = 'demand_final';",
        )
        .unwrap();

    AppState::new_reconciled(
        fixture.db.clone(),
        "token".to_string(),
        "http://127.0.0.1:5173".parse().unwrap(),
    )
    .unwrap();
    AppState::new_reconciled(
        fixture.db.clone(),
        "token".to_string(),
        "http://127.0.0.1:5173".parse().unwrap(),
    )
    .unwrap();

    assert_eq!(
        fixture.count_where(
            "run_events",
            "event_type = 'completion_evidence_integrity_failed'"
        ),
        1
    );
}

#[test]
fn finalizer_rejects_a_tampered_passed_disposition_candidate() {
    let fixture = CompletionFixture::new();
    fixture
        .connection()
        .execute(
            "UPDATE reviewer_results SET status = 'changes_requested'
             WHERE iteration_id = 'iteration_final'",
            [],
        )
        .unwrap();
    let service = EvidenceService::new(fixture.db.clone());

    let error = service
        .finalize(&RunId::new("run_final"), "iteration_final")
        .unwrap_err();

    assert!(error.to_string().contains("not an evidence-finalizable"));
    assert!(!fixture.evidence_dir().join("manifest.json").exists());
}

#[test]
fn finalizer_rejects_a_manifest_bound_to_another_final_iteration() {
    let fixture = CompletionFixture::new();
    let service = EvidenceService::new(fixture.db.clone());
    service
        .finalize(&RunId::new("run_final"), "iteration_final")
        .unwrap();
    fixture
        .connection()
        .execute_batch(
            "UPDATE runs SET status = 'passed' WHERE id = 'run_final';
             UPDATE internal_tasks SET status = 'passed' WHERE id = 'task_final';
             UPDATE demands SET status = 'awaiting_acceptance' WHERE id = 'demand_final';",
        )
        .unwrap();
    let before = fixture.final_bytes();

    let error = service
        .finalize(&RunId::new("run_final"), "iteration_other")
        .unwrap_err();

    assert!(error.to_string().contains("different final iteration"));
    assert_eq!(fixture.final_bytes(), before);
    assert_eq!(
        fixture.count_where("evidence_items", "kind = 'evidence_manifest'"),
        1
    );
}

#[test]
fn finalizer_rejects_a_passed_candidate_that_is_not_the_latest_iteration() {
    let fixture = CompletionFixture::new();
    fixture
        .connection()
        .execute(
            "INSERT INTO run_iterations
             (id, run_id, sequence, status, observed_state_hash, finished_at)
             VALUES ('iteration_later', 'run_final', 2, 'completed', 'later-state', CURRENT_TIMESTAMP)",
            [],
        )
        .unwrap();
    let service = EvidenceService::new(fixture.db.clone());

    let error = service
        .finalize(&RunId::new("run_final"), "iteration_final")
        .unwrap_err();

    assert!(error.to_string().contains("not an evidence-finalizable"));
    assert!(!fixture.evidence_dir().join("manifest.json").exists());
}

struct CompletionFixture {
    _temp: tempfile::TempDir,
    db: Database,
    database_path: PathBuf,
    project: PathBuf,
}

impl CompletionFixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().join("project");
        fs::create_dir_all(project.join("src")).unwrap();
        fs::write(project.join("src/actual.rs"), "pub fn actual() {}\n").unwrap();
        let database_path = temp.path().join("workbench.db");
        let db = Database::open(&database_path).unwrap();
        let fixture = Self {
            _temp: temp,
            db,
            database_path,
            project,
        };
        fixture.seed();
        fixture
    }

    fn seed(&self) {
        let evidence_dir = self.evidence_dir();
        fs::create_dir_all(&evidence_dir).unwrap();
        for legacy in ["evidence.md", "test-output.md", "browser-check.md"] {
            fs::write(evidence_dir.join(legacy), format!("legacy {legacy}\n")).unwrap();
        }
        let connection = self.connection();
        connection.execute_batch(&format!(
            r#"
            INSERT INTO projects (id, name, root_path, ai_dev_path, status)
            VALUES ('project_final', 'Final', '{root}', '{root}/.ai-dev', 'active');
            INSERT INTO demands (id, project_id, title, raw_text, status)
            VALUES ('demand_final', 'project_final', 'Demand', 'Demand body', 'executing');
            INSERT INTO source_of_truth_snapshots
              (id, demand_id, version, status, content_hash, manifest_path,
               project_sot_path, prd_path, architecture_path, ui_spec_path,
               test_plan_path, acceptance_path, decision_boundary_path)
            VALUES ('snapshot_final', 'demand_final', 1, 'current', 'snapshot-hash',
                    '{root}/snapshot.json', '{root}/PROJECT.md', '{root}/PRD.md',
                    '{root}/ARCHITECTURE.md', '{root}/UI_SPEC.md', '{root}/TEST_PLAN.md',
                    '{root}/ACCEPTANCE.md', '{root}/DECISION_BOUNDARY.md');
            INSERT INTO user_stories
              (id, demand_id, source_snapshot_id, title, body, status)
            VALUES ('story_final', 'demand_final', 'snapshot_final', 'Story', 'Body', 'ready');
            INSERT INTO internal_tasks
              (id, story_id, demand_id, project_id, source_snapshot_id, title, body,
               status, task_context_hash)
            VALUES ('task_final', 'story_final', 'demand_final', 'project_final',
                    'snapshot_final', 'Task', 'Task body', 'verifying', 'task-hash');
            INSERT INTO loop_contracts
              (id, project_id, demand_id, task_id, source_snapshot_id, source_snapshot_hash,
               task_context_hash, version, status, loop_type, goal,
               success_criteria_json, evidence_required_json)
            VALUES ('contract_final', 'project_final', 'demand_final', 'task_final',
                    'snapshot_final', 'snapshot-hash', 'task-hash', 1, 'confirmed',
                    'task_development', 'Finish task', '["Criterion A"]', '["Evidence A"]');
            UPDATE internal_tasks SET loop_contract_id = 'contract_final' WHERE id = 'task_final';
            INSERT INTO runs
              (id, task_id, loop_contract_id, source_snapshot_id, source_snapshot_hash,
               task_context_hash, adapter_kind, status, attempt, started_at)
            VALUES ('run_final', 'task_final', 'contract_final', 'snapshot_final',
                    'snapshot-hash', 'task-hash', 'fake', 'reviewing', 1, CURRENT_TIMESTAMP);
            INSERT INTO run_iterations
              (id, run_id, sequence, status, observed_state_hash, finished_at)
            VALUES ('iteration_final', 'run_final', 1, 'completed', 'state-hash', CURRENT_TIMESTAMP);
            INSERT INTO iteration_results
              (id, iteration_id, status, observed_state_hash, changed_files_json, summary,
               change_summary, completion_recommended, metadata_json)
            VALUES ('result_final', 'iteration_final', 'changed', 'state-hash',
                    '["src/actual.rs"]', 'Done', 'Implemented feature A', 1,
                    '{{"adapter_reported_changed_files":["maker-only.rs"]}}');
            INSERT INTO verification_results
              (id, iteration_id, status, summary, evidence_json)
            VALUES ('verification_final', 'iteration_final', 'passed', 'All passed',
                    '{{"artifacts":{{"evidence":".ai-dev/evidence/task_final/run_final/evidence.md","test_output":".ai-dev/evidence/task_final/run_final/test-output.md","browser_check":".ai-dev/evidence/task_final/run_final/browser-check.md"}}}}');
            INSERT INTO reviewer_results
              (id, iteration_id, status, findings_json, finding_details_json, summary,
               criterion_results_json, evidence_results_json,
               criterion_evidence_refs_json, evidence_evidence_refs_json,
               source_snapshot_id, source_snapshot_hash)
            VALUES ('review_final', 'iteration_final', 'approved', '[]', '[]', 'Approved',
                    '{{"Criterion A":true}}', '{{"Evidence A":true}}',
                    '{{"Criterion A":["src/actual.rs"]}}',
                    '{{"Evidence A":[".ai-dev/evidence/task_final/run_final/evidence.md"]}}',
                    'snapshot_final', 'snapshot-hash');
            INSERT INTO coordinator_dispositions (id, iteration_id, disposition, reason_json)
            VALUES ('disposition_final', 'iteration_final', 'passed', '{{}}');
            INSERT INTO evidence_items
              (id, project_id, demand_id, task_id, run_id, kind, title, status,
               artifact_path, summary, metadata_json)
            VALUES
              ('evidence_final', 'project_final', 'demand_final', 'task_final', 'run_final',
               'verification_summary', 'Verification', 'passed',
               '.ai-dev/evidence/task_final/run_final/evidence.md', 'passed', '{{}}'),
              ('test_output_final', 'project_final', 'demand_final', 'task_final', 'run_final',
               'verification_command', 'Test', 'passed',
               '.ai-dev/evidence/task_final/run_final/test-output.md', 'passed', '{{}}'),
              ('browser_final', 'project_final', 'demand_final', 'task_final', 'run_final',
               'browser_verification', 'Browser', 'passed',
               '.ai-dev/evidence/task_final/run_final/browser-check.md', 'not applicable', '{{}}');
            "#,
            root = self.project.display()
        )).unwrap();
    }

    fn connection(&self) -> Connection {
        Connection::open(&self.database_path).unwrap()
    }

    fn evidence_dir(&self) -> PathBuf {
        self.project.join(".ai-dev/evidence/task_final/run_final")
    }

    fn changes_dir(&self) -> PathBuf {
        self.project.join(".ai-dev/changes/task_final/run_final")
    }

    fn final_bytes(&self) -> Vec<Vec<u8>> {
        [
            self.evidence_dir().join("reviewer.md"),
            self.evidence_dir().join("manifest.json"),
            self.changes_dir().join("change-summary.md"),
            self.changes_dir().join("file-changes.md"),
        ]
        .into_iter()
        .map(|path| fs::read(path).unwrap())
        .collect()
    }

    fn count(&self, table: &str) -> i64 {
        self.count_where(table, "1 = 1")
    }

    fn count_where(&self, table: &str, predicate: &str) -> i64 {
        self.connection()
            .query_row(
                &format!("SELECT COUNT(*) FROM {table} WHERE {predicate}"),
                [],
                |row| row.get(0),
            )
            .unwrap()
    }
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
