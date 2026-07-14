use serde_json::Value;
use sha2::{Digest, Sha256};
use workbench_api::policies::change_intake::{
    bundled_policy, bundled_rules, parse_and_validate_rules,
};

#[test]
fn change_intake_policy_is_planning_only() {
    let rules = bundled_rules().unwrap();

    assert!(!rules.allow_project_execution);
    assert_eq!(
        rules.routes,
        [
            "implementation_correction",
            "current_demand_change",
            "backlog",
            "new_demand",
        ]
    );
    assert!(rules
        .forbidden_operations
        .contains(&"write_product_file".to_string()));
    assert!(rules
        .forbidden_operations
        .contains(&"confirm_on_behalf_of_user".to_string()));
}

#[test]
fn change_intake_policy_matches_the_fixed_runtime_contract() {
    let policy = bundled_policy().unwrap();
    let rules = bundled_rules().unwrap();

    assert_eq!(policy.policy_id, "system.change-intake");
    assert_eq!(policy.version, "1.0.0");
    assert_eq!(rules.authority, ["planning_read", "planning_write"]);
    assert_eq!(
        rules.required_stages,
        [
            "load_context",
            "clarify_intent",
            "assess_impact",
            "recommend_route",
            "user_confirmation",
            "materialize",
            "finalize_record",
        ]
    );
    assert_eq!(
        rules.required_impact_domains,
        [
            "requirements",
            "architecture",
            "ui",
            "testing",
            "permissions",
            "decision_boundary",
        ]
    );
    assert_eq!(
        rules.required_questions,
        [
            "change_reason",
            "needed_timing",
            "expected_scope",
            "expected_outcome",
            "success_criteria",
            "preserved_items",
        ]
    );
    assert_eq!(
        rules.confirmations,
        [
            "machine_policy_acknowledgement",
            "chinese_presentation_acknowledgement",
            "clarification_complete",
            "selected_route",
            "override_reason_when_route_differs",
            "current_delivery_disposition_for_backlog_or_new_demand",
        ]
    );
    assert_eq!(
        rules.allowed_operations,
        [
            "read_redacted_control_plane_context",
            "record_policy_acknowledgement",
            "record_presentation_acknowledgement",
            "record_clarification_interaction",
            "invoke_read_only_change_intake_advisor",
            "write_proposal_and_readiness",
            "record_route_confirmation",
            "materialize_confirmed_control_plane_objects",
            "write_change_intake_draft",
            "write_immutable_change_intake_record",
            "record_materialization_recovery_intent",
        ]
    );
    assert_eq!(
        rules.forbidden_operations,
        [
            "write_product_file",
            "execute_project_command",
            "start_task_run",
            "modify_historical_control_plane_record",
            "materialize_before_route_confirmation",
            "confirm_on_behalf_of_user",
            "read_secret",
            "read_env_file",
            "infer_original_delivery_accepted",
            "default_route_on_invalid_advisor_output",
        ]
    );
    assert_eq!(
        rules.success_requires,
        [
            "required_clarification_complete",
            "all_impact_domains_covered",
            "current_context_hash_valid",
            "explicit_selected_route_confirmation",
            "valid_override_reason_when_required",
            "current_delivery_disposition_confirmed_when_required",
            "materialization_matches_route_constraints",
            "immutable_record_written_and_hash_verified",
        ]
    );
    assert_eq!(
        rules.stop_conditions,
        [
            "advisor_unavailable_or_schema_invalid",
            "critical_context_missing_or_hash_mismatch",
            "active_run_detected",
            "proposal_has_unanswered_questions",
            "selected_route_incompatible_with_proposal",
            "materialization_requires_additional_authority_or_unconfirmed_decision",
            "file_projection_or_sqlite_write_cannot_complete_safely",
        ]
    );
    assert_eq!(
        rules.violation_conditions,
        [
            "product_file_mutation_attempted",
            "project_command_execution_attempted",
            "task_run_start_attempted",
            "historical_record_mutation_attempted",
            "preconfirmation_materialization_attempted",
            "inferred_user_confirmation_attempted",
            "secret_or_env_read_attempted",
            "inferred_original_delivery_acceptance_attempted",
            "invalid_advisor_default_route_attempted",
        ]
    );
    assert_eq!(
        rules.required_outputs,
        ["change_intake_draft", "immutable_change_intake_record"]
    );
    assert_eq!(rules.failure_thresholds.max_advisor_attempts, 3);
    assert_eq!(
        rules
            .failure_thresholds
            .max_consecutive_no_progress_interactions,
        3
    );
}

#[test]
fn machine_policy_binds_the_exact_chinese_human_contract_bytes() {
    let machine: Value = serde_json::from_str(include_str!(
        "../../../docs/contracts/CHANGE_INTAKE_LOOP_CONTRACT_V1.json"
    ))
    .unwrap();
    let human = include_bytes!("../../../docs/contracts/CHANGE_INTAKE_LOOP_CONTRACT_V1.md");
    let expected = format!("{:x}", Sha256::digest(human));

    assert_eq!(machine["human_contract_hash"], expected);
}

#[test]
fn runtime_rejects_missing_authorization_relevant_rules() {
    let packaged: Value = serde_json::from_str(include_str!(
        "../../../docs/contracts/CHANGE_INTAKE_LOOP_CONTRACT_V1.json"
    ))
    .unwrap();

    for field in [
        "required_stages",
        "required_impact_domains",
        "routes",
        "required_questions",
        "confirmations",
        "allowed_operations",
        "stop_conditions",
        "success_requires",
        "forbidden_operations",
        "violation_conditions",
        "required_outputs",
    ] {
        let mut changed = packaged.clone();
        changed[field].as_array_mut().unwrap().pop();
        assert!(
            parse_and_validate_rules(&serde_json::to_string(&changed).unwrap()).is_err(),
            "missing {field} entry must be rejected"
        );
    }
}

#[test]
fn runtime_rejects_unknown_policy_and_failure_threshold_fields() {
    let packaged: Value = serde_json::from_str(include_str!(
        "../../../docs/contracts/CHANGE_INTAKE_LOOP_CONTRACT_V1.json"
    ))
    .unwrap();

    let mut unknown_policy_field = packaged.clone();
    unknown_policy_field["required_stage"] = serde_json::json!([]);
    assert!(
        parse_and_validate_rules(&serde_json::to_string(&unknown_policy_field).unwrap()).is_err()
    );

    let mut unknown_threshold_field = packaged;
    unknown_threshold_field["failure_thresholds"]["max_adviser_attempts"] = serde_json::json!(3);
    assert!(
        parse_and_validate_rules(&serde_json::to_string(&unknown_threshold_field).unwrap())
            .is_err()
    );
}
