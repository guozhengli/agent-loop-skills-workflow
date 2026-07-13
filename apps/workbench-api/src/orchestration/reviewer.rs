use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::agent::adapter::{AgentEventSink, IterationResult};
use crate::agent::task_context::{ReviewContext, VerificationContext};
use crate::domain::acceptance::ReviewerFinding;
use crate::domain::ids::RunId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationStatus {
    Passed,
    Failed,
    NotRun,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VerificationResult {
    pub status: VerificationStatus,
    pub failure_class: Option<String>,
    pub summary: String,
    pub evidence: Value,
}

impl VerificationResult {
    pub fn passed(summary: impl Into<String>) -> Self {
        let summary = summary.into();
        Self {
            status: VerificationStatus::Passed,
            failure_class: None,
            evidence: json!({ "verification_summary": summary }),
            summary,
        }
    }

    pub fn failed(failure_class: impl Into<String>, summary: impl Into<String>) -> Self {
        Self {
            status: VerificationStatus::Failed,
            failure_class: Some(failure_class.into()),
            summary: summary.into(),
            evidence: json!({}),
        }
    }

    pub fn not_run(summary: impl Into<String>) -> Self {
        Self {
            status: VerificationStatus::NotRun,
            failure_class: None,
            summary: summary.into(),
            evidence: json!({}),
        }
    }

    pub fn with_evidence(mut self, evidence: Value) -> Self {
        self.evidence = evidence;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewerStatus {
    Approved,
    ChangesRequested,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewerResult {
    pub status: ReviewerStatus,
    pub findings: Vec<String>,
    #[serde(default)]
    pub finding_details: Vec<ReviewerFinding>,
    pub summary: String,
    pub criterion_results: BTreeMap<String, bool>,
    pub evidence_results: BTreeMap<String, bool>,
    #[serde(default)]
    pub criterion_evidence_refs: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub evidence_evidence_refs: BTreeMap<String, Vec<String>>,
}

impl ReviewerResult {
    pub fn approved(summary: impl Into<String>) -> Self {
        Self {
            status: ReviewerStatus::Approved,
            findings: Vec::new(),
            finding_details: Vec::new(),
            summary: summary.into(),
            criterion_results: BTreeMap::new(),
            evidence_results: BTreeMap::new(),
            criterion_evidence_refs: BTreeMap::new(),
            evidence_evidence_refs: BTreeMap::new(),
        }
    }

    pub fn changes_requested(findings: Vec<impl Into<String>>) -> Self {
        let findings = findings.into_iter().map(Into::into).collect::<Vec<_>>();
        Self {
            status: ReviewerStatus::ChangesRequested,
            summary: findings.join("; "),
            findings,
            finding_details: Vec::new(),
            criterion_results: BTreeMap::new(),
            evidence_results: BTreeMap::new(),
            criterion_evidence_refs: BTreeMap::new(),
            evidence_evidence_refs: BTreeMap::new(),
        }
    }

    pub fn blocked(summary: impl Into<String>) -> Self {
        Self {
            status: ReviewerStatus::Blocked,
            findings: Vec::new(),
            finding_details: Vec::new(),
            summary: summary.into(),
            criterion_results: BTreeMap::new(),
            evidence_results: BTreeMap::new(),
            criterion_evidence_refs: BTreeMap::new(),
            evidence_evidence_refs: BTreeMap::new(),
        }
    }

    pub fn record_criterion(mut self, criterion: impl Into<String>, satisfied: bool) -> Self {
        self.criterion_results.insert(criterion.into(), satisfied);
        self
    }

    pub fn record_evidence(mut self, evidence: impl Into<String>, satisfied: bool) -> Self {
        self.evidence_results.insert(evidence.into(), satisfied);
        self
    }
}

pub trait VerificationRunner: Send {
    fn verify(
        &mut self,
        context: &VerificationContext,
        result: &IterationResult,
    ) -> Result<VerificationResult, ReviewError>;

    fn cancel(&self, _run_id: &RunId) -> Result<(), ReviewError> {
        Ok(())
    }
}

pub trait ChangeReviewer: Send {
    fn review(
        &mut self,
        context: &ReviewContext,
        result: &IterationResult,
        verification: &VerificationResult,
    ) -> Result<ReviewerResult, ReviewError>;

    fn review_streaming(
        &mut self,
        context: &ReviewContext,
        result: &IterationResult,
        verification: &VerificationResult,
        _event_sink: Arc<dyn AgentEventSink>,
    ) -> Result<ReviewerResult, ReviewError> {
        self.review(context, result, verification)
    }

    fn cancel(&self, _run_id: &RunId) -> Result<(), ReviewError> {
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ReviewError {
    #[error("scripted verification or review result is exhausted")]
    ScriptExhausted,
    #[error("verification or review runtime failed: {0}")]
    Runtime(String),
}
