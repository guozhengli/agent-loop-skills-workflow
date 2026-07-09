use serde::{Deserialize, Serialize};

use super::ids::{DemandId, SourceOfTruthSnapshotId};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceOfTruthStatus {
    Draft,
    Frozen,
    Superseded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceOfTruthSnapshot {
    pub id: SourceOfTruthSnapshotId,
    pub demand_id: DemandId,
    pub version: i64,
    pub status: SourceOfTruthStatus,
}
