use serde::{Deserialize, Serialize};
use std::fmt::{Display, Formatter};
use uuid::Uuid;

macro_rules! typed_id {
    ($name:ident, $prefix:literal) => {
        #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            pub fn generate() -> Self {
                Self(format!("{}_{}", $prefix, Uuid::new_v4().simple()))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl Display for $name {
            fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
                formatter.write_str(&self.0)
            }
        }
    };
}

typed_id!(ProjectId, "project");
typed_id!(DemandId, "demand");
typed_id!(SourceOfTruthSnapshotId, "sot");
typed_id!(LoopContractId, "contract");
typed_id!(StoryId, "story");
typed_id!(TaskId, "task");
typed_id!(RunId, "run");
typed_id!(EvidenceId, "evidence");
typed_id!(DecisionId, "decision");
typed_id!(KnowledgeCandidateId, "knowledge");
typed_id!(AcceptanceId, "acceptance");
typed_id!(AcceptanceWriteIntentId, "acceptance_write_intent");
typed_id!(FeedbackId, "feedback");
typed_id!(PolicyAcknowledgementId, "policy_ack");
typed_id!(DiscoverySessionId, "discovery");
typed_id!(DiscoveryInteractionId, "discovery_interaction");
typed_id!(ConfirmationRecordId, "confirmation");
typed_id!(DeliveryPlanId, "delivery_plan");
typed_id!(DiscoveryEvidenceId, "discovery_evidence");
typed_id!(ChangeIntakeSessionId, "change_intake_session");
typed_id!(ChangeIntakeInteractionId, "change_intake_interaction");
typed_id!(ChangeIntakeProposalId, "change_intake_proposal");
typed_id!(ChangeIntakeConfirmationId, "change_intake_confirmation");
typed_id!(
    ChangeIntakeMaterializationIntentId,
    "change_intake_materialization_intent"
);
typed_id!(ChangeIntakeRecordId, "change_intake_record");
typed_id!(
    PolicyPresentationAcknowledgementId,
    "policy_presentation_ack"
);
