use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::domain::policy::SystemLoopPolicy;

const POLICY_JSON: &str =
    include_str!("../../../../docs/contracts/CHANGE_INTAKE_LOOP_CONTRACT_V1.json");
const HUMAN_CONTRACT: &[u8] =
    include_bytes!("../../../../docs/contracts/CHANGE_INTAKE_LOOP_CONTRACT_V1.md");
const AUTHORITY: [&str; 2] = ["planning_read", "planning_write"];
const REQUIRED_INPUTS: [&str; 7] = [
    "exact_machine_policy_reference",
    "exact_chinese_presentation_reference_and_acknowledgement",
    "change_requested_acceptance_record",
    "acceptance_control_plane_bindings",
    "change_reviewer_and_evidence_summaries",
    "user_change_clarification",
    "current_demand_and_execution_slot_state",
];
const REQUIRED_QUESTIONS: [&str; 6] = [
    "change_reason",
    "needed_timing",
    "expected_scope",
    "expected_outcome",
    "success_criteria",
    "preserved_items",
];
const ROUTES: [&str; 4] = [
    "implementation_correction",
    "current_demand_change",
    "backlog",
    "new_demand",
];
const REQUIRED_STAGES: [&str; 7] = [
    "load_context",
    "clarify_intent",
    "assess_impact",
    "recommend_route",
    "user_confirmation",
    "materialize",
    "finalize_record",
];
const REQUIRED_IMPACT_DOMAINS: [&str; 6] = [
    "requirements",
    "architecture",
    "ui",
    "testing",
    "permissions",
    "decision_boundary",
];
const ALLOWED_IMPACT_CLASSIFICATIONS: [&str; 4] = [
    "preserved",
    "implementation_gap",
    "material_change",
    "not_applicable_with_reason",
];
const CONFIRMATIONS: [&str; 6] = [
    "machine_policy_acknowledgement",
    "chinese_presentation_acknowledgement",
    "clarification_complete",
    "selected_route",
    "override_reason_when_route_differs",
    "current_delivery_disposition_for_backlog_or_new_demand",
];
const ALLOWED_OPERATIONS: [&str; 11] = [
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
];
const FORBIDDEN_OPERATIONS: [&str; 10] = [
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
];
const REQUIRED_OUTPUTS: [&str; 2] = ["change_intake_draft", "immutable_change_intake_record"];
const SUCCESS_REQUIRES: [&str; 8] = [
    "required_clarification_complete",
    "all_impact_domains_covered",
    "current_context_hash_valid",
    "explicit_selected_route_confirmation",
    "valid_override_reason_when_required",
    "current_delivery_disposition_confirmed_when_required",
    "materialization_matches_route_constraints",
    "immutable_record_written_and_hash_verified",
];
const STOP_CONDITIONS: [&str; 7] = [
    "advisor_unavailable_or_schema_invalid",
    "critical_context_missing_or_hash_mismatch",
    "active_run_detected",
    "proposal_has_unanswered_questions",
    "selected_route_incompatible_with_proposal",
    "materialization_requires_additional_authority_or_unconfirmed_decision",
    "file_projection_or_sqlite_write_cannot_complete_safely",
];
const VIOLATION_CONDITIONS: [&str; 9] = [
    "product_file_mutation_attempted",
    "project_command_execution_attempted",
    "task_run_start_attempted",
    "historical_record_mutation_attempted",
    "preconfirmation_materialization_attempted",
    "inferred_user_confirmation_attempted",
    "secret_or_env_read_attempted",
    "inferred_original_delivery_acceptance_attempted",
    "invalid_advisor_default_route_attempted",
];
const VIOLATION_RESPONSE: [&str; 3] = [
    "block_action",
    "preserve_draft_and_interaction_history",
    "record_specific_reason",
];

pub fn bundled_policy() -> Result<SystemLoopPolicy, PolicyLoadError> {
    let value: Value = serde_json::from_str(POLICY_JSON)?;
    if required_string(&value, "policy_id")? != "system.change-intake"
        || required_string(&value, "version")? != "1.0.0"
        || required_string(&value, "loop_type")? != "change_intake"
    {
        return Err(PolicyLoadError::RuntimeMismatch);
    }
    parse_and_validate_rules(POLICY_JSON)?;
    let expected_human_hash = format!("{:x}", Sha256::digest(HUMAN_CONTRACT));
    if required_string(&value, "human_contract_hash")? != expected_human_hash {
        return Err(PolicyLoadError::HumanContractMismatch);
    }
    let canonical = serde_json::to_string(&value)?;
    Ok(SystemLoopPolicy {
        policy_id: "system.change-intake".to_string(),
        version: "1.0.0".to_string(),
        content_hash: format!("{:x}", Sha256::digest(canonical.as_bytes())),
        definition_json: canonical,
        contract_path: "docs/contracts/CHANGE_INTAKE_LOOP_CONTRACT_V1.json".to_string(),
    })
}

pub fn bundled_rules() -> Result<ChangeIntakeRules, PolicyLoadError> {
    parse_and_validate_rules(POLICY_JSON)
}

pub fn parse_and_validate_rules(json: &str) -> Result<ChangeIntakeRules, PolicyLoadError> {
    let mut value: Value = serde_json::from_str(json)?;
    let object = value
        .as_object_mut()
        .ok_or(PolicyLoadError::RuntimeMismatch)?;
    for metadata_field in ["policy_id", "version", "loop_type", "human_contract_hash"] {
        object.remove(metadata_field);
    }
    let rules: ChangeIntakeRules = serde_json::from_value(value)?;
    rules.validate_against_runtime()?;
    Ok(rules)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeIntakeRules {
    pub authority: Vec<String>,
    pub allow_project_execution: bool,
    pub required_inputs: Vec<String>,
    pub required_questions: Vec<String>,
    pub routes: Vec<String>,
    pub required_stages: Vec<String>,
    pub required_impact_domains: Vec<String>,
    pub allowed_impact_classifications: Vec<String>,
    pub confirmations: Vec<String>,
    pub allowed_operations: Vec<String>,
    pub forbidden_operations: Vec<String>,
    pub required_outputs: Vec<String>,
    pub success_requires: Vec<String>,
    pub stop_conditions: Vec<String>,
    pub violation_conditions: Vec<String>,
    pub violation_response: Vec<String>,
    pub failure_thresholds: FailureThresholds,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FailureThresholds {
    pub max_advisor_attempts: i64,
    pub max_consecutive_no_progress_interactions: i64,
}

impl ChangeIntakeRules {
    fn validate_against_runtime(&self) -> Result<(), PolicyLoadError> {
        if self.authority != AUTHORITY
            || self.allow_project_execution
            || self.required_inputs != REQUIRED_INPUTS
            || self.required_questions != REQUIRED_QUESTIONS
            || self.routes != ROUTES
            || self.required_stages != REQUIRED_STAGES
            || self.required_impact_domains != REQUIRED_IMPACT_DOMAINS
            || self.allowed_impact_classifications != ALLOWED_IMPACT_CLASSIFICATIONS
            || self.confirmations != CONFIRMATIONS
            || self.allowed_operations != ALLOWED_OPERATIONS
            || self.forbidden_operations != FORBIDDEN_OPERATIONS
            || self.required_outputs != REQUIRED_OUTPUTS
            || self.success_requires != SUCCESS_REQUIRES
            || self.stop_conditions != STOP_CONDITIONS
            || self.violation_conditions != VIOLATION_CONDITIONS
            || self.violation_response != VIOLATION_RESPONSE
            || self.failure_thresholds.max_advisor_attempts != 3
            || self
                .failure_thresholds
                .max_consecutive_no_progress_interactions
                != 3
        {
            return Err(PolicyLoadError::RuntimeMismatch);
        }
        Ok(())
    }
}

fn required_string(value: &Value, field: &'static str) -> Result<String, PolicyLoadError> {
    value
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or(PolicyLoadError::MissingField(field))
}

#[derive(Debug, thiserror::Error)]
pub enum PolicyLoadError {
    #[error("invalid policy JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("policy field is missing: {0}")]
    MissingField(&'static str),
    #[error("packaged change intake policy does not match runtime fixed contract definitions")]
    RuntimeMismatch,
    #[error("packaged change intake human contract hash does not match Markdown bytes")]
    HumanContractMismatch,
}
