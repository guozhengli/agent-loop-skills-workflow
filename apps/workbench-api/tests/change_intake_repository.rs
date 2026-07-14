use serde_json::json;
use workbench_api::db::repositories::ChangeIntakeRepository;
use workbench_api::db::{Database, DbError};
use workbench_api::domain::change_intake::{
    ChangeIntakeStage, ChangeIntakeStatus, ChangeRoute, CurrentDeliveryDisposition,
    MaterializationIntentStatus, NewChangeIntakeConfirmation, NewChangeIntakeRecord,
    NewChangeIntakeSession, NewMaterializationIntent,
};
use workbench_api::domain::ids::{
    AcceptanceId, ChangeIntakeConfirmationId, ChangeIntakeMaterializationIntentId,
    ChangeIntakeRecordId, ChangeIntakeSessionId, DemandId, LoopContractId, PolicyAcknowledgementId,
    PolicyPresentationAcknowledgementId, ProjectId, RunId, SourceOfTruthSnapshotId, TaskId,
};
use workbench_api::domain::policy::{PolicyPresentationReference, PolicyReference};

struct Fixture {
    _root: tempfile::TempDir,
    db: Database,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("workbench.db");
        let db = Database::open(&path).unwrap();
        let connection = rusqlite::Connection::open(path).unwrap();
        seed_context(&connection);
        Self { _root: root, db }
    }

    fn repository(&self) -> ChangeIntakeRepository {
        ChangeIntakeRepository::new(self.db.clone())
    }

    fn new_session(&self, id: &str) -> NewChangeIntakeSession {
        NewChangeIntakeSession {
            id: ChangeIntakeSessionId::new(id),
            project_id: ProjectId::new("project_1"),
            demand_id: DemandId::new("demand_1"),
            acceptance_id: AcceptanceId::new("acceptance_1"),
            run_id: RunId::new("run_1"),
            task_id: TaskId::new("task_1"),
            loop_contract_id: LoopContractId::new("contract_1"),
            source_snapshot_id: SourceOfTruthSnapshotId::new("snapshot_1"),
            restarts_session_id: None,
            policy: PolicyReference {
                policy_id: "policy".to_string(),
                version: "1".to_string(),
                content_hash: "policy_hash".to_string(),
            },
            policy_acknowledgement_id: PolicyAcknowledgementId::new("policy_ack_1"),
            presentation: PolicyPresentationReference {
                policy_id: "policy".to_string(),
                policy_version: "1".to_string(),
                policy_hash: "policy_hash".to_string(),
                locale: "zh-CN".to_string(),
                presentation_version: "1".to_string(),
                presentation_hash: "presentation_hash".to_string(),
            },
            presentation_acknowledgement_id: PolicyPresentationAcknowledgementId::new(
                "presentation_ack_1",
            ),
            context_hash: "context_hash".to_string(),
            draft_path: ".ai-dev/change-intake/demand_1/intake_1/draft.md".to_string(),
        }
    }
}

#[test]
fn session_interaction_proposal_and_confirmation_form_an_immutable_chain() {
    let fixture = Fixture::new();
    let repository = fixture.repository();
    let session = repository
        .create_session(&fixture.new_session("intake_1"))
        .unwrap();
    assert_eq!(session.status, ChangeIntakeStatus::Created);
    assert_eq!(session.state_revision, 0);

    let first = repository
        .append_interaction(
            &session.id,
            "clarification",
            json!({"answer": "原因"}),
            true,
        )
        .unwrap();
    let second = repository
        .append_interaction(
            &session.id,
            "clarification",
            json!({"answer": "结果"}),
            true,
        )
        .unwrap();
    assert_eq!((first.sequence, second.sequence), (1, 2));

    let proposal = sample_proposal(&session.id);
    let proposed = repository.insert_proposal(&proposal, 0).unwrap();
    assert_eq!(proposed.current_proposal_id.as_ref(), Some(&proposal.id));
    assert_eq!(proposed.state_revision, 1);
    let stale_proposal = workbench_api::domain::change_intake::ChangeIntakeProposal {
        id: workbench_api::domain::ids::ChangeIntakeProposalId::new("proposal_stale"),
        sequence: 2,
        ..proposal.clone()
    };
    assert!(matches!(
        repository.insert_proposal(&stale_proposal, 0),
        Err(DbError::ChangeIntakeConflict)
    ));
    let awaiting_confirmation = repository
        .transition_status(
            &session.id,
            ChangeIntakeStatus::Created,
            proposed.state_revision,
            ChangeIntakeStatus::AwaitingRouteConfirmation,
            ChangeIntakeStage::UserConfirmation,
        )
        .unwrap();
    let confirmation = NewChangeIntakeConfirmation {
        id: ChangeIntakeConfirmationId::new("confirmation_1"),
        session_id: session.id.clone(),
        proposal_id: proposal.id.clone(),
        proposal_hash: proposal.proposal_hash.clone(),
        recommended_route: proposal.recommended_route,
        selected_route: ChangeRoute::ImplementationCorrection,
        override_reason: None,
        current_delivery_disposition: None,
        selected_blueprint: json!({"replacement_task": {"title": "修正"}}),
        subject_hash: "subject_hash".to_string(),
    };
    let tampered_proposal_binding = NewChangeIntakeConfirmation {
        proposal_hash: "different_proposal_hash".to_string(),
        ..confirmation.clone()
    };
    assert!(matches!(
        repository.confirm_route(
            &tampered_proposal_binding,
            ChangeIntakeStatus::AwaitingRouteConfirmation,
            awaiting_confirmation.state_revision,
        ),
        Err(DbError::ChangeIntakeConflict)
    ));
    let stored = repository
        .confirm_route(
            &confirmation,
            ChangeIntakeStatus::AwaitingRouteConfirmation,
            awaiting_confirmation.state_revision,
        )
        .unwrap();
    assert_eq!(stored.subject_hash, "subject_hash");
    let materializing = repository.find_session(&session.id).unwrap().unwrap();
    assert_eq!(materializing.status, ChangeIntakeStatus::Materializing);
    assert_eq!(materializing.stage, ChangeIntakeStage::Materialize);
    assert_eq!(
        materializing.selected_route,
        Some(ChangeRoute::ImplementationCorrection)
    );
    assert_eq!(
        repository
            .confirm_route(
                &confirmation,
                ChangeIntakeStatus::AwaitingRouteConfirmation,
                awaiting_confirmation.state_revision,
            )
            .unwrap(),
        stored
    );
    let retried_with_a_new_request_id = NewChangeIntakeConfirmation {
        id: ChangeIntakeConfirmationId::new("confirmation_retry"),
        ..confirmation.clone()
    };
    assert_eq!(
        repository
            .confirm_route(
                &retried_with_a_new_request_id,
                ChangeIntakeStatus::AwaitingRouteConfirmation,
                awaiting_confirmation.state_revision,
            )
            .unwrap(),
        stored
    );

    let conflicting = NewChangeIntakeConfirmation {
        subject_hash: "different".to_string(),
        ..confirmation
    };
    assert!(matches!(
        repository.confirm_route(
            &conflicting,
            ChangeIntakeStatus::AwaitingRouteConfirmation,
            awaiting_confirmation.state_revision,
        ),
        Err(DbError::ChangeIntakeConflict)
    ));
}

#[test]
fn status_and_materialization_intent_updates_require_matching_revision_and_owner() {
    let fixture = Fixture::new();
    let repository = fixture.repository();
    let session = repository
        .create_session(&fixture.new_session("intake_1"))
        .unwrap();

    let clarifying = repository
        .transition_status(
            &session.id,
            ChangeIntakeStatus::Created,
            0,
            ChangeIntakeStatus::Clarifying,
            ChangeIntakeStage::ClarifyIntent,
        )
        .unwrap();
    assert_eq!(clarifying.state_revision, 1);
    assert!(matches!(
        repository.transition_status(
            &session.id,
            ChangeIntakeStatus::Created,
            0,
            ChangeIntakeStatus::Assessing,
            ChangeIntakeStage::AssessImpact,
        ),
        Err(DbError::ChangeIntakeConflict)
    ));

    let confirmation = seed_confirmation(&repository, &session.id);
    let intent = repository
        .create_materialization_intent(&NewMaterializationIntent {
            id: ChangeIntakeMaterializationIntentId::new("intent_1"),
            session_id: session.id.clone(),
            confirmation_id: confirmation.id,
            subject_hash: confirmation.subject_hash,
            route: ChangeRoute::ImplementationCorrection,
            expected_state: json!({"session": "intake_1"}),
            output_ids: json!({"task": "task_2"}),
            projection: json!({"record": "record.md"}),
            owned_paths: vec![".ai-dev/change-intake/demand_1/intake_1/record.md".to_string()],
        })
        .unwrap();
    assert_eq!(intent.status, MaterializationIntentStatus::Prepared);

    let claimed = repository
        .claim_intent_lease(&intent.id, "owner_a", "2099-01-01T00:00:00Z", 0)
        .unwrap();
    assert_eq!(claimed.owner_token.as_deref(), Some("owner_a"));
    assert!(matches!(
        repository.claim_intent_lease(&intent.id, "owner_b", "2099-01-01T00:00:00Z", 0),
        Err(DbError::ChangeIntakeLeaseUnavailable)
    ));
    assert!(matches!(
        repository.transition_intent(
            &intent.id,
            "owner_b",
            claimed.state_revision,
            MaterializationIntentStatus::Prepared,
            MaterializationIntentStatus::FilesInstalled,
        ),
        Err(DbError::ChangeIntakeConflict)
    ));
    let installed = repository
        .transition_intent(
            &intent.id,
            "owner_a",
            claimed.state_revision,
            MaterializationIntentStatus::Prepared,
            MaterializationIntentStatus::FilesInstalled,
        )
        .unwrap();
    assert_eq!(
        installed.status,
        MaterializationIntentStatus::FilesInstalled
    );
}

#[test]
fn active_session_queries_and_expired_lease_takeover_are_deterministic() {
    let fixture = Fixture::new();
    let repository = fixture.repository();
    let session = repository
        .create_session(&fixture.new_session("intake_1"))
        .unwrap();

    assert_eq!(
        repository
            .find_active_for_demand(&DemandId::new("demand_1"))
            .unwrap(),
        Some(session.clone())
    );
    assert_eq!(
        repository
            .find_by_acceptance(&AcceptanceId::new("acceptance_1"))
            .unwrap(),
        Some(session.clone())
    );

    let confirmation = seed_confirmation(&repository, &session.id);
    let intent = repository
        .create_materialization_intent(&sample_intent(&session.id, &confirmation))
        .unwrap();
    let duplicate_intent = NewMaterializationIntent {
        id: ChangeIntakeMaterializationIntentId::new("intent_retry"),
        ..sample_intent(&session.id, &confirmation)
    };
    assert_eq!(
        repository
            .create_materialization_intent(&duplicate_intent)
            .unwrap(),
        intent
    );
    let conflicting_intent = NewMaterializationIntent {
        subject_hash: "different_subject".to_string(),
        ..duplicate_intent
    };
    assert!(matches!(
        repository.create_materialization_intent(&conflicting_intent),
        Err(DbError::ChangeIntakeConflict)
    ));
    let expired = repository
        .claim_intent_lease(&intent.id, "owner_a", "2000-01-01T00:00:00Z", 0)
        .unwrap();
    assert!(matches!(
        repository.renew_intent_lease(
            &intent.id,
            "owner_a",
            "2099-01-01T00:00:00Z",
            expired.state_revision,
        ),
        Err(DbError::ChangeIntakeConflict)
    ));
    assert!(matches!(
        repository.transition_intent(
            &intent.id,
            "owner_a",
            expired.state_revision,
            MaterializationIntentStatus::Prepared,
            MaterializationIntentStatus::FilesInstalled,
        ),
        Err(DbError::ChangeIntakeConflict)
    ));
    let taken_over = repository
        .claim_intent_lease(
            &intent.id,
            "owner_b",
            "2099-01-01T00:00:00Z",
            expired.state_revision,
        )
        .unwrap();
    assert_eq!(taken_over.owner_token.as_deref(), Some("owner_b"));
    assert_eq!(
        repository.find_materialization_intent(&intent.id).unwrap(),
        Some(taken_over.clone())
    );

    let renewed = repository
        .renew_intent_lease(
            &intent.id,
            "owner_b",
            "2099-02-01T00:00:00Z",
            taken_over.state_revision,
        )
        .unwrap();
    assert_eq!(renewed.state_revision, taken_over.state_revision + 1);
    assert!(matches!(
        repository.renew_intent_lease(
            &intent.id,
            "owner_a",
            "2099-03-01T00:00:00Z",
            renewed.state_revision,
        ),
        Err(DbError::ChangeIntakeConflict)
    ));
}

#[test]
fn final_record_is_idempotent_only_for_the_same_immutable_subject() {
    let fixture = Fixture::new();
    let repository = fixture.repository();
    let session = repository
        .create_session(&fixture.new_session("intake_1"))
        .unwrap();
    let confirmation = seed_confirmation(&repository, &session.id);
    let record = NewChangeIntakeRecord {
        id: ChangeIntakeRecordId::new("record_1"),
        session_id: session.id,
        project_id: ProjectId::new("project_1"),
        demand_id: DemandId::new("demand_1"),
        acceptance_id: AcceptanceId::new("acceptance_1"),
        confirmation_id: confirmation.id,
        selected_route: ChangeRoute::ImplementationCorrection,
        current_delivery_disposition: Some(CurrentDeliveryDisposition::RequiresCorrection),
        proposal_hash: confirmation.proposal_hash,
        context_hash: "context_hash".to_string(),
        output_refs: json!({"task_id": "task_2"}),
        presentation: fixture.new_session("unused").presentation,
        presentation_acknowledgement_id: PolicyPresentationAcknowledgementId::new(
            "presentation_ack_1",
        ),
        record_path: ".ai-dev/change-intake/demand_1/intake_1/record.md".to_string(),
        record_hash: "record_hash".to_string(),
    };

    repository.insert_final_record(&record).unwrap();
    repository.insert_final_record(&record).unwrap();

    let conflicting = NewChangeIntakeRecord {
        record_hash: "different_hash".to_string(),
        ..record
    };
    assert!(matches!(
        repository.insert_final_record(&conflicting),
        Err(DbError::ChangeIntakeConflict)
    ));
}

fn sample_proposal(
    session_id: &ChangeIntakeSessionId,
) -> workbench_api::domain::change_intake::ChangeIntakeProposal {
    serde_json::from_value(json!({
        "id": "proposal_1",
        "session_id": session_id,
        "sequence": 1,
        "advisor_kind": "scripted",
        "context_hash": "context_hash",
        "recommended_route": "implementation_correction",
        "summary": "建议修正实现。",
        "rationale": "需求未变化。",
        "impact": {
            "requirements": {"classification": "preserved", "reason": "不变"},
            "architecture": {"classification": "preserved", "reason": "不变"},
            "ui": {"classification": "implementation_gap", "reason": "缺口"},
            "testing": {"classification": "implementation_gap", "reason": "缺口"},
            "permissions": {"classification": "preserved", "reason": "不变"},
            "decision_boundary": {"classification": "preserved", "reason": "不变"}
        },
        "preserved_items": ["需求"],
        "changed_items": ["实现"],
        "route_blueprints": {
            "implementation_correction": {"available": false, "unavailable_reason": "测试", "blueprint": null},
            "current_demand_change": {"available": false, "unavailable_reason": "测试", "domain_plan": null},
            "backlog": {"available": false, "unavailable_reason": "测试", "draft_demand": null, "requires_correction_blueprint": null},
            "new_demand": {"available": false, "unavailable_reason": "测试", "draft_demand": null, "requires_correction_blueprint": null}
        },
        "missing_questions": [],
        "proposal_hash": "proposal_hash",
        "created_at": "2026-07-14T12:00:00Z"
    }))
    .unwrap()
}

fn seed_confirmation(
    repository: &ChangeIntakeRepository,
    session_id: &ChangeIntakeSessionId,
) -> workbench_api::domain::change_intake::ChangeIntakeConfirmation {
    let proposal = sample_proposal(session_id);
    let revision = repository
        .find_session(session_id)
        .unwrap()
        .unwrap()
        .state_revision;
    repository.insert_proposal(&proposal, revision).unwrap();
    let awaiting_confirmation = repository
        .transition_status(
            session_id,
            repository.find_session(session_id).unwrap().unwrap().status,
            repository
                .find_session(session_id)
                .unwrap()
                .unwrap()
                .state_revision,
            ChangeIntakeStatus::AwaitingRouteConfirmation,
            ChangeIntakeStage::UserConfirmation,
        )
        .unwrap();
    repository
        .confirm_route(
            &NewChangeIntakeConfirmation {
                id: ChangeIntakeConfirmationId::new("confirmation_1"),
                session_id: session_id.clone(),
                proposal_id: proposal.id,
                proposal_hash: proposal.proposal_hash,
                recommended_route: ChangeRoute::ImplementationCorrection,
                selected_route: ChangeRoute::ImplementationCorrection,
                override_reason: None,
                current_delivery_disposition: Some(CurrentDeliveryDisposition::RequiresCorrection),
                selected_blueprint: json!({"task": "task_2"}),
                subject_hash: "subject_hash".to_string(),
            },
            ChangeIntakeStatus::AwaitingRouteConfirmation,
            awaiting_confirmation.state_revision,
        )
        .unwrap()
}

fn sample_intent(
    session_id: &ChangeIntakeSessionId,
    confirmation: &workbench_api::domain::change_intake::ChangeIntakeConfirmation,
) -> NewMaterializationIntent {
    NewMaterializationIntent {
        id: ChangeIntakeMaterializationIntentId::new("intent_1"),
        session_id: session_id.clone(),
        confirmation_id: confirmation.id.clone(),
        subject_hash: confirmation.subject_hash.clone(),
        route: confirmation.selected_route,
        expected_state: json!({"session": session_id}),
        output_ids: json!({"task": "task_2"}),
        projection: json!({"record": "record.md"}),
        owned_paths: vec![".ai-dev/change-intake/demand_1/intake_1/record.md".to_string()],
    }
}

fn seed_context(connection: &rusqlite::Connection) {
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
            VALUES ('policy', '1', 'policy_hash', 'zh-CN', '1', 'presentation_hash', '{}',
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
                    'test', 'passed', 1);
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
