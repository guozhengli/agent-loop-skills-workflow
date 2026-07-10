use serde::{Deserialize, Serialize};

use crate::agent::adapter::{IterationResult, IterationResultStatus};

use super::reviewer::{ReviewerResult, ReviewerStatus, VerificationResult, VerificationStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgressStatus {
    Progress,
    NoProgress,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgressEvaluation {
    pub status: ProgressStatus,
    pub signals: Vec<String>,
    pub no_progress_class: Option<String>,
}

pub fn evaluate_progress(
    previous_state_hash: Option<&str>,
    previous_failure_class: Option<&str>,
    result: &IterationResult,
    verification: &VerificationResult,
    reviewer: &ReviewerResult,
) -> ProgressEvaluation {
    let mut signals = Vec::new();
    if previous_state_hash != Some(result.observed_state_hash.as_str())
        && result.status == IterationResultStatus::Changed
    {
        signals.push("authorized workspace state changed".to_string());
    }
    if !result.changed_files.is_empty() {
        signals.push("authorized files changed".to_string());
    }
    if verification.status == VerificationStatus::Passed {
        signals.push("deterministic verification passed".to_string());
    } else if previous_failure_class.is_some()
        && previous_failure_class != verification.failure_class.as_deref()
    {
        signals.push("verification failure class changed".to_string());
    }
    if reviewer.status == ReviewerStatus::Approved {
        signals.push("independent review approved".to_string());
    }

    if signals.is_empty() {
        ProgressEvaluation {
            status: ProgressStatus::NoProgress,
            signals,
            no_progress_class: verification
                .failure_class
                .clone()
                .or_else(|| Some("no_observable_delta".to_string())),
        }
    } else {
        ProgressEvaluation {
            status: ProgressStatus::Progress,
            signals,
            no_progress_class: None,
        }
    }
}
