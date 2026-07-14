use rusqlite::Connection;
use workbench_api::db::Database;

fn table_columns(connection: &Connection, table: &str) -> Vec<String> {
    let mut statement = connection
        .prepare(&format!(
            "SELECT name FROM pragma_table_info('{table}') ORDER BY cid"
        ))
        .unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}

fn table_sql(connection: &Connection, table: &str) -> String {
    connection
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [table],
            |row| row.get(0),
        )
        .unwrap()
}

fn seed_change_intake_context(connection: &Connection) {
    connection
        .execute_batch(
            r#"
            INSERT INTO projects (id, name, root_path, ai_dev_path, status)
            VALUES ('project_1', 'Project', '/tmp/project', '/tmp/project/.ai-dev', 'active');
            INSERT INTO system_loop_policies
              (policy_id, version, content_hash, definition_json, contract_path)
            VALUES ('policy', '1', 'policy_hash', '{}', 'policy.json');
            INSERT INTO project_policy_acknowledgements
              (id, project_id, policy_id, policy_version, policy_hash)
            VALUES ('policy_ack_1', 'project_1', 'policy', '1', 'policy_hash');
            INSERT INTO system_policy_presentations
              (policy_id, policy_version, policy_hash, locale, presentation_version,
               presentation_hash, sections_json, artifact_path)
            VALUES ('policy', '1', 'policy_hash', 'zh-CN', '1', 'presentation_hash', '[]',
                    'presentation.json');
            INSERT INTO project_policy_presentation_acknowledgements
              (id, project_id, policy_id, policy_version, policy_hash, locale,
               presentation_version, presentation_hash)
            VALUES ('presentation_ack_1', 'project_1', 'policy', '1', 'policy_hash', 'zh-CN',
                    '1', 'presentation_hash');
            INSERT INTO demands (id, project_id, title, raw_text, status)
            VALUES ('demand_1', 'project_1', 'Demand', 'Demand', 'change_requested');
            INSERT INTO discovery_sessions
              (id, project_id, demand_id, policy_id, policy_version, policy_hash,
               acknowledgement_id, status)
            VALUES ('discovery_1', 'project_1', 'demand_1', 'policy', '1', 'policy_hash',
                    'policy_ack_1', 'completed');
            INSERT INTO source_of_truth_snapshots
              (id, demand_id, discovery_session_id, version, status, content_hash,
               project_sot_path, prd_path, architecture_path, ui_spec_path, test_plan_path,
               acceptance_path)
            VALUES ('snapshot_1', 'demand_1', 'discovery_1', 1, 'current', 'snapshot_hash',
                    'sot.md', 'prd.md', 'architecture.md', 'ui.md', 'test.md', 'acceptance.md');
            INSERT INTO user_stories
              (id, demand_id, source_snapshot_id, title, body, status)
            VALUES ('story_1', 'demand_1', 'snapshot_1', 'Story', 'Story', 'completed');
            INSERT INTO internal_tasks
              (id, story_id, demand_id, project_id, source_snapshot_id, title, body, status,
               task_context_hash)
            VALUES ('task_1', 'story_1', 'demand_1', 'project_1', 'snapshot_1', 'Task', 'Task',
                    'change_requested', 'task_hash');
            INSERT INTO loop_contracts
              (id, project_id, demand_id, task_id, source_snapshot_id, source_snapshot_hash,
               task_context_hash, version, status, loop_type, goal)
            VALUES ('contract_1', 'project_1', 'demand_1', 'task_1', 'snapshot_1',
                    'snapshot_hash', 'task_hash', 1, 'confirmed', 'task', 'Goal');
            INSERT INTO runs
              (id, task_id, loop_contract_id, source_snapshot_id, source_snapshot_hash,
               task_context_hash, adapter_kind, status, attempt)
            VALUES ('run_1', 'task_1', 'contract_1', 'snapshot_1', 'snapshot_hash', 'task_hash',
                    'test', 'completed', 1);
            INSERT INTO acceptance_records
              (id, project_id, demand_id, task_id, run_id, policy_id, policy_version, policy_hash,
               policy_acknowledgement_id, decision, source_snapshot_id, source_snapshot_hash,
               task_context_hash, loop_contract_id, loop_contract_hash, evidence_manifest_hash,
               change_summary_hash, reviewer_result_hash, record_path, record_hash)
            VALUES ('acceptance_1', 'project_1', 'demand_1', 'task_1', 'run_1', 'policy', '1',
                    'policy_hash', 'policy_ack_1', 'change_requested', 'snapshot_1',
                    'snapshot_hash', 'task_hash', 'contract_1', 'contract_hash', 'evidence_hash',
                    'summary_hash', 'reviewer_hash', 'acceptance.md', 'acceptance_hash');
            "#,
        )
        .unwrap();
}

fn insert_change_intake_session(
    connection: &Connection,
    id: &str,
    acceptance_id: &str,
    status: &str,
) -> rusqlite::Result<usize> {
    connection.execute(
        "INSERT INTO change_intake_sessions
         (id, project_id, demand_id, acceptance_id, run_id, task_id, loop_contract_id,
          source_snapshot_id, policy_id, policy_version, policy_hash,
          policy_acknowledgement_id, presentation_locale, presentation_version,
          presentation_hash, presentation_acknowledgement_id, status, stage, context_hash,
          state_revision, draft_path)
         VALUES (?1, 'project_1', 'demand_1', ?2, 'run_1', 'task_1', 'contract_1',
                 'snapshot_1', 'policy', '1', 'policy_hash', 'policy_ack_1', 'zh-CN', '1',
                 'presentation_hash', 'presentation_ack_1', ?3, 'load_context', 'context_hash',
                 0, 'change-intake.md')",
        (id, acceptance_id, status),
    )
}

fn create_pre_0005_database(path: &std::path::Path) {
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
    connection
        .execute_batch(
            "ALTER TABLE runs ADD COLUMN cancellation_requested_at TEXT;
             ALTER TABLE reviewer_results
               ADD COLUMN finding_details_json TEXT NOT NULL DEFAULT '[]';
             ALTER TABLE reviewer_results
               ADD COLUMN criterion_evidence_refs_json TEXT NOT NULL DEFAULT '{}';
             ALTER TABLE reviewer_results
               ADD COLUMN evidence_evidence_refs_json TEXT NOT NULL DEFAULT '{}';",
        )
        .unwrap();
    connection
        .execute_batch(include_str!("../migrations/0004_evidence_acceptance.sql"))
        .unwrap();
}

fn with_migrated_connection(f: impl FnOnce(&Connection) -> rusqlite::Result<()>) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workbench.db");
    drop(Database::open(&path).unwrap());
    let connection = Connection::open(path).unwrap();
    f(&connection).unwrap();
}

#[test]
fn change_intake_migration_creates_core_tables() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workbench.db");

    let database = Database::open(&path).unwrap();
    drop(database);

    let connection = Connection::open(path).unwrap();
    for table in [
        "system_policy_presentations",
        "project_policy_presentation_acknowledgements",
        "change_intake_sessions",
        "change_intake_interactions",
        "change_intake_proposals",
        "change_intake_confirmations",
        "change_intake_materialization_intents",
        "change_intake_records",
    ] {
        let exists: bool = connection
            .query_row(
                "SELECT EXISTS(
                   SELECT 1 FROM sqlite_master
                   WHERE type = 'table' AND name = ?1
                 )",
                [table],
                |row| row.get(0),
            )
            .unwrap();
        assert!(exists, "missing table {table}");
    }
}

#[test]
fn change_intake_migration_is_idempotent_when_database_is_reopened() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workbench.db");

    drop(Database::open(&path).unwrap());
    drop(Database::open(&path).unwrap());

    let connection = Connection::open(path).unwrap();
    assert_eq!(
        table_columns(&connection, "delivery_plans")
            .iter()
            .filter(|column| column.as_str() == "origin_kind")
            .count(),
        1
    );
}

#[test]
fn presentation_tables_enforce_policy_foreign_keys_and_uniqueness() {
    with_migrated_connection(|connection| {
        connection.execute(
            "INSERT INTO projects (id, name, root_path, ai_dev_path, status)
                 VALUES ('project_1', 'Project', '/tmp/project', '/tmp/project/.ai-dev', 'active')",
            [],
        )?;
        connection.execute(
            "INSERT INTO system_loop_policies
                 (policy_id, version, content_hash, definition_json, contract_path)
                 VALUES ('policy', '1', 'hash', '{}', 'policy.json')",
            [],
        )?;
        connection.execute(
                "INSERT INTO system_policy_presentations
                 (policy_id, policy_version, policy_hash, locale, presentation_version,
                  presentation_hash, sections_json, artifact_path)
                 VALUES ('policy', '1', 'hash', 'zh-CN', '1', 'presentation_hash', '[]', 'presentation.json')",
                [],
            )?;
        assert!(connection.execute(
                "INSERT INTO system_policy_presentations
                 (policy_id, policy_version, policy_hash, locale, presentation_version,
                  presentation_hash, sections_json, artifact_path)
                 VALUES ('policy', '1', 'hash', 'zh-CN', '1', 'presentation_hash', '[]', 'duplicate.json')",
                [],
            ).is_err());
        assert!(connection.execute(
                "INSERT INTO project_policy_presentation_acknowledgements
                 (id, project_id, policy_id, policy_version, policy_hash, locale,
                  presentation_version, presentation_hash)
                 VALUES ('ack_bad', 'project_1', 'missing', '1', 'hash', 'zh-CN', '1', 'presentation_hash')",
                [],
            ).is_err());
        Ok(())
    });
}

#[test]
fn change_intake_tables_have_required_columns_checks_and_unique_bindings() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workbench.db");
    drop(Database::open(&path).unwrap());
    let connection = Connection::open(path).unwrap();

    for column in [
        "restarts_session_id",
        "presentation_locale",
        "presentation_version",
        "presentation_hash",
        "presentation_acknowledgement_id",
        "resume_status",
        "stage",
        "current_proposal_id",
        "selected_route",
        "current_delivery_disposition",
        "state_revision",
    ] {
        assert!(
            table_columns(&connection, "change_intake_sessions").contains(&column.to_owned()),
            "missing change_intake_sessions.{column}"
        );
    }

    let session_sql = table_sql(&connection, "change_intake_sessions");
    for value in [
        "created",
        "clarifying",
        "assessing",
        "awaiting_route_confirmation",
        "materializing",
        "materialization_failed",
        "completed",
        "blocked",
        "paused",
        "cancelled",
        "policy_violation",
    ] {
        assert!(
            session_sql.contains(value),
            "missing status check for {value}"
        );
    }

    let indexes: String = connection
        .query_row(
            "SELECT group_concat(sql, '\n') FROM sqlite_master
             WHERE type = 'index' AND tbl_name = 'change_intake_sessions'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(indexes.contains("materialization_failed"));
    assert!(indexes.contains("demand_id"));
    assert!(indexes.contains("acceptance_id"));

    let record_sql = table_sql(&connection, "change_intake_records");
    assert!(record_sql.contains("session_id TEXT NOT NULL UNIQUE"));
    assert!(record_sql.contains("acceptance_id TEXT NOT NULL UNIQUE"));
    assert!(record_sql.contains("confirmation_id TEXT NOT NULL UNIQUE"));
}

#[test]
fn existing_tables_gain_presentation_replacement_and_origin_columns() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workbench.db");
    drop(Database::open(&path).unwrap());
    let connection = Connection::open(path).unwrap();

    for (table, columns) in [
        (
            "discovery_sessions",
            vec![
                "presentation_locale",
                "presentation_version",
                "presentation_hash",
                "presentation_acknowledgement_id",
                "origin_change_intake_id",
            ],
        ),
        (
            "acceptance_records",
            vec![
                "presentation_locale",
                "presentation_version",
                "presentation_hash",
                "presentation_acknowledgement_id",
            ],
        ),
        (
            "internal_tasks",
            vec!["replaces_task_id", "origin_change_intake_id"],
        ),
        (
            "user_stories",
            vec!["replaces_story_id", "origin_change_intake_id"],
        ),
        (
            "loop_contracts",
            vec!["replaces_contract_id", "origin_change_intake_id"],
        ),
        (
            "demands",
            vec!["origin_change_intake_id", "parent_demand_id"],
        ),
        (
            "delivery_plans",
            vec![
                "origin_kind",
                "origin_change_intake_id",
                "replaces_delivery_plan_id",
            ],
        ),
    ] {
        let actual = table_columns(&connection, table);
        for column in columns {
            assert!(
                actual.contains(&column.to_owned()),
                "missing {table}.{column}"
            );
        }
    }

    let delivery_plan_sql = table_sql(&connection, "delivery_plans");
    assert!(delivery_plan_sql.contains("origin_kind"));
    assert!(delivery_plan_sql.contains("change_intake_replacement"));
    assert!(delivery_plan_sql.contains("session_id IS NOT NULL"));
    assert!(delivery_plan_sql.contains("session_id IS NULL"));
}

#[test]
fn delivery_plan_migration_preserves_legacy_rows_and_enforces_origin_rules() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("workbench.db");
    create_pre_0005_database(&path);
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch(
            r#"
            INSERT INTO projects (id, name, root_path, ai_dev_path, status)
            VALUES ('project_1', 'Project', '/tmp/project', '/tmp/project/.ai-dev', 'active');
            INSERT INTO system_loop_policies
              (policy_id, version, content_hash, definition_json, contract_path)
            VALUES ('policy', '1', 'hash', '{}', 'policy.json');
            INSERT INTO project_policy_acknowledgements
              (id, project_id, policy_id, policy_version, policy_hash)
            VALUES ('ack_1', 'project_1', 'policy', '1', 'hash');
            INSERT INTO demands (id, project_id, title, raw_text, status)
            VALUES ('demand_1', 'project_1', 'Demand', 'Demand', 'planned');
            INSERT INTO discovery_sessions
              (id, project_id, demand_id, policy_id, policy_version, policy_hash,
               acknowledgement_id, status)
            VALUES ('discovery_1', 'project_1', 'demand_1', 'policy', '1', 'hash', 'ack_1',
                    'completed');
            INSERT INTO source_of_truth_snapshots
              (id, demand_id, discovery_session_id, version, status, content_hash,
               project_sot_path, prd_path, architecture_path, ui_spec_path, test_plan_path,
               acceptance_path)
            VALUES ('snapshot_1', 'demand_1', 'discovery_1', 1, 'current', 'snapshot_hash',
                    'sot.md', 'prd.md', 'architecture.md', 'ui.md', 'test.md', 'acceptance.md');
            INSERT INTO delivery_plans
              (id, session_id, demand_id, source_snapshot_id, content_hash, status)
            VALUES ('legacy_plan', 'discovery_1', 'demand_1', 'snapshot_1', 'plan_hash', 'confirmed');
            "#,
        )
        .unwrap();
    drop(connection);

    drop(Database::open(&path).unwrap());
    drop(Database::open(&path).unwrap());
    let connection = Connection::open(path).unwrap();
    let legacy: (String, String, Option<String>) = connection
        .query_row(
            "SELECT session_id, origin_kind, origin_change_intake_id
             FROM delivery_plans WHERE id = 'legacy_plan'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(legacy, ("discovery_1".into(), "discovery".into(), None));

    assert!(connection
        .execute(
            "INSERT INTO delivery_plans
             (id, demand_id, source_snapshot_id, content_hash, origin_kind)
             VALUES ('invalid_discovery', 'demand_1', 'snapshot_1', 'hash', 'discovery')",
            [],
        )
        .is_err());
    assert!(connection
        .execute(
            "INSERT INTO delivery_plans
             (id, demand_id, source_snapshot_id, content_hash, origin_kind)
             VALUES ('invalid_replacement', 'demand_1', 'snapshot_1', 'hash',
                     'change_intake_replacement')",
            [],
        )
        .is_err());
}

#[test]
fn active_session_indexes_and_record_bindings_enforce_change_intake_ownership() {
    with_migrated_connection(|connection| {
        seed_change_intake_context(connection);
        insert_change_intake_session(
            connection,
            "session_failed",
            "acceptance_1",
            "materialization_failed",
        )?;
        assert!(insert_change_intake_session(
            connection,
            "session_blocked_by_failed",
            "acceptance_1",
            "created",
        )
        .is_err());

        connection.execute(
            "UPDATE change_intake_sessions SET status = 'cancelled'
                 WHERE id = 'session_failed'",
            [],
        )?;
        insert_change_intake_session(connection, "session_cancelled", "acceptance_1", "cancelled")?;
        insert_change_intake_session(
            connection,
            "session_policy_violation",
            "acceptance_1",
            "policy_violation",
        )?;
        insert_change_intake_session(connection, "session_active", "acceptance_1", "created")?;

        connection.execute(
            "INSERT INTO delivery_plans
                 (id, session_id, demand_id, source_snapshot_id, content_hash, origin_kind)
                 VALUES ('discovery_plan', 'discovery_1', 'demand_1', 'snapshot_1', 'plan_hash',
                         'discovery')",
            [],
        )?;
        connection.execute(
            "INSERT INTO delivery_plans
                 (id, demand_id, source_snapshot_id, content_hash, origin_kind,
                  origin_change_intake_id, replaces_delivery_plan_id)
                 VALUES ('replacement_plan', 'demand_1', 'snapshot_1', 'replacement_plan_hash',
                         'change_intake_replacement', 'session_active', 'discovery_plan')",
            [],
        )?;
        assert!(connection
            .execute("DELETE FROM delivery_plans WHERE id = 'discovery_plan'", [])
            .is_err());

        connection.execute(
            "INSERT INTO change_intake_proposals
                 (id, session_id, sequence, advisor_kind, context_hash, recommended_route,
                  summary, rationale, impact_json, preserved_items_json, changed_items_json,
                  route_blueprints_json, missing_questions_json, proposal_hash)
                 VALUES ('proposal_1', 'session_active', 1, 'codex', 'context_hash',
                         'implementation_correction', 'Summary', 'Rationale', '{}', '[]', '[]',
                         '{}', '[]', 'proposal_hash')",
            [],
        )?;
        connection.execute(
            "INSERT INTO change_intake_confirmations
                 (id, session_id, proposal_id, proposal_hash, recommended_route, selected_route,
                  selected_blueprint_json, subject_hash)
                 VALUES ('confirmation_1', 'session_active', 'proposal_1', 'proposal_hash',
                         'implementation_correction', 'implementation_correction', '{}',
                         'subject_hash')",
            [],
        )?;
        connection.execute(
            "INSERT INTO change_intake_records
                 (id, session_id, project_id, demand_id, acceptance_id, confirmation_id,
                  selected_route, proposal_hash, context_hash, output_refs_json,
                  presentation_locale, presentation_version, presentation_hash,
                  presentation_acknowledgement_id, record_path, record_hash)
                 VALUES ('record_1', 'session_active', 'project_1', 'demand_1', 'acceptance_1',
                         'confirmation_1', 'implementation_correction', 'proposal_hash',
                         'context_hash', '[]', 'zh-CN', '1', 'presentation_hash',
                         'presentation_ack_1', 'record.md', 'record_hash')",
            [],
        )?;
        assert!(connection
            .execute(
                "INSERT INTO change_intake_records
                 (id, session_id, project_id, demand_id, acceptance_id, confirmation_id,
                  selected_route, proposal_hash, context_hash, output_refs_json,
                  presentation_locale, presentation_version, presentation_hash,
                  presentation_acknowledgement_id, record_path, record_hash)
                 VALUES ('record_2', 'session_cancelled', 'project_1', 'demand_1', 'acceptance_1',
                         'confirmation_1', 'implementation_correction', 'proposal_hash',
                         'context_hash', '[]', 'zh-CN', '1', 'presentation_hash',
                         'presentation_ack_1', 'record-2.md', 'record_hash_2')",
                [],
            )
            .is_err());
        Ok(())
    });
}

#[test]
fn change_intake_checks_reject_invalid_enums() {
    with_migrated_connection(|connection| {
        seed_change_intake_context(connection);
        assert!(insert_change_intake_session(
            connection,
            "invalid_status",
            "acceptance_1",
            "unknown",
        )
        .is_err());
        insert_change_intake_session(connection, "session_1", "acceptance_1", "created")?;
        assert!(connection
            .execute(
                "UPDATE change_intake_sessions SET selected_route = 'unknown'
                 WHERE id = 'session_1'",
                [],
            )
            .is_err());
        assert!(connection
            .execute(
                "UPDATE change_intake_sessions SET current_delivery_disposition = 'unknown'
                 WHERE id = 'session_1'",
                [],
            )
            .is_err());
        connection.execute(
            "INSERT INTO change_intake_proposals
                 (id, session_id, sequence, advisor_kind, context_hash, recommended_route,
                  summary, rationale, impact_json, preserved_items_json, changed_items_json,
                  route_blueprints_json, missing_questions_json, proposal_hash)
                 VALUES ('proposal_1', 'session_1', 1, 'codex', 'context_hash',
                         'implementation_correction', 'Summary', 'Rationale', '{}', '[]', '[]',
                         '{}', '[]', 'proposal_hash')",
            [],
        )?;
        connection.execute(
            "INSERT INTO change_intake_confirmations
                 (id, session_id, proposal_id, proposal_hash, recommended_route, selected_route,
                  selected_blueprint_json, subject_hash)
                 VALUES ('confirmation_1', 'session_1', 'proposal_1', 'proposal_hash',
                         'implementation_correction', 'implementation_correction', '{}',
                         'subject_hash')",
            [],
        )?;
        assert!(connection
            .execute(
                "INSERT INTO change_intake_materialization_intents
                 (id, session_id, confirmation_id, subject_hash, route, expected_state_json,
                  output_ids_json, projection_json, owned_paths_json, status, state_revision,
                  attempt_count)
                 VALUES ('intent_bad', 'session_1', 'confirmation_1', 'hash',
                         'implementation_correction', '{}', '{}', '{}', '[]', 'unknown', 0, 0)",
                [],
            )
            .is_err());
        Ok(())
    });
}

#[test]
fn replacement_history_foreign_keys_reject_parent_deletion() {
    with_migrated_connection(|connection| {
        seed_change_intake_context(connection);
        connection.execute(
            "INSERT INTO user_stories
                 (id, demand_id, source_snapshot_id, title, body, status, replaces_story_id)
                 VALUES ('story_2', 'demand_1', 'snapshot_1', 'Replacement', 'Replacement',
                         'draft', 'story_1')",
            [],
        )?;
        connection.execute(
            "INSERT INTO internal_tasks
                 (id, story_id, demand_id, project_id, source_snapshot_id, title, body, status,
                  task_context_hash, replaces_task_id)
                 VALUES ('task_2', 'story_2', 'demand_1', 'project_1', 'snapshot_1', 'Replacement',
                         'Replacement', 'not_started', 'replacement_hash', 'task_1')",
            [],
        )?;
        connection.execute(
            "INSERT INTO loop_contracts
                 (id, project_id, demand_id, task_id, source_snapshot_id, source_snapshot_hash,
                  task_context_hash, version, status, loop_type, goal, replaces_contract_id)
                 VALUES ('contract_2', 'project_1', 'demand_1', 'task_2', 'snapshot_1',
                         'snapshot_hash', 'replacement_hash', 1, 'draft', 'task', 'Replacement',
                         'contract_1')",
            [],
        )?;
        assert!(connection
            .execute("DELETE FROM user_stories WHERE id = 'story_1'", [])
            .is_err());
        assert!(connection
            .execute("DELETE FROM internal_tasks WHERE id = 'task_1'", [])
            .is_err());
        assert!(connection
            .execute("DELETE FROM loop_contracts WHERE id = 'contract_1'", [])
            .is_err());
        Ok(())
    });
}
