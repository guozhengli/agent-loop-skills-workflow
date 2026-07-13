use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoordinatorDisposition {
    Continue,
    Retry,
    Passed,
    Paused,
    Failed,
    Escalated,
    Cancelled,
}

impl CoordinatorDisposition {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Continue => "continue",
            Self::Retry => "retry",
            Self::Passed => "passed",
            Self::Paused => "paused",
            Self::Failed => "failed",
            Self::Escalated => "escalated",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Passed | Self::Paused | Self::Failed | Self::Escalated | Self::Cancelled
        )
    }
}
