use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::domain::policy::SystemLoopPolicy;

const POLICY_JSON: &str =
    include_str!("../../../../docs/contracts/ACCEPTANCE_LOOP_CONTRACT_V1.json");
const AUTHORITY: [&str; 2] = ["planning_read", "planning_write"];
const ALLOWED_DECISIONS: [&str; 2] = ["accepted", "change_requested"];
const REQUIRED_INPUTS: [&str; 5] = [
    "passed_run",
    "current_immutable_bindings",
    "change_summary",
    "reviewer_result",
    "required_evidence",
];
const REQUIRED_PRESENTATION: [&str; 5] = [
    "criterion_status",
    "verification_evidence",
    "changed_files",
    "reviewer_findings",
    "unresolved_limitations",
];
const ALLOWED_OPERATIONS: [&str; 6] = [
    "read_acceptance_evidence",
    "record_policy_acknowledgement",
    "record_acceptance_decision",
    "write_acceptance_audit",
    "create_knowledge_candidate",
    "record_knowledge_feedback",
];
const FORBIDDEN_OPERATIONS: [&str; 8] = [
    "write_product_file",
    "execute_project_command",
    "start_task_run",
    "change_source_of_truth",
    "change_loop_contract",
    "read_secret",
    "confirm_on_behalf_of_user",
    "hide_required_evidence",
];
const REQUIRED_OUTPUTS: [&str; 1] = ["acceptance_record"];
const SUCCESS_REQUIRES: [&str; 4] = [
    "explicit_user_decision",
    "current_binding_integrity",
    "complete_evidence_manifest",
    "independent_checker_approval",
];
const STOP_CONDITIONS: [&str; 4] = [
    "decision_recorded",
    "stale_binding_detected",
    "evidence_incomplete",
    "conflicting_prior_decision",
];
const VIOLATION_CONDITIONS: [&str; 6] = [
    "product_file_mutation_attempted",
    "task_execution_attempted",
    "project_command_execution_attempted",
    "contract_weakening_attempted",
    "inferred_user_approval_attempted",
    "required_evidence_omission_attempted",
];
const VIOLATION_RESPONSE: [&str; 2] = ["block_action", "preserve_passed_run"];

pub fn bundled_policy() -> Result<SystemLoopPolicy, PolicyLoadError> {
    let value: Value = serde_json::from_str(POLICY_JSON)?;
    let policy_id = required_string(&value, "policy_id")?;
    let version = required_string(&value, "version")?;
    if policy_id != "system.acceptance"
        || version != "1.0.0"
        || required_string(&value, "loop_type")? != "acceptance"
    {
        return Err(PolicyLoadError::RuntimeMismatch);
    }
    parse_and_validate_rules(POLICY_JSON)?;
    let canonical = serde_json::to_string(&value)?;
    let content_hash = format!("{:x}", Sha256::digest(canonical.as_bytes()));

    Ok(SystemLoopPolicy {
        policy_id,
        version,
        content_hash,
        definition_json: canonical,
        contract_path: "docs/contracts/ACCEPTANCE_LOOP_CONTRACT_V1.json".to_string(),
    })
}

pub fn bundled_rules() -> Result<AcceptanceRules, PolicyLoadError> {
    parse_and_validate_rules(POLICY_JSON)
}

pub fn parse_and_validate_rules(json: &str) -> Result<AcceptanceRules, PolicyLoadError> {
    let rules: AcceptanceRules = serde_json::from_str(json)?;
    rules.validate_against_runtime()?;
    Ok(rules)
}

#[derive(Debug, Clone, Deserialize)]
pub struct AcceptanceRules {
    pub authority: Vec<String>,
    pub allow_project_execution: bool,
    pub allowed_decisions: Vec<String>,
    pub required_inputs: Vec<String>,
    pub required_presentation: Vec<String>,
    pub allowed_operations: Vec<String>,
    pub forbidden_operations: Vec<String>,
    pub required_outputs: Vec<String>,
    pub success_requires: Vec<String>,
    pub stop_conditions: Vec<String>,
    pub violation_conditions: Vec<String>,
    pub violation_response: Vec<String>,
}

impl AcceptanceRules {
    fn validate_against_runtime(&self) -> Result<(), PolicyLoadError> {
        if self.authority != AUTHORITY
            || self.allow_project_execution
            || self.allowed_decisions != ALLOWED_DECISIONS
            || self.required_inputs != REQUIRED_INPUTS
            || self.required_presentation != REQUIRED_PRESENTATION
            || self.allowed_operations != ALLOWED_OPERATIONS
            || self.forbidden_operations != FORBIDDEN_OPERATIONS
            || self.required_outputs != REQUIRED_OUTPUTS
            || self.success_requires != SUCCESS_REQUIRES
            || self.stop_conditions != STOP_CONDITIONS
            || self.violation_conditions != VIOLATION_CONDITIONS
            || self.violation_response != VIOLATION_RESPONSE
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
    #[error("packaged acceptance policy does not match runtime fixed contract definitions")]
    RuntimeMismatch,
}
