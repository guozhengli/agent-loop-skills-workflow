use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::registry;
use crate::domain::policy::PolicyPresentationReference;

const DEMAND_DISCOVERY_PRESENTATION: &str = include_str!(
    "../../../../docs/contracts/presentations/DEMAND_DISCOVERY_LOOP_CONTRACT_V1.zh-CN.json"
);
const ACCEPTANCE_PRESENTATION: &str =
    include_str!("../../../../docs/contracts/presentations/ACCEPTANCE_LOOP_CONTRACT_V1.zh-CN.json");
const CHANGE_INTAKE_PRESENTATION: &str = include_str!(
    "../../../../docs/contracts/presentations/CHANGE_INTAKE_LOOP_CONTRACT_V1.zh-CN.json"
);
const EXPECTED_PRESENTATIONS: [(&str, &str, &str, &str, &str); 3] = [
    (
        "system.demand-discovery",
        "1.0.0",
        "zh-CN",
        "1.0.0",
        "0b6e58ba2a4ca87e84a54fc4a18eb2b65e1ecdbeebc3551d9d9841f413b5482c",
    ),
    (
        "system.acceptance",
        "1.0.0",
        "zh-CN",
        "1.0.0",
        "4927b602a93262322941ab169153517c41a642e0b1de1e862968593ac306b591",
    ),
    (
        "system.change-intake",
        "1.0.0",
        "zh-CN",
        "1.0.0",
        "543e63d1b19ad4a80a8a7b0f52b84ff3c2e1d65c31aa2f42e58b0e2a28cfd564",
    ),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyPresentation {
    pub reference: PolicyPresentationReference,
    pub sections: Value,
    pub definition_json: String,
    pub artifact_path: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    policy_id: String,
    policy_version: String,
    policy_hash: String,
    locale: String,
    presentation_version: String,
    sections: Value,
}

pub fn bundled_presentations() -> Result<Vec<PolicyPresentation>, PresentationLoadError> {
    [
        DEMAND_DISCOVERY_PRESENTATION,
        ACCEPTANCE_PRESENTATION,
        CHANGE_INTAKE_PRESENTATION,
    ]
    .into_iter()
    .map(parse_and_validate_presentation)
    .collect()
}

pub fn bundled_presentation(
    policy_id: &str,
    policy_version: &str,
    locale: &str,
) -> Result<Option<PolicyPresentation>, PresentationLoadError> {
    Ok(bundled_presentations()?.into_iter().find(|presentation| {
        presentation.reference.policy_id == policy_id
            && presentation.reference.policy_version == policy_version
            && presentation.reference.locale == locale
    }))
}

pub fn canonical_presentation_hash(json: &str) -> Result<String, PresentationLoadError> {
    let value: Value = serde_json::from_str(json)?;
    let canonical = serde_json::to_string(&value)?;
    Ok(format!("{:x}", Sha256::digest(canonical.as_bytes())))
}

pub fn parse_and_validate_presentation(
    json: &str,
) -> Result<PolicyPresentation, PresentationLoadError> {
    let value: Value = serde_json::from_str(json)?;
    let definition: Definition = serde_json::from_value(value.clone())?;
    if definition.sections.as_object().is_none_or(|v| v.is_empty()) {
        return Err(PresentationLoadError::RuntimeMismatch);
    }
    let expected_hash = EXPECTED_PRESENTATIONS
        .iter()
        .find(
            |(policy_id, policy_version, locale, presentation_version, _)| {
                definition.policy_id == *policy_id
                    && definition.policy_version == *policy_version
                    && definition.locale == *locale
                    && definition.presentation_version == *presentation_version
            },
        )
        .map(|(_, _, _, _, hash)| *hash)
        .ok_or(PresentationLoadError::UnknownPresentation)?;
    let machine = registry::bundled_policy(&definition.policy_id, &definition.policy_version)?
        .ok_or(PresentationLoadError::UnknownPolicy)?;
    if definition.policy_hash != machine.policy.content_hash {
        return Err(PresentationLoadError::PolicyHashMismatch);
    }
    let canonical = serde_json::to_string(&value)?;
    let presentation_hash = format!("{:x}", Sha256::digest(canonical.as_bytes()));
    if presentation_hash != expected_hash {
        return Err(PresentationLoadError::PresentationHashMismatch);
    }
    let artifact_path = presentation_artifact_path(&definition.policy_id)?.to_string();
    Ok(PolicyPresentation {
        reference: PolicyPresentationReference {
            policy_id: definition.policy_id,
            policy_version: definition.policy_version,
            policy_hash: definition.policy_hash,
            locale: definition.locale,
            presentation_version: definition.presentation_version,
            presentation_hash,
        },
        sections: definition.sections,
        definition_json: canonical,
        artifact_path,
    })
}

fn presentation_artifact_path(policy_id: &str) -> Result<&'static str, PresentationLoadError> {
    match policy_id {
        "system.demand-discovery" => {
            Ok("docs/contracts/presentations/DEMAND_DISCOVERY_LOOP_CONTRACT_V1.zh-CN.json")
        }
        "system.acceptance" => {
            Ok("docs/contracts/presentations/ACCEPTANCE_LOOP_CONTRACT_V1.zh-CN.json")
        }
        "system.change-intake" => {
            Ok("docs/contracts/presentations/CHANGE_INTAKE_LOOP_CONTRACT_V1.zh-CN.json")
        }
        _ => Err(PresentationLoadError::UnknownPresentation),
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PresentationLoadError {
    #[error("invalid presentation JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Registry(#[from] registry::PolicyRegistryError),
    #[error("presentation references an unknown policy")]
    UnknownPolicy,
    #[error("presentation identity is not registered as a bundled presentation")]
    UnknownPresentation,
    #[error("presentation policy hash does not match the packaged machine policy")]
    PolicyHashMismatch,
    #[error("presentation content hash does not match the bundled expected hash")]
    PresentationHashMismatch,
    #[error("packaged presentation does not match runtime requirements")]
    RuntimeMismatch,
}
