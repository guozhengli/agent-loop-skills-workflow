use serde::{Deserialize, Serialize};
use std::fmt::{Display, Formatter};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeIntakeParseError {
    enum_name: &'static str,
    value: String,
}

impl ChangeIntakeParseError {
    fn new(enum_name: &'static str, value: &str) -> Self {
        Self {
            enum_name,
            value: value.to_owned(),
        }
    }
}

impl Display for ChangeIntakeParseError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "unknown {} value: {}",
            self.enum_name, self.value
        )
    }
}

impl std::error::Error for ChangeIntakeParseError {}

macro_rules! strict_enum {
    ($name:ident { $($variant:ident => $value:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $value),+
                }
            }

            pub fn parse(value: &str) -> Result<Self, ChangeIntakeParseError> {
                match value {
                    $($value => Ok(Self::$variant)),+,
                    _ => Err(ChangeIntakeParseError::new(stringify!($name), value)),
                }
            }
        }
    };
}

strict_enum!(ChangeIntakeStatus {
    Created => "created",
    Clarifying => "clarifying",
    Assessing => "assessing",
    AwaitingRouteConfirmation => "awaiting_route_confirmation",
    Materializing => "materializing",
    MaterializationFailed => "materialization_failed",
    Completed => "completed",
    Blocked => "blocked",
    Paused => "paused",
    Cancelled => "cancelled",
    PolicyViolation => "policy_violation",
});

impl ChangeIntakeStatus {
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Created
                | Self::Clarifying
                | Self::Assessing
                | Self::AwaitingRouteConfirmation
                | Self::Materializing
                | Self::MaterializationFailed
                | Self::Blocked
                | Self::Paused
        )
    }

    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Cancelled | Self::PolicyViolation
        )
    }
}

strict_enum!(ChangeIntakeStage {
    LoadContext => "load_context",
    ClarifyIntent => "clarify_intent",
    AssessImpact => "assess_impact",
    RecommendRoute => "recommend_route",
    UserConfirmation => "user_confirmation",
    Materialize => "materialize",
    FinalizeRecord => "finalize_record",
});

strict_enum!(ChangeRoute {
    ImplementationCorrection => "implementation_correction",
    CurrentDemandChange => "current_demand_change",
    Backlog => "backlog",
    NewDemand => "new_demand",
});

strict_enum!(CurrentDeliveryDisposition {
    RequiresCorrection => "requires_correction",
    CloseUnaccepted => "close_unaccepted",
});

strict_enum!(ImpactClassification {
    Preserved => "preserved",
    ImplementationGap => "implementation_gap",
    MaterialChange => "material_change",
    NotApplicableWithReason => "not_applicable_with_reason",
});

strict_enum!(MaterializationIntentStatus {
    Prepared => "prepared",
    FilesInstalled => "files_installed",
    Committed => "committed",
    Failed => "failed",
});
