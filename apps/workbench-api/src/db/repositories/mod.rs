use rusqlite::Row;

pub use acceptance::AcceptanceReadRepository;
pub use change_intake::{
    ChangeIntakeRepository, CompletedMaterializationReconciliation,
    MalformedMaterializationReconciliation, MaterializationRecoveryCandidate,
};
pub(crate) use change_intake::{CompletedMaterializationExpected, MaterializationCommitExpected};
pub use delivery_plans::DeliveryPlanRepository;
pub use demands::DemandRepository;
pub use discovery_sessions::DiscoverySessionRepository;
pub(crate) use knowledge::{
    find_candidate_in_connection, find_feedback_in_connection, insert_feedback_and_transition,
};
pub use knowledge::{KnowledgeCandidateRecord, KnowledgeFeedbackRecord, KnowledgeReadRepository};
pub use loop_contracts::LoopContractRepository;
pub use policies::{
    PolicyAcknowledgementRepository, PolicyPresentationAcknowledgementRepository,
    RegisteredPolicyPresentation, SystemLoopPolicyRepository, SystemPolicyPresentationRepository,
};
pub use projects::ProjectRepository;
pub use run_events::{RunEventRecord, RunEventRepository};
pub use runs::RunRepository;
pub use source_of_truth::SourceOfTruthRepository;
pub use stories::UserStoryRepository;
pub use tasks::InternalTaskRepository;

mod acceptance;
pub(crate) mod change_intake;
mod delivery_plans;
mod demands;
mod discovery_sessions;
mod knowledge;
mod loop_contracts;
mod policies;
mod projects;
mod run_events;
mod runs;
mod source_of_truth;
mod stories;
mod tasks;

fn text(row: &Row<'_>, name: &str) -> rusqlite::Result<String> {
    row.get(name)
}
