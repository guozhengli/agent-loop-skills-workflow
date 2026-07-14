use std::fs;
use std::path::Path;

use tempfile::tempdir;
use workbench_api::ai_dev_fs::snapshot::{freeze_snapshot, verify_snapshot, FreezeSnapshotRequest};
use workbench_api::ai_dev_fs::sync::initialize_demand_source_of_truth_draft;
use workbench_api::db::repositories::{
    DemandRepository, DiscoverySessionRepository, PolicyAcknowledgementRepository,
    PolicyPresentationAcknowledgementRepository, ProjectRepository, SystemLoopPolicyRepository,
    SystemPolicyPresentationRepository,
};
use workbench_api::db::Database;
use workbench_api::domain::ids::{
    DemandId, DiscoverySessionId, ProjectId, SourceOfTruthSnapshotId,
};
use workbench_api::policies::demand_discovery::bundled_policy;
use workbench_api::policies::presentation::bundled_presentation;

#[test]
fn discovery_session_requires_matching_policy_acknowledgement() {
    let db = Database::open_in_memory().unwrap();
    let projects = ProjectRepository::new(db.clone());
    let demands = DemandRepository::new(db.clone());
    let policies = SystemLoopPolicyRepository::new(db.clone());
    let acknowledgements = PolicyAcknowledgementRepository::new(db.clone());
    let presentation_acknowledgements =
        PolicyPresentationAcknowledgementRepository::new(db.clone());
    let sessions = DiscoverySessionRepository::new(db.clone());
    let project = projects
        .create("Demo", Path::new("/workspace/demo"))
        .unwrap();
    let demand = demands
        .create(&project.id, "Demand", "Clarify the project")
        .unwrap();
    let policy = bundled_policy().unwrap();
    let presentation = bundled_presentation("system.demand-discovery", "1.0.0", "zh-CN")
        .unwrap()
        .unwrap();
    policies.upsert(&policy).unwrap();
    SystemPolicyPresentationRepository::new(db.clone())
        .upsert(&presentation)
        .unwrap();

    let missing = sessions
        .create(
            &project.id,
            &demand.id,
            &policy.reference(),
            &presentation.reference,
        )
        .unwrap_err();
    assert!(missing.is_policy_not_acknowledged());

    acknowledgements
        .acknowledge(&project.id, &policy.reference())
        .unwrap();
    let missing_presentation = sessions
        .create(
            &project.id,
            &demand.id,
            &policy.reference(),
            &presentation.reference,
        )
        .unwrap_err();
    assert!(missing_presentation.is_policy_presentation_not_acknowledged());
    presentation_acknowledgements
        .acknowledge(&project.id, &presentation.reference)
        .unwrap();
    let session = sessions
        .create(
            &project.id,
            &demand.id,
            &policy.reference(),
            &presentation.reference,
        )
        .unwrap();

    assert_eq!(session.policy_hash, policy.content_hash);
    assert_eq!(session.presentation, Some(presentation.reference));
}

#[test]
fn discovery_session_rejects_a_demand_from_another_project() {
    let db = Database::open_in_memory().unwrap();
    let projects = ProjectRepository::new(db.clone());
    let demands = DemandRepository::new(db.clone());
    let policies = SystemLoopPolicyRepository::new(db.clone());
    let acknowledgements = PolicyAcknowledgementRepository::new(db.clone());
    let presentation_acknowledgements =
        PolicyPresentationAcknowledgementRepository::new(db.clone());
    let sessions = DiscoverySessionRepository::new(db.clone());
    let first_project = projects
        .create("First", Path::new("/workspace/first"))
        .unwrap();
    let second_project = projects
        .create("Second", Path::new("/workspace/second"))
        .unwrap();
    let demand = demands
        .create(&first_project.id, "Demand", "Clarify the project")
        .unwrap();
    let policy = bundled_policy().unwrap();
    let presentation = bundled_presentation("system.demand-discovery", "1.0.0", "zh-CN")
        .unwrap()
        .unwrap();
    policies.upsert(&policy).unwrap();
    SystemPolicyPresentationRepository::new(db.clone())
        .upsert(&presentation)
        .unwrap();
    acknowledgements
        .acknowledge(&second_project.id, &policy.reference())
        .unwrap();
    presentation_acknowledgements
        .acknowledge(&second_project.id, &presentation.reference)
        .unwrap();

    let error = sessions
        .create(
            &second_project.id,
            &demand.id,
            &policy.reference(),
            &presentation.reference,
        )
        .unwrap_err();

    assert!(error.is_context_mismatch());
}

#[test]
fn frozen_snapshot_is_hash_verifiable_and_does_not_follow_draft_changes() {
    let root = tempdir().unwrap();
    let demand_id = DemandId::new("demand_001");
    let project_id = ProjectId::new("project_001");
    let session_id = DiscoverySessionId::new("discovery_001");
    let snapshot_id = SourceOfTruthSnapshotId::new("sot_001");
    let policy = bundled_policy().unwrap();
    initialize_demand_source_of_truth_draft(root.path(), &demand_id).unwrap();

    let draft_prd = root
        .path()
        .join(".ai-dev/demands/demand_001/source-of-truth-draft/PRD.md");
    fs::write(&draft_prd, "# PRD\n\nOriginal scope\n").unwrap();

    let policy_reference = policy.reference();
    let snapshot = freeze_snapshot(
        root.path(),
        FreezeSnapshotRequest {
            project_id: &project_id,
            demand_id: &demand_id,
            snapshot_id: &snapshot_id,
            parent_snapshot_id: None,
            discovery_session_id: &session_id,
            policy: &policy_reference,
            confirmation_id: "confirmation_001",
            expected_content_hash: None,
        },
    )
    .unwrap();

    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&snapshot.manifest_path).unwrap()).unwrap();
    assert_eq!(manifest["project_id"], "project_001");
    assert_eq!(manifest["demand_id"], "demand_001");
    assert_eq!(manifest["parent_snapshot_id"], serde_json::Value::Null);
    assert_eq!(manifest["status"], "frozen");
    assert_eq!(manifest["confirmation_id"], "confirmation_001");
    assert!(manifest["confirmed_at_unix_seconds"].is_u64());

    assert!(verify_snapshot(root.path(), &snapshot).unwrap());

    fs::write(&draft_prd, "# PRD\n\nChanged draft\n").unwrap();
    assert!(verify_snapshot(root.path(), &snapshot).unwrap());

    let mut wrong_identity = manifest;
    wrong_identity["status"] = serde_json::json!("superseded");
    fs::write(
        &snapshot.manifest_path,
        serde_json::to_vec_pretty(&wrong_identity).unwrap(),
    )
    .unwrap();
    assert!(!verify_snapshot(root.path(), &snapshot).unwrap());

    wrong_identity["status"] = serde_json::json!("frozen");
    wrong_identity["snapshot_id"] = serde_json::json!("sot_wrong");
    fs::write(
        &snapshot.manifest_path,
        serde_json::to_vec_pretty(&wrong_identity).unwrap(),
    )
    .unwrap();
    assert!(!verify_snapshot(root.path(), &snapshot).unwrap());

    wrong_identity["snapshot_id"] = serde_json::json!("sot_001");
    fs::write(
        &snapshot.manifest_path,
        serde_json::to_vec_pretty(&wrong_identity).unwrap(),
    )
    .unwrap();
    fs::write(&snapshot.prd_path, "# PRD\n\nTampered snapshot\n").unwrap();
    assert!(!verify_snapshot(root.path(), &snapshot).unwrap());
}
