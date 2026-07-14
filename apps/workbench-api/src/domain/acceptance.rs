use serde::{Deserialize, Serialize};

use super::ids::{
    AcceptanceId, DemandId, KnowledgeCandidateId, LoopContractId, PolicyAcknowledgementId,
    PolicyPresentationAcknowledgementId, ProjectId, RunId, SourceOfTruthSnapshotId, TaskId,
};
use super::policy::{PolicyPresentationReference, PolicyReference};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcceptanceDecision {
    Accepted,
    ChangeRequested,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcceptanceWriteIntentStatus {
    Prepared,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptanceRecord {
    pub id: AcceptanceId,
    pub project_id: ProjectId,
    pub demand_id: DemandId,
    pub task_id: TaskId,
    pub run_id: RunId,
    pub policy: PolicyReference,
    pub policy_acknowledgement_id: PolicyAcknowledgementId,
    #[serde(default)]
    pub presentation: Option<PolicyPresentationReference>,
    #[serde(default)]
    pub presentation_acknowledgement_id: Option<PolicyPresentationAcknowledgementId>,
    pub decision: AcceptanceDecision,
    pub reason: Option<String>,
    pub source_snapshot_id: SourceOfTruthSnapshotId,
    pub source_snapshot_hash: String,
    pub task_context_hash: String,
    pub loop_contract_id: LoopContractId,
    pub loop_contract_hash: String,
    pub evidence_manifest_hash: String,
    pub change_summary_hash: String,
    pub reviewer_result_hash: String,
    pub knowledge_candidate_id: Option<KnowledgeCandidateId>,
    pub record_path: String,
    pub record_hash: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewerFindingSeverity {
    Blocking,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewerFinding {
    pub severity: ReviewerFindingSeverity,
    pub criterion: String,
    pub message: String,
    pub evidence_refs: Vec<String>,
}
