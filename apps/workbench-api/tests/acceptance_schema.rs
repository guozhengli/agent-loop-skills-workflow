use std::path::Path;

use rusqlite::{params, Connection, ErrorCode};
use workbench_api::db::Database;

const REQUIRED_TABLES: [&str; 2] = ["acceptance_write_intents", "acceptance_records"];
const REQUIRED_INDEXES: [&str; 6] = [
    "one_acceptance_per_run",
    "one_feedback_per_candidate",
    "run_event_sequence",
    "one_change_summary_per_run",
    "runs_latest_by_task",
    "acceptance_latest_by_demand",
];

#[test]
fn acceptance_migration_creates_required_tables_columns_and_indexes() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workbench.db");

    let database = Database::open(&path).unwrap();
    drop(database);
    let connection = Connection::open(path).unwrap();

    for table in REQUIRED_TABLES {
        assert!(object_exists(&connection, "table", table));
    }
    assert!(column_exists(
        &connection,
        "runs",
        "cancellation_requested_at"
    ));
    assert!(column_exists(
        &connection,
        "reviewer_results",
        "finding_details_json"
    ));
    assert!(column_exists(
        &connection,
        "reviewer_results",
        "criterion_evidence_refs_json"
    ));
    assert!(column_exists(
        &connection,
        "reviewer_results",
        "evidence_evidence_refs_json"
    ));
    for index in REQUIRED_INDEXES {
        assert!(object_exists(&connection, "index", index));
    }
}

#[test]
fn acceptance_uniqueness_constraints_reject_duplicate_owners() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workbench.db");
    let database = Database::open(&path).unwrap();
    drop(database);
    let connection = Connection::open(path).unwrap();
    seed_workflow(&connection);

    connection
        .execute(
            "INSERT INTO acceptance_write_intents
             (id, acceptance_id, run_id, decision_json, expected_state_json,
              projection_json, status)
             VALUES ('intent_1', 'acceptance_1', 'run_1', '{}', '{}', '{}', 'prepared')",
            [],
        )
        .unwrap();
    assert_unique_violation(connection.execute(
        "INSERT INTO acceptance_write_intents
         (id, acceptance_id, run_id, decision_json, expected_state_json,
          projection_json, status)
         VALUES ('intent_2', 'acceptance_2', 'run_1', '{}', '{}', '{}', 'failed')",
        [],
    ));

    insert_acceptance(&connection, "acceptance_1", "run_1").unwrap();
    assert_unique_violation(insert_acceptance(&connection, "acceptance_2", "run_1"));

    connection
        .execute(
            "INSERT INTO feedback (id, knowledge_candidate_id, value)
             VALUES ('feedback_1', 'knowledge_1', 1)",
            [],
        )
        .unwrap();
    assert_unique_violation(connection.execute(
        "INSERT INTO feedback (id, knowledge_candidate_id, value)
         VALUES ('feedback_2', 'knowledge_1', 0)",
        [],
    ));

    connection
        .execute(
            "INSERT INTO run_events (run_id, seq, event_type, payload_json)
             VALUES ('run_1', 1, 'first', '{}')",
            [],
        )
        .unwrap();
    assert_unique_violation(connection.execute(
        "INSERT INTO run_events (run_id, seq, event_type, payload_json)
         VALUES ('run_1', 1, 'second', '{\"different\":true}')",
        [],
    ));

    connection
        .execute(
            "INSERT INTO change_summaries (id, task_id, run_id, summary_path, status)
             VALUES ('summary_1', 'task_1', 'run_1', '/tmp/one.md', 'ready')",
            [],
        )
        .unwrap();
    assert_unique_violation(connection.execute(
        "INSERT INTO change_summaries (id, task_id, run_id, summary_path, status)
         VALUES ('summary_2', 'task_1', 'run_1', '/tmp/two.md', 'ready')",
        [],
    ));
}

#[test]
fn acceptance_write_intent_is_recovery_metadata_not_a_final_decision() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workbench.db");
    let database = Database::open(&path).unwrap();
    drop(database);
    let connection = Connection::open(path).unwrap();
    seed_workflow(&connection);

    connection
        .execute(
            "INSERT INTO acceptance_write_intents
             (id, acceptance_id, run_id, decision_json, expected_state_json,
              projection_json, status)
             VALUES ('intent_1', 'acceptance_1', 'run_1', '{}', '{}', '{}', 'prepared')",
            [],
        )
        .unwrap();

    let counts: (i64, i64) = connection
        .query_row(
            "SELECT
               (SELECT COUNT(*) FROM acceptance_write_intents),
               (SELECT COUNT(*) FROM acceptance_records)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();

    assert_eq!(counts, (1, 0));
}

#[test]
fn duplicate_run_event_cleanup_keeps_lowest_id_even_when_payload_differs() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workbench.db");
    create_pre_0004_database(&path);
    let connection = Connection::open(&path).unwrap();
    seed_workflow(&connection);
    connection
        .execute(
            "INSERT INTO run_events (run_id, seq, event_type, payload_json)
             VALUES ('run_1', 7, 'first', '{\"value\":1}')",
            [],
        )
        .unwrap();
    let lowest_id = connection.last_insert_rowid();
    connection
        .execute(
            "INSERT INTO run_events (run_id, seq, event_type, payload_json)
             VALUES ('run_1', 7, 'later', '{\"value\":2}')",
            [],
        )
        .unwrap();
    drop(connection);

    let database = Database::open(&path).unwrap();
    drop(database);
    let connection = Connection::open(path).unwrap();
    let rows: Vec<(i64, String)> = connection
        .prepare("SELECT id, payload_json FROM run_events WHERE run_id = 'run_1' AND seq = 7")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();

    assert_eq!(rows, vec![(lowest_id, "{\"value\":1}".to_owned())]);
}

#[test]
fn legacy_duplicate_feedback_and_change_summaries_keep_lowest_rowid() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workbench.db");
    create_pre_0004_database(&path);
    let connection = Connection::open(&path).unwrap();
    seed_workflow(&connection);

    connection
        .execute(
            "INSERT INTO feedback (id, knowledge_candidate_id, value, note)
             VALUES ('feedback_first', 'knowledge_1', 1, 'keep me')",
            [],
        )
        .unwrap();
    let feedback_rowid = connection.last_insert_rowid();
    connection
        .execute(
            "INSERT INTO feedback (id, knowledge_candidate_id, value, note)
             VALUES ('feedback_later', 'knowledge_1', -1, 'discard me')",
            [],
        )
        .unwrap();

    connection
        .execute(
            "INSERT INTO change_summaries (id, task_id, run_id, summary_path, status)
             VALUES ('summary_first', 'task_1', 'run_1', '/tmp/first.md', 'ready')",
            [],
        )
        .unwrap();
    let summary_rowid = connection.last_insert_rowid();
    connection
        .execute(
            "INSERT INTO change_summaries (id, task_id, run_id, summary_path, status)
             VALUES ('summary_later', 'task_1', 'run_1', '/tmp/later.md', 'ready')",
            [],
        )
        .unwrap();
    drop(connection);

    let database = Database::open(&path).unwrap();
    drop(database);
    let connection = Connection::open(path).unwrap();
    let feedback: Vec<(i64, String, i64, String)> = connection
        .prepare(
            "SELECT rowid, id, value, note
             FROM feedback
             WHERE knowledge_candidate_id = 'knowledge_1'",
        )
        .unwrap()
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let summaries: Vec<(i64, String, String)> = connection
        .prepare(
            "SELECT rowid, id, summary_path
             FROM change_summaries
             WHERE run_id = 'run_1'",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();

    assert_eq!(
        feedback,
        vec![(
            feedback_rowid,
            "feedback_first".to_owned(),
            1,
            "keep me".to_owned()
        )]
    );
    assert_eq!(
        summaries,
        vec![(
            summary_rowid,
            "summary_first".to_owned(),
            "/tmp/first.md".to_owned()
        )]
    );
}

#[test]
fn failed_acceptance_migration_rolls_back_cleanup_and_added_columns() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workbench.db");
    create_pre_0004_database(&path);
    let connection = Connection::open(&path).unwrap();
    seed_workflow(&connection);
    connection
        .execute_batch(
            "INSERT INTO run_events (run_id, seq, event_type, payload_json)
             VALUES ('run_1', 9, 'first', '{}');
             INSERT INTO run_events (run_id, seq, event_type, payload_json)
             VALUES ('run_1', 9, 'later', '{}');
             CREATE TABLE one_change_summary_per_run (id INTEGER PRIMARY KEY);",
        )
        .unwrap();
    drop(connection);

    assert!(Database::open(&path).is_err());

    let connection = Connection::open(path).unwrap();
    let duplicate_count: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM run_events WHERE run_id = 'run_1' AND seq = 9",
            [],
            |row| row.get(0),
        )
        .unwrap();

    assert_eq!(duplicate_count, 2);
    assert!(!column_exists(
        &connection,
        "runs",
        "cancellation_requested_at"
    ));
    assert!(!column_exists(
        &connection,
        "reviewer_results",
        "finding_details_json"
    ));
}

#[test]
fn partial_acceptance_migration_states_recover_idempotently() {
    for state in [
        PartialState::None,
        PartialState::CancellationColumn,
        PartialState::FindingDetailsColumn,
        PartialState::Tables,
        PartialState::FullyMigrated,
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(format!("{state:?}.db"));
        create_pre_0004_database(&path);
        apply_partial_state(&path, state);

        if matches!(state, PartialState::Tables) {
            let connection = Connection::open(&path).unwrap();
            for table in REQUIRED_TABLES {
                assert!(object_exists(&connection, "table", table));
            }
            assert!(!column_exists(
                &connection,
                "runs",
                "cancellation_requested_at"
            ));
            assert!(!column_exists(
                &connection,
                "reviewer_results",
                "finding_details_json"
            ));
            for index in REQUIRED_INDEXES {
                assert!(!object_exists(&connection, "index", index));
            }
        }

        let database = Database::open(&path).unwrap();
        drop(database);
        let reopened = Database::open(&path).unwrap();
        drop(reopened);
        let connection = Connection::open(path).unwrap();

        assert!(column_exists(
            &connection,
            "runs",
            "cancellation_requested_at"
        ));
        assert!(column_exists(
            &connection,
            "reviewer_results",
            "finding_details_json"
        ));
        assert!(column_exists(
            &connection,
            "reviewer_results",
            "criterion_evidence_refs_json"
        ));
        assert!(column_exists(
            &connection,
            "reviewer_results",
            "evidence_evidence_refs_json"
        ));
        for table in REQUIRED_TABLES {
            assert!(object_exists(&connection, "table", table));
        }
        for index in REQUIRED_INDEXES {
            assert!(object_exists(&connection, "index", index));
        }
    }
}

#[test]
fn reopening_on_disk_database_preserves_acceptance_records() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("state/workbench.db");
    let database = Database::open(&path).unwrap();
    drop(database);
    let connection = Connection::open(&path).unwrap();
    seed_workflow(&connection);
    insert_acceptance(&connection, "acceptance_persisted", "run_1").unwrap();
    drop(connection);

    let reopened = Database::open(&path).unwrap();
    drop(reopened);
    let connection = Connection::open(path).unwrap();
    let record_hash: String = connection
        .query_row(
            "SELECT record_hash FROM acceptance_records WHERE id = 'acceptance_persisted'",
            [],
            |row| row.get(0),
        )
        .unwrap();

    assert_eq!(record_hash, "record-hash");
}

#[derive(Debug, Clone, Copy)]
enum PartialState {
    None,
    CancellationColumn,
    FindingDetailsColumn,
    Tables,
    FullyMigrated,
}

fn create_pre_0004_database(path: &Path) {
    let connection = Connection::open(path).unwrap();
    connection
        .execute_batch(include_str!("../migrations/0001_initial.sql"))
        .unwrap();
    connection
        .execute_batch(include_str!("../migrations/0002_agentic_loop.sql"))
        .unwrap();
    connection
        .execute_batch(include_str!("../migrations/0003_verification_registry.sql"))
        .unwrap();
}

fn apply_partial_state(path: &Path, state: PartialState) {
    let connection = Connection::open(path).unwrap();
    match state {
        PartialState::None => {}
        PartialState::CancellationColumn => {
            connection
                .execute_batch("ALTER TABLE runs ADD COLUMN cancellation_requested_at TEXT;")
                .unwrap();
        }
        PartialState::FindingDetailsColumn => {
            connection
                .execute_batch(
                    "ALTER TABLE reviewer_results
                     ADD COLUMN finding_details_json TEXT NOT NULL DEFAULT '[]';",
                )
                .unwrap();
        }
        PartialState::Tables => {
            connection
                .execute_batch(
                    "CREATE TABLE acceptance_write_intents (
                       id TEXT PRIMARY KEY,
                       acceptance_id TEXT NOT NULL,
                       knowledge_candidate_id TEXT,
                       run_id TEXT NOT NULL UNIQUE REFERENCES runs(id) ON DELETE CASCADE,
                       decision_json TEXT NOT NULL,
                       expected_state_json TEXT NOT NULL,
                       projection_json TEXT NOT NULL,
                       status TEXT NOT NULL CHECK (status IN ('prepared', 'failed')),
                       failure_reason TEXT,
                       created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                       updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
                     );

                     CREATE TABLE acceptance_records (
                       id TEXT PRIMARY KEY,
                       project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
                       demand_id TEXT NOT NULL REFERENCES demands(id) ON DELETE CASCADE,
                       task_id TEXT NOT NULL REFERENCES internal_tasks(id) ON DELETE CASCADE,
                       run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE RESTRICT,
                       policy_id TEXT NOT NULL,
                       policy_version TEXT NOT NULL,
                       policy_hash TEXT NOT NULL,
                       policy_acknowledgement_id TEXT NOT NULL
                         REFERENCES project_policy_acknowledgements(id) ON DELETE RESTRICT,
                       decision TEXT NOT NULL CHECK (decision IN ('accepted', 'change_requested')),
                       reason TEXT,
                       source_snapshot_id TEXT NOT NULL
                         REFERENCES source_of_truth_snapshots(id) ON DELETE RESTRICT,
                       source_snapshot_hash TEXT NOT NULL,
                       task_context_hash TEXT NOT NULL,
                       loop_contract_id TEXT NOT NULL REFERENCES loop_contracts(id) ON DELETE RESTRICT,
                       loop_contract_hash TEXT NOT NULL,
                       evidence_manifest_hash TEXT NOT NULL,
                       change_summary_hash TEXT NOT NULL,
                       reviewer_result_hash TEXT NOT NULL,
                       knowledge_candidate_id TEXT
                         REFERENCES knowledge_candidates(id) ON DELETE RESTRICT,
                       record_path TEXT NOT NULL,
                       record_hash TEXT NOT NULL,
                       created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                       FOREIGN KEY (policy_id, policy_version, policy_hash)
                         REFERENCES system_loop_policies(policy_id, version, content_hash)
                         ON DELETE RESTRICT
                     );",
                )
                .unwrap();
        }
        PartialState::FullyMigrated => {
            connection
                .execute_batch(
                    "ALTER TABLE runs ADD COLUMN cancellation_requested_at TEXT;
                     ALTER TABLE reviewer_results
                     ADD COLUMN finding_details_json TEXT NOT NULL DEFAULT '[]';",
                )
                .unwrap();
            connection
                .execute_batch(include_str!("../migrations/0004_evidence_acceptance.sql"))
                .unwrap();
        }
    }
}

fn seed_workflow(connection: &Connection) {
    connection
        .execute_batch(
            r#"INSERT INTO projects (id, name, root_path, ai_dev_path, status)
               VALUES ('project_1', 'Project', '/tmp/project', '/tmp/project/.ai-dev', 'active');
               INSERT INTO system_loop_policies
                 (policy_id, version, content_hash, definition_json, contract_path)
               VALUES ('acceptance', '1', 'policy-hash', '{}', '/tmp/policy.json');
               INSERT INTO project_policy_acknowledgements
                 (id, project_id, policy_id, policy_version, policy_hash)
               VALUES ('policy_ack_1', 'project_1', 'acceptance', '1', 'policy-hash');
               INSERT INTO demands (id, project_id, title, raw_text, status)
               VALUES ('demand_1', 'project_1', 'Demand', 'Body', 'planned');
               INSERT INTO source_of_truth_snapshots
                 (id, demand_id, version, status, content_hash, manifest_path,
                  project_sot_path, prd_path, architecture_path, ui_spec_path,
                  test_plan_path, acceptance_path)
               VALUES ('snapshot_1', 'demand_1', 1, 'current', 'snapshot-hash',
                       '/tmp/manifest', '/tmp/project', '/tmp/prd', '/tmp/architecture',
                       '/tmp/ui', '/tmp/test', '/tmp/acceptance');
               INSERT INTO user_stories
                 (id, demand_id, source_snapshot_id, title, body, status)
               VALUES ('story_1', 'demand_1', 'snapshot_1', 'Story', 'Body', 'ready');
               INSERT INTO internal_tasks
                 (id, story_id, project_id, demand_id, source_snapshot_id, title, body,
                  status, task_context_hash)
               VALUES ('task_1', 'story_1', 'project_1', 'demand_1', 'snapshot_1',
                       'Task', 'Body', 'ready', 'task-context-hash');
               INSERT INTO loop_contracts
                 (id, project_id, demand_id, task_id, source_snapshot_id,
                  source_snapshot_hash, task_context_hash, version, status, loop_type,
                  goal, inputs_json, allowed_actions_json, forbidden_actions_json,
                  success_criteria_json, stop_conditions_json, violation_conditions_json,
                  retry_policy_json, human_decision_points_json, evidence_required_json,
                  downstream_effects_json, decision_boundary_json,
                  verification_commands_json)
               VALUES ('contract_1', 'project_1', 'demand_1', 'task_1', 'snapshot_1',
                       'snapshot-hash', 'task-context-hash', 1, 'confirmed',
                       'task_development', 'Goal', '[]', '[]', '[]', '[]', '[]', '[]',
                       '{}', '[]', '[]', '[]', '{}', '[]');
               UPDATE internal_tasks SET loop_contract_id = 'contract_1' WHERE id = 'task_1';
               INSERT INTO runs
                 (id, task_id, loop_contract_id, source_snapshot_id, source_snapshot_hash,
                  task_context_hash, adapter_kind, status, attempt)
               VALUES ('run_1', 'task_1', 'contract_1', 'snapshot_1', 'snapshot-hash',
                       'task-context-hash', 'fake', 'passed', 1);
               INSERT INTO knowledge_candidates
                 (id, project_id, demand_id, task_id, title, body, status, source_kind)
               VALUES ('knowledge_1', 'project_1', 'demand_1', 'task_1', 'Knowledge',
                       'Body', 'suggested', 'run');"#,
        )
        .unwrap();
}

fn insert_acceptance(connection: &Connection, id: &str, run_id: &str) -> rusqlite::Result<usize> {
    connection.execute(
        "INSERT INTO acceptance_records
         (id, project_id, demand_id, task_id, run_id, policy_id, policy_version,
          policy_hash, policy_acknowledgement_id, decision, source_snapshot_id,
          source_snapshot_hash, task_context_hash, loop_contract_id,
          loop_contract_hash, evidence_manifest_hash, change_summary_hash,
          reviewer_result_hash, knowledge_candidate_id, record_path, record_hash)
         VALUES (?1, 'project_1', 'demand_1', 'task_1', ?2, 'acceptance', '1',
                 'policy-hash', 'policy_ack_1', 'accepted', 'snapshot_1',
                 'snapshot-hash', 'task-context-hash', 'contract_1',
                 'contract-hash', 'evidence-hash', 'summary-hash', 'reviewer-hash',
                 'knowledge_1', '/tmp/acceptance.json', 'record-hash')",
        params![id, run_id],
    )
}

fn object_exists(connection: &Connection, kind: &str, name: &str) -> bool {
    connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = ?1 AND name = ?2)",
            params![kind, name],
            |row| row.get(0),
        )
        .unwrap()
}

fn column_exists(connection: &Connection, table: &str, column: &str) -> bool {
    connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
            params![table, column],
            |row| row.get(0),
        )
        .unwrap()
}

fn assert_unique_violation(result: rusqlite::Result<usize>) {
    let error = result.unwrap_err();
    assert_eq!(
        error.sqlite_error_code(),
        Some(ErrorCode::ConstraintViolation)
    );
}
