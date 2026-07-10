use serde_json::Value;
use sha2::{Digest, Sha256};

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
}
