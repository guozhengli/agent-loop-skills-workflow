use serde::{Deserialize, Serialize};

use super::ids::KnowledgeCandidateId;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KnowledgeStatus {
    Suggested,
    Trusted,
    Experimental,
    Rejected,
    ProjectOnly,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeCandidate {
    pub id: KnowledgeCandidateId,
    pub title: String,
    pub body: String,
    pub status: KnowledgeStatus,
}
