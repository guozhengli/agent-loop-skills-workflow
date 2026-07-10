use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::ai_dev_fs::layout::{DEMAND_DISCOVERY_FILES, SOURCE_OF_TRUTH_FILES};
use crate::domain::discovery::{
    DiscoveryCheckpoint, REQUIRED_DISCOVERY_DOMAINS, REQUIRED_READINESS_GATES,
};
use crate::domain::policy::SystemLoopPolicy;

const POLICY_JSON: &str =
    include_str!("../../../../docs/contracts/DEMAND_DISCOVERY_LOOP_CONTRACT_V1.json");

pub fn bundled_policy() -> Result<SystemLoopPolicy, PolicyLoadError> {
    let value: Value = serde_json::from_str(POLICY_JSON)?;
    let policy_id = required_string(&value, "policy_id")?;
    let version = required_string(&value, "version")?;
    let canonical = serde_json::to_string(&value)?;
    let content_hash = format!("{:x}", Sha256::digest(canonical.as_bytes()));

    Ok(SystemLoopPolicy {
        policy_id,
        version,
        content_hash,
        definition_json: canonical,
        contract_path: "docs/contracts/DEMAND_DISCOVERY_LOOP_CONTRACT_V1.json".to_string(),
    })
}

pub fn bundled_rules() -> Result<DemandDiscoveryRules, PolicyLoadError> {
    let rules: DemandDiscoveryRules = serde_json::from_str(POLICY_JSON)?;
    rules.validate_against_runtime()?;
    Ok(rules)
}

#[derive(Debug, Clone, Deserialize)]
pub struct DemandDiscoveryRules {
    pub authority: Vec<String>,
    pub allow_project_execution: bool,
    pub required_domains: Vec<String>,
    pub allowed_domain_statuses: Vec<String>,
    pub required_checkpoints: Vec<String>,
    pub required_demand_files: Vec<String>,
    pub required_source_of_truth_files: Vec<String>,
    pub allowed_operations: Vec<String>,
    pub forbidden_operations: Vec<String>,
    pub readiness: DemandDiscoveryReadiness,
    pub limits: DemandDiscoveryLimits,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DemandDiscoveryReadiness {
    pub mode: String,
    pub allow_percentage_override: bool,
    pub require_no_critical_assumptions: bool,
    pub require_structural_validation: bool,
    pub require_requirement_acceptance_mapping: bool,
    pub require_ui_state_coverage: bool,
    pub require_architecture_consistency: bool,
    pub require_test_evidence_mapping: bool,
    pub require_decision_boundary_coverage: bool,
    pub require_cross_file_consistency: bool,
}

impl DemandDiscoveryReadiness {
    pub fn all_required(&self) -> bool {
        self.mode == "all_required_gates"
            && !self.allow_percentage_override
            && self.require_no_critical_assumptions
            && self.require_structural_validation
            && self.require_requirement_acceptance_mapping
            && self.require_ui_state_coverage
            && self.require_architecture_consistency
            && self.require_test_evidence_mapping
            && self.require_decision_boundary_coverage
            && self.require_cross_file_consistency
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct DemandDiscoveryLimits {
    pub max_focused_attempts_per_critical_domain: i64,
    pub max_consecutive_no_progress_interactions: i64,
}

impl DemandDiscoveryRules {
    fn validate_against_runtime(&self) -> Result<(), PolicyLoadError> {
        let expected_domains = REQUIRED_DISCOVERY_DOMAINS
            .iter()
            .map(|domain| domain.as_str())
            .collect::<Vec<_>>();
        let expected_checkpoints = [
            DiscoveryCheckpoint::PolicyAcknowledgement,
            DiscoveryCheckpoint::ScopeConfirmation,
            DiscoveryCheckpoint::DesignConfirmation,
            DiscoveryCheckpoint::SourceOfTruthFreezeConfirmation,
            DiscoveryCheckpoint::DeliveryPlanConfirmation,
        ]
        .iter()
        .map(|checkpoint| checkpoint.as_str())
        .collect::<Vec<_>>();
        let expected_domain_statuses = [
            "confirmed",
            "not_applicable_with_reason",
            "blocked_for_user_decision",
        ];
        if self.authority != ["planning_read", "planning_write"]
            || self.allow_project_execution
            || self.required_domains != expected_domains
            || self.allowed_domain_statuses != expected_domain_statuses
            || self.required_checkpoints != expected_checkpoints
            || self.required_demand_files
                != DEMAND_DISCOVERY_FILES
                    .iter()
                    .map(|file| file.to_string())
                    .collect::<Vec<_>>()
            || self.required_source_of_truth_files
                != SOURCE_OF_TRUTH_FILES
                    .iter()
                    .map(|file| file.to_string())
                    .collect::<Vec<_>>()
            || !self.readiness.all_required()
            || self.limits.max_focused_attempts_per_critical_domain <= 0
            || self.limits.max_consecutive_no_progress_interactions <= 0
            || REQUIRED_READINESS_GATES.len() != 8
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
    #[error("packaged policy does not match runtime fixed contract definitions")]
    RuntimeMismatch,
}
