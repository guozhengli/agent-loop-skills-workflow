use crate::ai_dev_fs::file_transaction::install_temp;
use crate::orchestration::reviewer::{
    ChangeReviewer, ReviewError, ReviewerResult, VerificationResult, VerificationRunner,
};

use super::adapter::{
    ActionRequest, AgentAdapter, AgentAdapterError, AgentProposal, IterationResult,
};
use super::task_context::{IterationContext, ReviewContext, VerificationContext};

#[derive(Debug, Clone)]
pub struct FakeIteration {
    proposal: AgentProposal,
    result: IterationResult,
}

impl FakeIteration {
    pub fn new(proposal: AgentProposal, result: IterationResult) -> Self {
        Self { proposal, result }
    }
}

pub struct ScriptedFakeAdapter {
    script: Vec<FakeIteration>,
    pending_result: Option<IterationResult>,
    execution_count: usize,
}

impl ScriptedFakeAdapter {
    pub fn new(script: Vec<FakeIteration>) -> Self {
        Self {
            script,
            pending_result: None,
            execution_count: 0,
        }
    }

    pub fn execution_count(&self) -> usize {
        self.execution_count
    }
}

impl AgentAdapter for ScriptedFakeAdapter {
    fn kind(&self) -> &str {
        "fake"
    }

    fn propose(&mut self, _context: &IterationContext) -> Result<AgentProposal, AgentAdapterError> {
        let iteration = self
            .script
            .get((_context.sequence - 1) as usize)
            .cloned()
            .ok_or(AgentAdapterError::ScriptExhausted)?;
        self.pending_result = Some(iteration.result);
        Ok(iteration.proposal)
    }

    fn execute(
        &mut self,
        context: &IterationContext,
        _proposal: &AgentProposal,
        _authorized_actions: &[ActionRequest],
    ) -> Result<IterationResult, AgentAdapterError> {
        self.execution_count += 1;
        let result = self
            .pending_result
            .take()
            .ok_or(AgentAdapterError::MissingPendingProposal)?;
        for changed_file in &result.changed_files {
            let path = context.project_root.join(changed_file);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|error| AgentAdapterError::Runtime(error.to_string()))?;
            }
            std::fs::write(
                path,
                format!(
                    "scripted fake adapter state {} for iteration {}\n",
                    result.observed_state_hash, context.sequence
                ),
            )
            .map_err(|error| AgentAdapterError::Runtime(error.to_string()))?;
        }
        Ok(result)
    }
}

pub struct ScriptedVerificationRunner {
    results: Vec<VerificationResult>,
}

impl ScriptedVerificationRunner {
    pub fn new(results: Vec<VerificationResult>) -> Self {
        Self { results }
    }
}

impl VerificationRunner for ScriptedVerificationRunner {
    fn verify(
        &mut self,
        context: &VerificationContext,
        _result: &IterationResult,
    ) -> Result<VerificationResult, ReviewError> {
        let result = self
            .results
            .get((context.iteration.sequence - 1) as usize)
            .cloned()
            .ok_or(ReviewError::ScriptExhausted)?;
        if result.status == crate::orchestration::reviewer::VerificationStatus::Passed {
            let directory = context
                .iteration
                .project_root
                .join(".ai-dev/evidence")
                .join(context.iteration.task_id.as_str())
                .join(context.iteration.run_id.as_str());
            for (name, title) in [
                ("evidence.md", "Verification Evidence"),
                ("test-output.md", "Verification Command Output"),
                ("browser-check.md", "Browser Verification"),
            ] {
                let path = directory.join(name);
                if !path.exists() {
                    install_temp(
                        &context.iteration.project_root,
                        &path,
                        format!("# {title}\n\n{}\n", result.summary).as_bytes(),
                    )
                    .map_err(|error| ReviewError::Runtime(error.to_string()))?;
                }
            }
        }
        Ok(result)
    }
}

pub struct ScriptedReviewer {
    results: Vec<ReviewerResult>,
    reviewed_source_file_counts: Vec<usize>,
    reviewed_prior_findings: Vec<Vec<crate::domain::acceptance::ReviewerFinding>>,
}

impl ScriptedReviewer {
    pub fn new(results: Vec<ReviewerResult>) -> Self {
        Self {
            results,
            reviewed_source_file_counts: Vec::new(),
            reviewed_prior_findings: Vec::new(),
        }
    }

    pub fn reviewed_source_file_counts(&self) -> &[usize] {
        &self.reviewed_source_file_counts
    }

    pub fn reviewed_prior_findings(&self) -> &[Vec<crate::domain::acceptance::ReviewerFinding>] {
        &self.reviewed_prior_findings
    }
}

impl ChangeReviewer for ScriptedReviewer {
    fn review(
        &mut self,
        context: &ReviewContext,
        iteration_result: &IterationResult,
        _verification: &VerificationResult,
    ) -> Result<ReviewerResult, ReviewError> {
        self.reviewed_source_file_counts
            .push(context.source_of_truth.len());
        self.reviewed_prior_findings
            .push(context.prior_unresolved_findings.clone());
        let mut result = self
            .results
            .get((context.iteration.sequence - 1) as usize)
            .cloned()
            .ok_or(ReviewError::ScriptExhausted)?;
        if result.status == crate::orchestration::reviewer::ReviewerStatus::Approved {
            if result.criterion_results.is_empty() {
                result.criterion_results = context
                    .iteration
                    .contract
                    .success_criteria
                    .iter()
                    .cloned()
                    .map(|criterion| (criterion, true))
                    .collect();
            }
            if result.evidence_results.is_empty() {
                result.evidence_results = context
                    .iteration
                    .contract
                    .evidence_required
                    .iter()
                    .cloned()
                    .map(|evidence| (evidence, true))
                    .collect();
            }
            let evidence_ref = iteration_result
                .changed_files
                .first()
                .cloned()
                .unwrap_or_default();
            if result.criterion_evidence_refs.is_empty() && !evidence_ref.is_empty() {
                result.criterion_evidence_refs = context
                    .iteration
                    .contract
                    .success_criteria
                    .iter()
                    .cloned()
                    .map(|criterion| (criterion, vec![evidence_ref.clone()]))
                    .collect();
            }
            if result.evidence_evidence_refs.is_empty() && !evidence_ref.is_empty() {
                result.evidence_evidence_refs = context
                    .iteration
                    .contract
                    .evidence_required
                    .iter()
                    .cloned()
                    .map(|evidence| (evidence, vec![evidence_ref.clone()]))
                    .collect();
            }
        }
        Ok(result)
    }
}
