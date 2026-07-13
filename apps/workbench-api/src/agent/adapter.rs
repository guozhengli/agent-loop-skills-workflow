use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;

use super::events::AgentEvent;
use super::task_context::IterationContext;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionClass {
    ReadProjectFiles,
    ModifyProjectFiles,
    RunVerification,
    RepairVerificationFailure,
    InstallDependency,
    AccessNetwork,
    ReadSecrets,
    ChangeSourceOfTruth,
    ChangeLoopContract,
    ChangeArchitecture,
    ChangeScope,
    Deploy,
    DestructiveOperation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionRequest {
    pub class: ActionClass,
    pub target: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionClass {
    Autonomous,
    Delegated,
    ApprovalRequired,
    Forbidden,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaterialAgentDecision {
    pub decision_class: DecisionClass,
    pub category: String,
    pub decision: String,
    pub rationale: String,
    pub authority_source: String,
}

impl MaterialAgentDecision {
    pub fn new(
        decision_class: DecisionClass,
        category: impl Into<String>,
        decision: impl Into<String>,
        rationale: impl Into<String>,
        authority_source: impl Into<String>,
    ) -> Self {
        Self {
            decision_class,
            category: category.into(),
            decision: decision.into(),
            rationale: rationale.into(),
            authority_source: authority_source.into(),
        }
    }
}

impl ActionRequest {
    pub fn new(class: ActionClass, target: impl Into<String>) -> Self {
        Self {
            class,
            target: target.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentProposal {
    pub goal: String,
    pub current_understanding: Value,
    pub planned_steps: Vec<String>,
    pub expected_files: Vec<String>,
    pub requested_actions: Vec<ActionRequest>,
    pub verification_intent: Value,
    pub known_uncertainty: Value,
    pub contract_clauses: Vec<String>,
    pub material_decisions: Vec<MaterialAgentDecision>,
    #[serde(default, skip_serializing)]
    pub runtime_events: Vec<AgentEvent>,
}

impl AgentProposal {
    pub fn new(goal: impl Into<String>, requested_actions: Vec<ActionRequest>) -> Self {
        Self {
            goal: goal.into(),
            current_understanding: json!({}),
            planned_steps: Vec::new(),
            expected_files: Vec::new(),
            requested_actions,
            verification_intent: json!({}),
            known_uncertainty: json!({}),
            contract_clauses: Vec::new(),
            material_decisions: Vec::new(),
            runtime_events: Vec::new(),
        }
    }

    pub fn with_material_decision(mut self, decision: MaterialAgentDecision) -> Self {
        self.material_decisions.push(decision);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IterationResultStatus {
    Changed,
    NoChange,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IterationResult {
    pub status: IterationResultStatus,
    pub observed_state_hash: String,
    pub changed_files: Vec<String>,
    pub summary: String,
    pub change_summary: String,
    pub completion_recommended: bool,
    pub output_bytes: i64,
    pub agent_turns: i64,
    pub wall_clock_seconds: i64,
    pub max_command_seconds: i64,
    pub events: Vec<AgentEvent>,
    pub metadata: Value,
}

impl IterationResult {
    pub fn changed(
        observed_state_hash: impl Into<String>,
        changed_files: Vec<impl Into<String>>,
    ) -> Self {
        Self {
            status: IterationResultStatus::Changed,
            observed_state_hash: observed_state_hash.into(),
            changed_files: changed_files.into_iter().map(Into::into).collect(),
            summary: String::new(),
            change_summary: String::new(),
            completion_recommended: false,
            output_bytes: 0,
            agent_turns: 1,
            wall_clock_seconds: 0,
            max_command_seconds: 0,
            events: Vec::new(),
            metadata: json!({}),
        }
    }

    pub fn no_change(observed_state_hash: impl Into<String>) -> Self {
        Self {
            status: IterationResultStatus::NoChange,
            observed_state_hash: observed_state_hash.into(),
            changed_files: Vec::new(),
            summary: String::new(),
            change_summary: String::new(),
            completion_recommended: false,
            output_bytes: 0,
            agent_turns: 1,
            wall_clock_seconds: 0,
            max_command_seconds: 0,
            events: Vec::new(),
            metadata: json!({}),
        }
    }

    pub fn with_summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = summary.into();
        self
    }

    pub fn recommending_completion(mut self) -> Self {
        self.completion_recommended = true;
        self
    }

    pub fn with_change_summary(mut self, summary: impl Into<String>) -> Self {
        self.change_summary = summary.into();
        self
    }

    pub fn with_usage(
        mut self,
        output_bytes: i64,
        agent_turns: i64,
        wall_clock_seconds: i64,
        max_command_seconds: i64,
    ) -> Self {
        self.output_bytes = output_bytes;
        self.agent_turns = agent_turns;
        self.wall_clock_seconds = wall_clock_seconds;
        self.max_command_seconds = max_command_seconds;
        self
    }
}

pub trait AgentAdapter: Send {
    fn kind(&self) -> &str;

    fn check_available(&self) -> Result<AdapterAvailability, AgentAdapterError> {
        Ok(AdapterAvailability::available(
            self.kind(),
            None,
            AdapterCapabilities::default(),
        ))
    }

    fn propose(&mut self, context: &IterationContext) -> Result<AgentProposal, AgentAdapterError>;

    fn propose_streaming(
        &mut self,
        context: &IterationContext,
        event_sink: Arc<dyn AgentEventSink>,
    ) -> Result<AgentProposal, AgentAdapterError> {
        let proposal = self.propose(context)?;
        for event in &proposal.runtime_events {
            event_sink.emit(event.clone())?;
        }
        Ok(proposal)
    }

    fn execute(
        &mut self,
        context: &IterationContext,
        proposal: &AgentProposal,
        authorized_actions: &[ActionRequest],
    ) -> Result<IterationResult, AgentAdapterError>;

    fn execute_streaming(
        &mut self,
        context: &IterationContext,
        proposal: &AgentProposal,
        authorized_actions: &[ActionRequest],
        event_sink: Arc<dyn AgentEventSink>,
    ) -> Result<IterationResult, AgentAdapterError> {
        let result = self.execute(context, proposal, authorized_actions)?;
        for event in &result.events {
            event_sink.emit(event.clone())?;
        }
        Ok(result)
    }

    fn cancel(
        &self,
        _run_id: &crate::domain::ids::RunId,
    ) -> Result<AdapterCancelStatus, AgentAdapterError> {
        Ok(AdapterCancelStatus::NotRunning)
    }
}

pub trait AgentEventSink: Send + Sync {
    fn emit(&self, event: AgentEvent) -> Result<(), AgentAdapterError>;
}

#[derive(Default)]
pub struct NoopAgentEventSink;

impl AgentEventSink for NoopAgentEventSink {
    fn emit(&self, _event: AgentEvent) -> Result<(), AgentAdapterError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterAvailabilityStatus {
    Available,
    Unavailable,
    Incompatible,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterCapabilities {
    pub structured_output: bool,
    pub json_events: bool,
    pub ephemeral_sessions: bool,
    pub read_only_planning: bool,
    pub workspace_write_execution: bool,
    pub process_group_cancellation: bool,
    pub orphan_reconciliation: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterAvailability {
    pub kind: String,
    pub status: AdapterAvailabilityStatus,
    pub version: Option<String>,
    pub capabilities: AdapterCapabilities,
    pub reason: Option<String>,
}

impl AdapterAvailability {
    pub fn available(
        kind: impl Into<String>,
        version: Option<String>,
        capabilities: AdapterCapabilities,
    ) -> Self {
        Self {
            kind: kind.into(),
            status: AdapterAvailabilityStatus::Available,
            version,
            capabilities,
            reason: None,
        }
    }

    pub fn unavailable(kind: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            status: AdapterAvailabilityStatus::Unavailable,
            version: None,
            capabilities: AdapterCapabilities::default(),
            reason: Some(reason.into()),
        }
    }

    pub fn incompatible(
        kind: impl Into<String>,
        version: Option<String>,
        capabilities: AdapterCapabilities,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            kind: kind.into(),
            status: AdapterAvailabilityStatus::Incompatible,
            version,
            capabilities,
            reason: Some(reason.into()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterCancelStatus {
    CancellationRequested,
    NotRunning,
}

#[derive(Debug, thiserror::Error)]
pub enum AgentAdapterError {
    #[error("agent adapter script is exhausted")]
    ScriptExhausted,
    #[error("agent adapter has no proposal awaiting execution")]
    MissingPendingProposal,
    #[error("agent adapter failed: {0}")]
    Runtime(String),
}
