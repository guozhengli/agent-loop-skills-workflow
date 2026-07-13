#![cfg(unix)]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use rusqlite::Connection;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tower::ServiceExt;

use workbench_api::ai_dev_fs::execution_context::{
    write_confirmed_contract_artifact, write_execution_artifacts,
};
use workbench_api::ai_dev_fs::knowledge::{
    append_feedback, render as render_knowledge, KnowledgeFeedbackProjection, KnowledgeProjection,
};
use workbench_api::ai_dev_fs::layout::{AiDevLayout, SOURCE_OF_TRUTH_FILES};
use workbench_api::ai_dev_fs::snapshot::{
    freeze_snapshot, project_current_snapshot, FreezeSnapshotRequest,
};
use workbench_api::app::{build_router_with_state, AppState};
use workbench_api::db::repositories::{
    DeliveryPlanRepository, PolicyAcknowledgementRepository, SystemLoopPolicyRepository,
};
use workbench_api::db::Database;
use workbench_api::domain::ids::{
    DemandId, DiscoverySessionId, ProjectId, RunId, SourceOfTruthSnapshotId, TaskId,
};
use workbench_api::domain::policy::PolicyReference;
use workbench_api::domain::source_of_truth::SourceOfTruthSnapshot;
use workbench_api::policies::acceptance::bundled_policy;
use workbench_api::services::evidence_service::EvidenceService;

const ORIGIN: &str = "http://127.0.0.1:5173";
const TOKEN: &str = "test-workbench-token";

#[tokio::test]
async fn task_evidence_returns_the_complete_review_chain() {
    let fixture = EvidenceApiFixture::passed();

    let response = fixture.get("/api/tasks/task_final/evidence").await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    assert_eq!(response.body["task"]["id"], "task_final");
    assert_eq!(response.body["task"]["status"], "passed");
    assert_eq!(response.body["demand"]["id"], "demand_final");
    assert_eq!(response.body["demand"]["status"], "awaiting_acceptance");
    assert_eq!(response.body["run"]["id"], "run_final");
    assert_eq!(response.body["run"]["status"], "passed");
    assert_eq!(response.body["bindings"]["current"], true);
    assert_eq!(response.body["bindings"]["source_of_truth_integrity"], true);
    assert_eq!(
        response.body["bindings"]["execution_authority_integrity"],
        true
    );
    assert_eq!(response.body["bindings"]["snapshot_hash_matches"], true);
    assert_eq!(response.body["bindings"]["contract_binding_matches"], true);
    assert_eq!(response.body["bindings"]["task_context_matches"], true);
    assert_eq!(
        response.body["bindings"]["loop_contract_hash"]
            .as_str()
            .unwrap()
            .len(),
        64
    );
    assert_eq!(response.body["completion_integrity"]["status"], "valid");

    let iterations = response.body["iterations"].as_array().unwrap();
    assert_eq!(iterations.len(), 1);
    assert_eq!(iterations[0]["sequence"], 1);
    assert_eq!(iterations[0]["result"]["changed_files"][0], "src/actual.rs");
    assert_eq!(iterations[0]["verification"]["status"], "passed");
    assert_eq!(iterations[0]["reviewer"]["status"], "approved");
    assert_eq!(
        iterations[0]["reviewer"]["criterion_results"]["Criterion A"],
        true
    );
    assert_eq!(
        iterations[0]["reviewer"]["evidence_results"]["Evidence A"],
        true
    );
    assert_eq!(iterations[0]["disposition"], "passed");

    let evidence_items = response.body["evidence_items"].as_array().unwrap();
    assert!(evidence_items
        .iter()
        .any(|item| item["kind"] == "evidence_manifest"));
    assert!(evidence_items
        .iter()
        .any(|item| item["kind"] == "browser_verification"));

    let artifacts = response.body["artifacts"].as_array().unwrap();
    for kind in [
        "evidence_manifest",
        "reviewer",
        "change_summary",
        "file_changes",
        "verification",
        "test_output",
        "browser_check",
    ] {
        let artifact = artifact_by_kind(artifacts, kind);
        assert_eq!(artifact["integrity"], "valid", "{artifact}");
        assert_eq!(artifact["actual_hash"].as_str().unwrap().len(), 64);
        assert!(artifact["content"]
            .as_str()
            .is_some_and(|value| !value.is_empty()));
    }

    assert_eq!(response.body["acceptance_policy"]["acknowledged"], true);
    assert_eq!(
        response.body["acceptance_policy"]["policy_id"],
        "system.acceptance"
    );
    assert!(response.body["acceptance"].is_null());
    assert!(response.body["knowledge_candidate"].is_null());
    assert!(response.body["feedback"].is_null());
}

#[tokio::test]
async fn task_evidence_is_available_before_execution() {
    let fixture = EvidenceApiFixture::pending();

    let response = fixture.get("/api/tasks/task_final/evidence").await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    assert_eq!(response.body["task"]["status"], "ready");
    assert_eq!(response.body["demand"]["status"], "planned");
    assert!(response.body["run"].is_null());
    assert!(response.body["iterations"].as_array().unwrap().is_empty());
    assert!(response.body["evidence_items"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(response.body["artifacts"].as_array().unwrap().is_empty());
    assert_eq!(
        response.body["completion_integrity"]["status"],
        "not_available"
    );
    assert_eq!(response.body["bindings"]["current"], true);
    assert_eq!(response.body["bindings"]["source_of_truth_integrity"], true);
    assert_eq!(
        response.body["bindings"]["execution_authority_integrity"],
        true
    );
}

#[tokio::test]
async fn task_evidence_is_available_before_contract_generation() {
    let fixture = EvidenceApiFixture::pending();
    fixture
        .connection()
        .execute_batch(
            "UPDATE internal_tasks SET loop_contract_id = NULL WHERE id = 'task_final';
             DELETE FROM loop_contracts WHERE id = 'contract_final';",
        )
        .unwrap();

    let response = fixture.get("/api/tasks/task_final/evidence").await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    assert_eq!(response.body["task"]["id"], "task_final");
    assert!(response.body["run"].is_null());
    assert!(response.body["bindings"]["loop_contract_id"].is_null());
    assert!(response.body["bindings"]["loop_contract_hash"].is_null());
    assert_eq!(response.body["bindings"]["contract_binding_matches"], false);
    assert_eq!(response.body["bindings"]["current"], false);
}

#[tokio::test]
async fn unknown_task_evidence_returns_not_found() {
    let fixture = EvidenceApiFixture::pending();

    let response = fixture.get("/api/tasks/task_missing/evidence").await;

    assert_eq!(response.status, StatusCode::NOT_FOUND, "{}", response.body);
}

#[tokio::test]
async fn task_evidence_reports_artifact_integrity_without_reading_escaped_paths() {
    let fixture = EvidenceApiFixture::passed();
    let reviewer = fixture
        .project_root
        .join(".ai-dev/evidence/task_final/run_final/reviewer.md");
    let change_summary = fixture
        .project_root
        .join(".ai-dev/changes/task_final/run_final/change-summary.md");
    let file_changes = fixture
        .project_root
        .join(".ai-dev/changes/task_final/run_final/file-changes.md");
    fs::remove_file(&reviewer).unwrap();
    fs::write(&change_summary, "tampered change summary\n").unwrap();
    let outside = fixture._temp.path().join("outside-secret.txt");
    fs::write(&outside, "must never be exposed\n").unwrap();
    let internal_secret = fixture.project_root.join("src/internal-secret.txt");
    fs::write(&internal_secret, "internal secret must not be exposed\n").unwrap();
    let internal_link = fixture
        .project_root
        .join(".ai-dev/evidence/task_final/run_final/internal-link.md");
    symlink(&internal_secret, &internal_link).unwrap();
    fs::remove_file(&file_changes).unwrap();
    symlink(&outside, &file_changes).unwrap();
    fixture
        .connection()
        .execute(
            "INSERT INTO evidence_items
             (id, project_id, demand_id, task_id, run_id, kind, title, status,
              artifact_path, summary, metadata_json)
             VALUES ('malicious_path', 'project_final', 'demand_final', 'task_final',
                     'run_final', 'verification_summary', 'Malicious', 'passed',
                     '../../outside-secret.txt', 'must not be read', '{}')",
            [],
        )
        .unwrap();

    let response = fixture.get("/api/tasks/task_final/evidence").await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    assert_eq!(response.body["completion_integrity"]["status"], "invalid");
    let artifacts = response.body["artifacts"].as_array().unwrap();
    let reviewer = artifact_by_kind(artifacts, "reviewer");
    assert_eq!(reviewer["integrity"], "missing");
    assert!(reviewer["content"].is_null());
    let change_summary = artifact_by_kind(artifacts, "change_summary");
    assert_eq!(change_summary["integrity"], "hash_mismatch");
    assert_eq!(change_summary["content"], "tampered change summary\n");
    let file_changes = artifact_by_kind(artifacts, "file_changes");
    assert_eq!(file_changes["integrity"], "invalid_path");
    assert!(file_changes["content"].is_null());
    fixture
        .connection()
        .execute(
            "INSERT INTO evidence_items
             (id, project_id, demand_id, task_id, run_id, kind, title, status,
              artifact_path, summary, metadata_json)
             VALUES ('internal_link', 'project_final', 'demand_final', 'task_final',
                     'run_final', 'verification_summary', 'Internal link', 'passed',
                     '.ai-dev/evidence/task_final/run_final/internal-link.md',
                     'must not be read', '{}')",
            [],
        )
        .unwrap();
    let response = fixture.get("/api/tasks/task_final/evidence").await;
    let artifacts = response.body["artifacts"].as_array().unwrap();
    let malicious = artifact_by_path(artifacts, "../../outside-secret.txt");
    assert_eq!(malicious["integrity"], "invalid_path");
    assert!(malicious["content"].is_null());
    let internal = artifact_by_path(
        artifacts,
        ".ai-dev/evidence/task_final/run_final/internal-link.md",
    );
    assert_eq!(internal["integrity"], "invalid_path");
    assert!(internal["content"].is_null());
    assert!(!response.body.to_string().contains("must never be exposed"));
    assert!(!response
        .body
        .to_string()
        .contains("internal secret must not be exposed"));
}

#[tokio::test]
async fn task_evidence_marks_a_stale_run_binding_non_current() {
    let fixture = EvidenceApiFixture::passed();
    fixture
        .connection()
        .execute(
            "UPDATE runs SET source_snapshot_hash = 'stale-run-hash'
             WHERE id = 'run_final'",
            [],
        )
        .unwrap();

    let response = fixture.get("/api/tasks/task_final/evidence").await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    assert_eq!(response.body["bindings"]["run_binding_matches"], false);
    assert_eq!(response.body["bindings"]["current"], false);
}

#[tokio::test]
async fn task_evidence_reports_tampered_source_of_truth_projection() {
    let fixture = EvidenceApiFixture::passed();
    fs::write(
        fixture.project_root.join(".ai-dev/source-of-truth/PRD.md"),
        "tampered PRD\n",
    )
    .unwrap();

    let response = fixture.get("/api/tasks/task_final/evidence").await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    assert_eq!(
        response.body["bindings"]["source_of_truth_integrity"],
        false
    );
    assert_eq!(response.body["bindings"]["current"], false);
}

#[tokio::test]
async fn task_evidence_reports_tampered_execution_authority() {
    let fixture = EvidenceApiFixture::passed();
    fs::write(
        fixture
            .project_root
            .join(".ai-dev/tasks/task_final/task-context.md"),
        "tampered task context\n",
    )
    .unwrap();

    let response = fixture.get("/api/tasks/task_final/evidence").await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    assert_eq!(
        response.body["bindings"]["execution_authority_integrity"],
        false
    );
    assert_eq!(response.body["bindings"]["current"], false);
}

#[tokio::test]
async fn passed_task_without_a_completion_manifest_is_reported_invalid() {
    let fixture = EvidenceApiFixture::passed();
    fixture
        .connection()
        .execute(
            "DELETE FROM evidence_items
             WHERE run_id = 'run_final' AND kind = 'evidence_manifest'",
            [],
        )
        .unwrap();

    let response = fixture.get("/api/tasks/task_final/evidence").await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    assert_eq!(response.body["completion_integrity"]["status"], "invalid");
    assert!(response.body["completion_integrity"]["reason"]
        .as_str()
        .unwrap()
        .contains("manifest"));
}

#[tokio::test]
async fn task_evidence_includes_existing_acceptance_knowledge_and_feedback() {
    let fixture = EvidenceApiFixture::passed();
    seed_acceptance_chain(&fixture).await;

    let response = fixture.get("/api/tasks/task_final/evidence").await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    assert_eq!(response.body["acceptance"]["id"], "acceptance_final");
    assert_eq!(response.body["acceptance"]["decision"], "accepted");
    assert_eq!(
        response.body["knowledge_candidate"]["id"],
        "knowledge_final"
    );
    assert_eq!(response.body["knowledge_candidate"]["status"], "trusted");
    assert_eq!(response.body["feedback"]["id"], "feedback_final");
    assert_eq!(response.body["feedback"]["value"], 1);
    assert_eq!(response.body["acceptance_integrity"]["status"], "valid");
    assert_eq!(
        response.body["knowledge_candidate_integrity"]["status"],
        "valid"
    );
}

async fn seed_acceptance_chain(fixture: &EvidenceApiFixture) {
    let connection = fixture.connection();
    let manifest_hash: String = connection
        .query_row(
            "SELECT json_extract(metadata_json, '$.manifest_hash')
             FROM evidence_items
             WHERE run_id = 'run_final' AND kind = 'evidence_manifest'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let acknowledgement: (String, String, String, String) = connection
        .query_row(
            "SELECT id, policy_id, policy_version, policy_hash
             FROM project_policy_acknowledgements WHERE project_id = 'project_final'
             AND policy_id = 'system.acceptance'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    let contract_hash = response_contract_hash(fixture).await;
    let snapshot_hash = fixture.get("/api/tasks/task_final/evidence").await.body["bindings"]
        ["snapshot_hash"]
        .as_str()
        .unwrap()
        .to_string();
    let acceptance_path = fixture
        .project_root
        .join(".ai-dev/acceptance/demand_final/acceptance_final.md");
    let candidate_path = fixture
        .project_root
        .join(".ai-dev/knowledge/candidates/knowledge_final.md");
    fs::create_dir_all(acceptance_path.parent().unwrap()).unwrap();
    fs::create_dir_all(candidate_path.parent().unwrap()).unwrap();
    fs::write(&acceptance_path, "# Acceptance\n\nAccepted.\n").unwrap();
    let candidate_created_at = "2026-07-13 00:00:00";
    let feedback_created_at = "2026-07-13 00:00:01";
    let candidate_base = render_knowledge(&KnowledgeProjection {
        candidate_id: "knowledge_final",
        acceptance_id: "acceptance_final",
        project_id: "project_final",
        demand_id: "demand_final",
        task_id: "task_final",
        run_id: "run_final",
        title: "Accepted learning",
        body: "Reusable finding",
        created_at: candidate_created_at,
    });
    let candidate_base_hash = format!("{:x}", Sha256::digest(&candidate_base));
    let candidate_bytes = append_feedback(
        &candidate_base,
        &KnowledgeFeedbackProjection {
            feedback_id: "feedback_final",
            candidate_id: "knowledge_final",
            value: 1,
            note: Some("Useful"),
            created_at: feedback_created_at,
        },
    );
    fs::write(&candidate_path, &candidate_bytes).unwrap();
    let acceptance_hash = file_hash(&acceptance_path);
    let candidate_hash = file_hash(&candidate_path);
    let change_summary_hash = file_hash(
        &fixture
            .project_root
            .join(".ai-dev/changes/task_final/run_final/change-summary.md"),
    );
    let reviewer_hash = file_hash(
        &fixture
            .project_root
            .join(".ai-dev/evidence/task_final/run_final/reviewer.md"),
    );
    connection
        .execute(
            "INSERT INTO knowledge_candidates
             (id, project_id, demand_id, task_id, title, body, status, source_kind,
              metadata_json, created_at)
             VALUES ('knowledge_final', 'project_final', 'demand_final', 'task_final',
                     'Accepted learning', 'Reusable finding', 'trusted', 'acceptance', ?1, ?2)",
            rusqlite::params![
                serde_json::json!({
                    "run_id": "run_final",
                    "acceptance_id": "acceptance_final",
                    "record_path": ".ai-dev/knowledge/candidates/knowledge_final.md",
                    "base_record_hash": candidate_base_hash,
                    "record_hash": candidate_hash,
                    "feedback_id": "feedback_final",
                })
                .to_string(),
                candidate_created_at,
            ],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO acceptance_records
             (id, project_id, demand_id, task_id, run_id, policy_id, policy_version,
              policy_hash, policy_acknowledgement_id, decision, source_snapshot_id,
              source_snapshot_hash, task_context_hash, loop_contract_id, loop_contract_hash,
              evidence_manifest_hash, change_summary_hash, reviewer_result_hash,
              knowledge_candidate_id, record_path, record_hash)
             VALUES ('acceptance_final', 'project_final', 'demand_final', 'task_final',
                     'run_final', ?1, ?2, ?3, ?4, 'accepted', 'snapshot_final',
                     ?5, 'task-hash', 'contract_final', ?6, ?7,
                     ?8, ?9, 'knowledge_final',
                     '.ai-dev/acceptance/demand_final/acceptance_final.md', ?10)",
            rusqlite::params![
                acknowledgement.1,
                acknowledgement.2,
                acknowledgement.3,
                acknowledgement.0,
                snapshot_hash,
                contract_hash,
                manifest_hash,
                change_summary_hash,
                reviewer_hash,
                acceptance_hash,
            ],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO feedback (id, knowledge_candidate_id, value, note, created_at)
             VALUES ('feedback_final', 'knowledge_final', 1, 'Useful', ?1)",
            [feedback_created_at],
        )
        .unwrap();
}

#[tokio::test]
async fn task_evidence_reports_missing_acceptance_projection_as_invalid() {
    let fixture = EvidenceApiFixture::passed();
    seed_acceptance_chain(&fixture).await;
    fs::remove_file(
        fixture
            .project_root
            .join(".ai-dev/acceptance/demand_final/acceptance_final.md"),
    )
    .unwrap();

    let response = fixture.get("/api/tasks/task_final/evidence").await;

    assert_eq!(response.status, StatusCode::OK, "{}", response.body);
    assert_eq!(response.body["acceptance_integrity"]["status"], "invalid");
    assert_eq!(
        response.body["acceptance_integrity"]["artifact"]["integrity"],
        "missing"
    );
}

#[tokio::test]
async fn task_evidence_truncates_large_content_but_hashes_the_full_file() {
    let fixture = EvidenceApiFixture::passed();
    let path = fixture
        .project_root
        .join(".ai-dev/evidence/task_final/run_final/large-output.txt");
    let content = vec![b'x'; 400_000];
    fs::write(&path, &content).unwrap();
    fixture
        .connection()
        .execute(
            "INSERT INTO evidence_items
             (id, project_id, demand_id, task_id, run_id, kind, title, status,
              artifact_path, summary, metadata_json)
             VALUES ('large_output', 'project_final', 'demand_final', 'task_final',
                     'run_final', 'large_output', 'Large output', 'passed',
                     '.ai-dev/evidence/task_final/run_final/large-output.txt', 'large', '{}')",
            [],
        )
        .unwrap();

    let response = fixture.get("/api/tasks/task_final/evidence").await;

    let artifact = artifact_by_kind(
        response.body["artifacts"].as_array().unwrap(),
        "large_output",
    );
    assert_eq!(artifact["integrity"], "valid");
    assert_eq!(artifact["content_truncated"], true);
    assert!(artifact["content"].as_str().unwrap().len() < content.len());
    assert_eq!(artifact["actual_hash"], bytes_hash(&content));
}

async fn response_contract_hash(fixture: &EvidenceApiFixture) -> String {
    fixture.get("/api/tasks/task_final/evidence").await.body["bindings"]["loop_contract_hash"]
        .as_str()
        .unwrap()
        .to_string()
}

fn artifact_by_kind<'a>(artifacts: &'a [Value], kind: &str) -> &'a Value {
    artifacts
        .iter()
        .find(|artifact| artifact["kind"] == kind)
        .unwrap_or_else(|| panic!("missing artifact kind {kind}"))
}

fn artifact_by_path<'a>(artifacts: &'a [Value], path: &str) -> &'a Value {
    artifacts
        .iter()
        .find(|artifact| artifact["path"] == path)
        .unwrap_or_else(|| panic!("missing artifact path {path}"))
}

fn file_hash(path: &std::path::Path) -> String {
    bytes_hash(&fs::read(path).unwrap())
}

fn bytes_hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

enum FixtureState {
    Pending,
    Passed,
}

struct EvidenceApiFixture {
    _temp: tempfile::TempDir,
    database_path: PathBuf,
    project_root: PathBuf,
    router: axum::Router,
}

impl EvidenceApiFixture {
    fn pending() -> Self {
        Self::new(FixtureState::Pending)
    }

    fn passed() -> Self {
        Self::new(FixtureState::Passed)
    }

    fn new(state: FixtureState) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let project_root = temp.path().join("project");
        fs::create_dir_all(project_root.join("src")).unwrap();
        fs::write(project_root.join("src/actual.rs"), "pub fn actual() {}\n").unwrap();
        let database_path = temp.path().join("workbench.db");
        let acceptance_policy = bundled_policy().unwrap();
        let snapshot = create_snapshot(&project_root, &acceptance_policy.reference());
        let db = Database::open(&database_path).unwrap();
        seed_base(&database_path, &project_root, &snapshot, &state);
        let bundle = DeliveryPlanRepository::new(db.clone())
            .execution_artifact_for_task(&TaskId::new("task_final"))
            .unwrap()
            .unwrap();
        write_execution_artifacts(&project_root, std::slice::from_ref(&bundle)).unwrap();
        write_confirmed_contract_artifact(&project_root, &bundle).unwrap();
        SystemLoopPolicyRepository::new(db.clone())
            .upsert(&acceptance_policy)
            .unwrap();
        PolicyAcknowledgementRepository::new(db.clone())
            .acknowledge(
                &ProjectId::new("project_final"),
                &acceptance_policy.reference(),
            )
            .unwrap();
        if matches!(state, FixtureState::Passed) {
            EvidenceService::new(db.clone())
                .finalize(&RunId::new("run_final"), "iteration_final")
                .unwrap();
            Connection::open(&database_path)
                .unwrap()
                .execute_batch(
                    "UPDATE runs SET status = 'passed', finished_at = CURRENT_TIMESTAMP
                     WHERE id = 'run_final';
                     UPDATE internal_tasks SET status = 'passed' WHERE id = 'task_final';
                     UPDATE demands SET status = 'awaiting_acceptance' WHERE id = 'demand_final';",
                )
                .unwrap();
        }
        let app = AppState::new(db, TOKEN.to_string(), ORIGIN.parse().unwrap()).unwrap();
        Self {
            _temp: temp,
            database_path,
            project_root,
            router: build_router_with_state(app),
        }
    }

    fn connection(&self) -> Connection {
        Connection::open(&self.database_path).unwrap()
    }

    async fn get(&self, uri: &str) -> ApiResponse {
        let response = self
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let body = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
        ApiResponse { status, body }
    }
}

struct ApiResponse {
    status: StatusCode,
    body: Value,
}

fn create_snapshot(
    project_root: &std::path::Path,
    policy: &PolicyReference,
) -> SourceOfTruthSnapshot {
    let layout = AiDevLayout::new(project_root);
    let draft = layout.demand_source_of_truth_draft_dir("demand_final");
    fs::create_dir_all(&draft).unwrap();
    for file in SOURCE_OF_TRUTH_FILES {
        fs::write(
            draft.join(file),
            format!("# {file}\n\nConfirmed fixture content.\n"),
        )
        .unwrap();
    }
    let snapshot = freeze_snapshot(
        project_root,
        FreezeSnapshotRequest {
            project_id: &ProjectId::new("project_final"),
            demand_id: &DemandId::new("demand_final"),
            snapshot_id: &SourceOfTruthSnapshotId::new("snapshot_final"),
            parent_snapshot_id: None,
            discovery_session_id: &DiscoverySessionId::new("discovery_final"),
            policy,
            confirmation_id: "confirmation_final",
            expected_content_hash: None,
        },
    )
    .unwrap();
    project_current_snapshot(project_root, &snapshot).unwrap();
    snapshot
}

fn seed_base(
    database_path: &std::path::Path,
    project_root: &std::path::Path,
    snapshot: &SourceOfTruthSnapshot,
    state: &FixtureState,
) {
    let (demand_status, task_status) = match state {
        FixtureState::Pending => ("planned", "ready"),
        FixtureState::Passed => ("executing", "verifying"),
    };
    let connection = Connection::open(database_path).unwrap();
    connection
        .execute_batch(&format!(
            r#"
            INSERT INTO projects (id, name, root_path, ai_dev_path, status)
            VALUES ('project_final', 'Final', '{root}', '{root}/.ai-dev', 'active');
            INSERT INTO demands (id, project_id, title, raw_text, status)
            VALUES ('demand_final', 'project_final', 'Demand', 'Demand body', '{demand_status}');
            INSERT INTO system_loop_policies
              (policy_id, version, content_hash, definition_json, contract_path, status)
            VALUES ('fixture.discovery', '1.0.0', 'fixture-policy-hash', '{{}}',
                    'fixture-policy.json', 'active');
            INSERT INTO project_policy_acknowledgements
              (id, project_id, policy_id, policy_version, policy_hash)
            VALUES ('fixture_ack', 'project_final', 'fixture.discovery', '1.0.0',
                    'fixture-policy-hash');
            INSERT INTO discovery_sessions
              (id, project_id, demand_id, policy_id, policy_version, policy_hash,
               acknowledgement_id, status)
            VALUES ('discovery_final', 'project_final', 'demand_final', 'fixture.discovery',
                    '1.0.0', 'fixture-policy-hash', 'fixture_ack', 'completed');
            INSERT INTO source_of_truth_snapshots
              (id, demand_id, version, status, content_hash, manifest_path,
               project_sot_path, prd_path, architecture_path, ui_spec_path,
               test_plan_path, acceptance_path, decision_boundary_path)
            VALUES ('snapshot_final', 'demand_final', 1, 'current', '{snapshot_hash}',
                    '{manifest_path}', '{project_sot_path}', '{prd_path}',
                    '{architecture_path}', '{ui_spec_path}', '{test_plan_path}',
                    '{acceptance_path}', '{decision_boundary_path}');
            INSERT INTO delivery_plans
              (id, session_id, demand_id, source_snapshot_id, content_hash, status)
            VALUES ('plan_final', 'discovery_final', 'demand_final', 'snapshot_final',
                    'plan-hash', 'contracts_generated');
            INSERT INTO user_stories
              (id, demand_id, delivery_plan_id, source_snapshot_id, title, body, status,
               acceptance_criteria_json)
            VALUES ('story_final', 'demand_final', 'plan_final', 'snapshot_final',
                    'Story', 'Body', 'ready', '["Criterion A"]');
            INSERT INTO internal_tasks
              (id, story_id, demand_id, project_id, delivery_plan_id, source_snapshot_id,
               title, body, status, task_context_hash, planned_contract_goal)
            VALUES ('task_final', 'story_final', 'demand_final', 'project_final',
                    'plan_final', 'snapshot_final', 'Task', 'Task body', '{task_status}',
                    'task-hash', 'Finish task');
            INSERT INTO loop_contracts
              (id, project_id, demand_id, task_id, source_snapshot_id, source_snapshot_hash,
               task_context_hash, version, status, loop_type, goal,
               success_criteria_json, evidence_required_json, verification_commands_json,
               decision_boundary_json)
            VALUES ('contract_final', 'project_final', 'demand_final', 'task_final',
                    'snapshot_final', '{snapshot_hash}', 'task-hash', 1, 'confirmed',
                    'task_development', 'Finish task', '["Criterion A"]', '["Evidence A"]',
                    '["cargo test"]',
                    '{{"allows_execution":true,"autonomous_decisions":[],"requires_human":[],"forbidden_actions":[]}}');
            UPDATE internal_tasks SET loop_contract_id = 'contract_final' WHERE id = 'task_final';
            "#,
            root = project_root.display(),
            snapshot_hash = snapshot.content_hash,
            manifest_path = snapshot.manifest_path.display(),
            project_sot_path = snapshot.project_source_of_truth_path.display(),
            prd_path = snapshot.prd_path.display(),
            architecture_path = snapshot.architecture_path.display(),
            ui_spec_path = snapshot.ui_spec_path.display(),
            test_plan_path = snapshot.test_plan_path.display(),
            acceptance_path = snapshot.acceptance_path.display(),
            decision_boundary_path = snapshot.decision_boundary_path.display(),
        ))
        .unwrap();
    if matches!(state, FixtureState::Passed) {
        let evidence_dir = project_root.join(".ai-dev/evidence/task_final/run_final");
        fs::create_dir_all(&evidence_dir).unwrap();
        for (name, content) in [
            ("evidence.md", "# Verification Evidence\n\nAll passed\n"),
            ("test-output.md", "# Test Output\n\ncargo test passed\n"),
            ("browser-check.md", "# Browser Check\n\nNot applicable\n"),
        ] {
            fs::write(evidence_dir.join(name), content).unwrap();
        }
        let execution_rows = r#"
                INSERT INTO runs
                  (id, task_id, loop_contract_id, source_snapshot_id, source_snapshot_hash,
                   task_context_hash, adapter_kind, status, attempt, started_at)
                VALUES ('run_final', 'task_final', 'contract_final', 'snapshot_final',
                        'SNAPSHOT_HASH', 'task-hash', 'fake', 'reviewing', 1, CURRENT_TIMESTAMP);
                INSERT INTO run_iterations
                  (id, run_id, sequence, status, observed_state_hash, finished_at)
                VALUES ('iteration_final', 'run_final', 1, 'completed', 'state-hash', CURRENT_TIMESTAMP);
                INSERT INTO iteration_results
                  (id, iteration_id, status, observed_state_hash, changed_files_json, summary,
                   change_summary, completion_recommended, metadata_json)
                VALUES ('result_final', 'iteration_final', 'changed', 'state-hash',
                        '["src/actual.rs"]', 'Done', 'Implemented feature A', 1, '{}');
                INSERT INTO verification_results
                  (id, iteration_id, status, summary, evidence_json)
                VALUES ('verification_final', 'iteration_final', 'passed', 'All passed',
                        '{"browser":{"status":"not_applicable"},"artifacts":{"evidence":".ai-dev/evidence/task_final/run_final/evidence.md","test_output":".ai-dev/evidence/task_final/run_final/test-output.md","browser_check":".ai-dev/evidence/task_final/run_final/browser-check.md"}}');
                INSERT INTO reviewer_results
                  (id, iteration_id, status, findings_json, finding_details_json, summary,
                   criterion_results_json, evidence_results_json,
                   criterion_evidence_refs_json, evidence_evidence_refs_json,
                   source_snapshot_id, source_snapshot_hash)
                VALUES ('review_final', 'iteration_final', 'approved', '[]', '[]', 'Approved',
                        '{"Criterion A":true}', '{"Evidence A":true}',
                        '{"Criterion A":["src/actual.rs"]}',
                        '{"Evidence A":[".ai-dev/evidence/task_final/run_final/evidence.md"]}',
                        'snapshot_final', 'SNAPSHOT_HASH');
                INSERT INTO coordinator_dispositions (id, iteration_id, disposition, reason_json)
                VALUES ('disposition_final', 'iteration_final', 'passed', '{}');
                INSERT INTO evidence_items
                  (id, project_id, demand_id, task_id, run_id, kind, title, status,
                   artifact_path, summary, metadata_json)
                VALUES
                  ('evidence_final', 'project_final', 'demand_final', 'task_final', 'run_final',
                   'verification_summary', 'Verification', 'passed',
                   '.ai-dev/evidence/task_final/run_final/evidence.md', 'passed', '{}'),
                  ('test_output_final', 'project_final', 'demand_final', 'task_final', 'run_final',
                   'verification_command', 'Test', 'passed',
                   '.ai-dev/evidence/task_final/run_final/test-output.md', 'passed', '{}'),
                  ('browser_final', 'project_final', 'demand_final', 'task_final', 'run_final',
                   'browser_verification', 'Browser', 'passed',
                   '.ai-dev/evidence/task_final/run_final/browser-check.md', 'not applicable', '{}');
                "#
        .replace("SNAPSHOT_HASH", &snapshot.content_hash);
        connection.execute_batch(&execution_rows).unwrap();
    }
}
