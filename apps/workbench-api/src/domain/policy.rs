use serde::{Deserialize, Serialize};

use super::ids::{PolicyAcknowledgementId, PolicyPresentationAcknowledgementId, ProjectId};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyReference {
    pub policy_id: String,
    pub version: String,
    pub content_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemLoopPolicy {
    pub policy_id: String,
    pub version: String,
    pub content_hash: String,
    pub definition_json: String,
    pub contract_path: String,
}

impl SystemLoopPolicy {
    pub fn reference(&self) -> PolicyReference {
        PolicyReference {
            policy_id: self.policy_id.clone(),
            version: self.version.clone(),
            content_hash: self.content_hash.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyAcknowledgement {
    pub id: PolicyAcknowledgementId,
    pub project_id: ProjectId,
    pub policy: PolicyReference,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyPresentationReference {
    pub policy_id: String,
    pub policy_version: String,
    pub policy_hash: String,
    pub locale: String,
    pub presentation_version: String,
    pub presentation_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyPresentationAcknowledgement {
    pub id: PolicyPresentationAcknowledgementId,
    pub project_id: ProjectId,
    pub presentation: PolicyPresentationReference,
}
