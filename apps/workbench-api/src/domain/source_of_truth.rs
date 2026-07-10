use serde::{Deserialize, Serialize};

use std::path::PathBuf;

use super::ids::{DemandId, DiscoverySessionId, SourceOfTruthSnapshotId};
use super::policy::PolicyReference;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceOfTruthStatus {
    Draft,
    Frozen,
    Current,
    Superseded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceOfTruthSnapshot {
    pub id: SourceOfTruthSnapshotId,
    pub demand_id: DemandId,
    pub discovery_session_id: Option<DiscoverySessionId>,
    pub policy: Option<PolicyReference>,
    pub version: i64,
    pub status: SourceOfTruthStatus,
    pub content_hash: String,
    pub manifest_path: PathBuf,
    pub project_source_of_truth_path: PathBuf,
    pub prd_path: PathBuf,
    pub architecture_path: PathBuf,
    pub ui_spec_path: PathBuf,
    pub test_plan_path: PathBuf,
    pub acceptance_path: PathBuf,
    pub decision_boundary_path: PathBuf,
}
