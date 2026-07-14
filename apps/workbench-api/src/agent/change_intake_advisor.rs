use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use super::events::AgentEvent;
use super::task_context::SourceOfTruthDocument;
use crate::domain::change_intake::{
    ChangeImpact, ChangeImpactAssessment, ChangeIntakeParseError, ChangeRoute,
    ContractScopeBlueprint, CurrentDemandChangeRouteBlueprint, DeferredRouteBlueprint,
    DiscoveryDomainPlanEntry, DiscoveryDomainPlanMode, DiscoveryDomainPlanSet,
    ImplementationCorrectionBlueprint, ImplementationCorrectionRouteBlueprint,
    ReplacementStoryBlueprint, ReplacementTaskBlueprint, RouteBlueprints,
};
use crate::domain::loop_contract::TaskLoopContractTerms;
use crate::domain::policy::PolicyReference;

const MAX_CONTROL_PACKET_BYTES: usize = 256 * 1024;

pub trait ChangeIntakeAdvisor: Send + Sync {
    fn analyze(
        &self,
        input: ChangeIntakeAdvisorInput,
    ) -> Result<ChangeIntakeAdvisorOutput, ChangeIntakeAdvisorError>;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeIntakeAdvisorInput {
    pub session_id: String,
    pub context_hash: String,
    pub policy: PolicyReference,
    pub source_of_truth: Vec<SourceOfTruthDocument>,
    pub task: ChangeIntakeAdvisorTask,
    pub loop_contract: TaskLoopContractTerms,
    pub acceptance_change_request: ChangeRequestContext,
    pub change_summary: String,
    pub reviewer_summary: String,
    pub evidence_summaries: Vec<String>,
    pub clarification: ChangeIntakeClarification,
}

impl ChangeIntakeAdvisorInput {
    pub fn sanitized_control_packet(&self) -> Result<Vec<u8>, ChangeIntakeAdvisorError> {
        if self.session_id.trim().is_empty()
            || !valid_sha256(&self.context_hash)
            || self.policy.policy_id != "system.change-intake"
            || self.policy.version != "1.0.0"
            || !valid_sha256(&self.policy.content_hash)
        {
            return Err(ChangeIntakeAdvisorError::InvalidInput(
                "advisor control packet has an invalid immutable binding".to_string(),
            ));
        }
        if self.source_of_truth.is_empty() {
            return Err(ChangeIntakeAdvisorError::InvalidInput(
                "advisor control packet requires Source of Truth documents".to_string(),
            ));
        }
        for document in &self.source_of_truth {
            validate_document_name(&document.name)?;
        }
        if self.task.task_id.trim().is_empty()
            || self.task.title.trim().is_empty()
            || self.task.body.trim().is_empty()
            || self.task.source_snapshot_id.trim().is_empty()
            || !valid_sha256(&self.task.source_snapshot_hash)
            || !valid_sha256(&self.task.task_context_hash)
            || self
                .acceptance_change_request
                .acceptance_id
                .trim()
                .is_empty()
            || self.acceptance_change_request.reason.trim().is_empty()
            || self.change_summary.trim().is_empty()
            || self.reviewer_summary.trim().is_empty()
            || self.evidence_summaries.is_empty()
            || self
                .evidence_summaries
                .iter()
                .any(|summary| summary.trim().is_empty())
        {
            return Err(ChangeIntakeAdvisorError::InvalidInput(
                "advisor control packet has an incomplete task, acceptance, or evidence binding"
                    .to_string(),
            ));
        }
        self.clarification.validate()?;

        let packet = AgentEvent::new(
            "change_intake_control_packet",
            serde_json::to_value(self)
                .map_err(|error| ChangeIntakeAdvisorError::Serialization(error.to_string()))?,
        )
        .payload;
        let bytes = serde_json::to_vec_pretty(&packet)
            .map_err(|error| ChangeIntakeAdvisorError::Serialization(error.to_string()))?;
        if bytes.len() > MAX_CONTROL_PACKET_BYTES {
            return Err(ChangeIntakeAdvisorError::InvalidInput(
                "advisor control packet exceeded the configured input limit".to_string(),
            ));
        }
        Ok(bytes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeIntakeAdvisorTask {
    pub task_id: String,
    pub title: String,
    pub body: String,
    pub source_snapshot_id: String,
    pub source_snapshot_hash: String,
    pub task_context_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeRequestContext {
    pub acceptance_id: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeIntakeClarification {
    pub change_reason: String,
    pub needed_timing: String,
    pub expected_scope: String,
    pub expected_outcome: String,
    pub success_criteria: String,
    pub preserved_items: String,
}

impl ChangeIntakeClarification {
    fn validate(&self) -> Result<(), ChangeIntakeAdvisorError> {
        for (field, value) in [
            ("change_reason", &self.change_reason),
            ("needed_timing", &self.needed_timing),
            ("expected_scope", &self.expected_scope),
            ("expected_outcome", &self.expected_outcome),
            ("success_criteria", &self.success_criteria),
            ("preserved_items", &self.preserved_items),
        ] {
            if value.trim().is_empty() {
                return Err(ChangeIntakeAdvisorError::InvalidInput(format!(
                    "advisor clarification field is empty: {field}"
                )));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeIntakeAdvisorOutput {
    pub context_hash: String,
    pub summary: String,
    pub recommended_route: ChangeRoute,
    pub rationale: String,
    pub impact: ChangeImpact,
    pub preserved_items: Vec<String>,
    pub changed_items: Vec<String>,
    pub route_blueprints: RouteBlueprints,
    pub missing_questions: Vec<String>,
}

impl ChangeIntakeAdvisorOutput {
    pub fn validate_for(
        &self,
        input: &ChangeIntakeAdvisorInput,
    ) -> Result<(), ChangeIntakeAdvisorError> {
        if self.context_hash != input.context_hash {
            return Err(ChangeIntakeAdvisorError::InvalidOutput(
                "advisor context hash does not match the current Change Intake context hash"
                    .to_string(),
            ));
        }
        require_chinese("summary", &self.summary)?;
        require_chinese("rationale", &self.rationale)?;
        validate_impact(&self.impact)?;
        require_chinese_list("preserved_items", &self.preserved_items, true)?;
        require_chinese_list("changed_items", &self.changed_items, true)?;
        require_chinese_list("missing_questions", &self.missing_questions, false)?;
        validate_route_blueprints(&self.route_blueprints)?;
        if !recommended_route_available(&self.route_blueprints, self.recommended_route) {
            return Err(ChangeIntakeAdvisorError::InvalidOutput(
                "advisor recommended a route that is unavailable".to_string(),
            ));
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct ScriptedChangeIntakeAdvisor {
    outputs: Arc<Mutex<Vec<ChangeIntakeAdvisorOutput>>>,
    repeat_last: bool,
}

impl ScriptedChangeIntakeAdvisor {
    pub fn new(outputs: Vec<ChangeIntakeAdvisorOutput>) -> Self {
        Self {
            outputs: Arc::new(Mutex::new(outputs)),
            repeat_last: false,
        }
    }

    pub fn fixed(output: ChangeIntakeAdvisorOutput) -> Self {
        Self {
            outputs: Arc::new(Mutex::new(vec![output])),
            repeat_last: true,
        }
    }
}

impl ChangeIntakeAdvisor for ScriptedChangeIntakeAdvisor {
    fn analyze(
        &self,
        input: ChangeIntakeAdvisorInput,
    ) -> Result<ChangeIntakeAdvisorOutput, ChangeIntakeAdvisorError> {
        let mut outputs = self
            .outputs
            .lock()
            .map_err(|_| ChangeIntakeAdvisorError::Runtime("script lock poisoned".to_string()))?;
        let output = if self.repeat_last {
            outputs.last().cloned()
        } else if outputs.is_empty() {
            None
        } else {
            Some(outputs.remove(0))
        }
        .ok_or(ChangeIntakeAdvisorError::ScriptExhausted)?;
        output.validate_for(&input)?;
        Ok(output)
    }
}

fn validate_impact(impact: &ChangeImpact) -> Result<(), ChangeIntakeAdvisorError> {
    for (field, assessment) in [
        ("requirements", &impact.requirements),
        ("architecture", &impact.architecture),
        ("ui", &impact.ui),
        ("testing", &impact.testing),
        ("permissions", &impact.permissions),
        ("decision_boundary", &impact.decision_boundary),
    ] {
        validate_assessment(field, assessment)?;
    }
    Ok(())
}

fn validate_assessment(
    field: &str,
    assessment: &ChangeImpactAssessment,
) -> Result<(), ChangeIntakeAdvisorError> {
    require_chinese(&format!("impact.{field}.reason"), &assessment.reason)
}

fn validate_route_blueprints(routes: &RouteBlueprints) -> Result<(), ChangeIntakeAdvisorError> {
    validate_implementation_route(&routes.implementation_correction)?;
    validate_current_demand_route(&routes.current_demand_change)?;
    validate_deferred_route("backlog", &routes.backlog)?;
    validate_deferred_route("new_demand", &routes.new_demand)?;
    Ok(())
}

fn validate_implementation_route(
    route: &ImplementationCorrectionRouteBlueprint,
) -> Result<(), ChangeIntakeAdvisorError> {
    match (route.available, &route.unavailable_reason, &route.blueprint) {
        (true, None, Some(blueprint)) => validate_correction_blueprint(blueprint),
        (false, Some(reason), None) => require_chinese(
            "route_blueprints.implementation_correction.unavailable_reason",
            reason,
        ),
        _ => Err(ChangeIntakeAdvisorError::InvalidOutput(
            "implementation correction route availability and blueprint are inconsistent"
                .to_string(),
        )),
    }
}

fn validate_current_demand_route(
    route: &CurrentDemandChangeRouteBlueprint,
) -> Result<(), ChangeIntakeAdvisorError> {
    match (
        route.available,
        &route.unavailable_reason,
        &route.domain_plan,
    ) {
        (true, None, Some(plan)) => validate_domain_plan(plan),
        (false, Some(reason), None) => require_chinese(
            "route_blueprints.current_demand_change.unavailable_reason",
            reason,
        ),
        _ => Err(ChangeIntakeAdvisorError::InvalidOutput(
            "current demand route availability and domain plan are inconsistent".to_string(),
        )),
    }
}

fn validate_deferred_route(
    name: &str,
    route: &DeferredRouteBlueprint,
) -> Result<(), ChangeIntakeAdvisorError> {
    match (
        route.available,
        &route.unavailable_reason,
        &route.draft_demand,
        &route.requires_correction_blueprint,
    ) {
        (true, None, Some(draft), Some(correction)) => {
            require_chinese(
                &format!("route_blueprints.{name}.draft_demand.title"),
                &draft.title,
            )?;
            require_chinese(
                &format!("route_blueprints.{name}.draft_demand.raw_text"),
                &draft.raw_text,
            )?;
            validate_correction_blueprint(correction)
        }
        (false, Some(reason), None, None) => require_chinese(
            &format!("route_blueprints.{name}.unavailable_reason"),
            reason,
        ),
        _ => Err(ChangeIntakeAdvisorError::InvalidOutput(format!(
            "{name} route availability and blueprint are inconsistent"
        ))),
    }
}

fn recommended_route_available(routes: &RouteBlueprints, route: ChangeRoute) -> bool {
    match route {
        ChangeRoute::ImplementationCorrection => routes.implementation_correction.available,
        ChangeRoute::CurrentDemandChange => routes.current_demand_change.available,
        ChangeRoute::Backlog => routes.backlog.available,
        ChangeRoute::NewDemand => routes.new_demand.available,
    }
}

fn validate_correction_blueprint(
    blueprint: &ImplementationCorrectionBlueprint,
) -> Result<(), ChangeIntakeAdvisorError> {
    validate_story(&blueprint.replacement_story)?;
    validate_task(&blueprint.replacement_task)?;
    validate_scope(&blueprint.contract_scope)
}

fn validate_story(story: &ReplacementStoryBlueprint) -> Result<(), ChangeIntakeAdvisorError> {
    require_chinese("replacement_story.title", &story.title)?;
    require_chinese("replacement_story.body", &story.body)?;
    require_chinese_list(
        "replacement_story.acceptance_criteria",
        &story.acceptance_criteria,
        true,
    )
}

fn validate_task(task: &ReplacementTaskBlueprint) -> Result<(), ChangeIntakeAdvisorError> {
    require_chinese("replacement_task.title", &task.title)?;
    require_chinese("replacement_task.body", &task.body)?;
    require_chinese("replacement_task.goal", &task.goal)?;
    require_non_empty_list(
        "replacement_task.verification_commands",
        &task.verification_commands,
    )
}

fn validate_scope(scope: &ContractScopeBlueprint) -> Result<(), ChangeIntakeAdvisorError> {
    require_chinese_list(
        "contract_scope.allowed_actions",
        &scope.allowed_actions,
        true,
    )?;
    require_chinese_list(
        "contract_scope.forbidden_actions",
        &scope.forbidden_actions,
        true,
    )?;
    require_chinese_list(
        "contract_scope.human_decision_points",
        &scope.human_decision_points,
        true,
    )
}

fn validate_domain_plan(plan: &DiscoveryDomainPlanSet) -> Result<(), ChangeIntakeAdvisorError> {
    for (field, entry) in [
        ("product_intent", &plan.product_intent),
        ("scope", &plan.scope),
        ("user_flows", &plan.user_flows),
        ("functional_requirements", &plan.functional_requirements),
        ("architecture", &plan.architecture),
        ("ui_ux", &plan.ui_ux),
        ("testing", &plan.testing),
        ("security_permissions", &plan.security_permissions),
        ("execution_boundary", &plan.execution_boundary),
        ("delivery_plan", &plan.delivery_plan),
        ("risks_assumptions", &plan.risks_assumptions),
    ] {
        validate_domain_entry(field, entry)?;
    }
    Ok(())
}

fn validate_domain_entry(
    field: &str,
    entry: &DiscoveryDomainPlanEntry,
) -> Result<(), ChangeIntakeAdvisorError> {
    match entry.mode {
        DiscoveryDomainPlanMode::Inherit => match (&entry.inherit_reason, &entry.draft_delta) {
            (Some(reason), None) => require_chinese(
                &format!("current_demand_change.domain_plan.{field}.inherit_reason"),
                reason,
            ),
            _ => Err(ChangeIntakeAdvisorError::InvalidOutput(format!(
                "inherited discovery domain has an invalid reason/delta pair: {field}"
            ))),
        },
        DiscoveryDomainPlanMode::Reopen => match (&entry.inherit_reason, &entry.draft_delta) {
            (None, Some(delta)) => require_chinese(
                &format!("current_demand_change.domain_plan.{field}.draft_delta"),
                delta,
            ),
            _ => Err(ChangeIntakeAdvisorError::InvalidOutput(format!(
                "reopened discovery domain has an invalid reason/delta pair: {field}"
            ))),
        },
    }
}

fn require_chinese(field: &str, value: &str) -> Result<(), ChangeIntakeAdvisorError> {
    if value.trim().is_empty() || !contains_chinese(value) {
        return Err(ChangeIntakeAdvisorError::InvalidOutput(format!(
            "user-facing advisor field must contain non-empty Chinese text: {field}"
        )));
    }
    Ok(())
}

fn require_chinese_list(
    field: &str,
    values: &[String],
    required: bool,
) -> Result<(), ChangeIntakeAdvisorError> {
    if required && values.is_empty() {
        return Err(ChangeIntakeAdvisorError::InvalidOutput(format!(
            "user-facing advisor list is empty: {field}"
        )));
    }
    for value in values {
        require_chinese(field, value)?;
    }
    Ok(())
}

fn require_non_empty_list(field: &str, values: &[String]) -> Result<(), ChangeIntakeAdvisorError> {
    if values.is_empty() || values.iter().any(|value| value.trim().is_empty()) {
        return Err(ChangeIntakeAdvisorError::InvalidOutput(format!(
            "advisor list contains an empty value: {field}"
        )));
    }
    Ok(())
}

fn contains_chinese(value: &str) -> bool {
    value.chars().any(|character| {
        matches!(
            character as u32,
            0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff
        )
    })
}

fn valid_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn validate_document_name(name: &str) -> Result<(), ChangeIntakeAdvisorError> {
    let lower = name.to_ascii_lowercase();
    let sensitive = lower == ".env"
        || lower.starts_with(".env.")
        || matches!(
            lower.as_str(),
            ".npmrc"
                | ".netrc"
                | "id_rsa"
                | "id_ed25519"
                | "credentials.json"
                | "secrets.json"
                | "token"
        )
        || lower.ends_with(".pem")
        || lower.ends_with(".key");
    if name.trim().is_empty()
        || name.starts_with('/')
        || name.contains("..")
        || name.contains('\\')
        || sensitive
    {
        return Err(ChangeIntakeAdvisorError::InvalidInput(format!(
            "advisor rejected a sensitive or unsafe document name: {name}"
        )));
    }
    Ok(())
}

#[derive(Debug, thiserror::Error)]
pub enum ChangeIntakeAdvisorError {
    #[error("change intake advisor script is exhausted")]
    ScriptExhausted,
    #[error("invalid change intake advisor input: {0}")]
    InvalidInput(String),
    #[error("invalid change intake advisor output: {0}")]
    InvalidOutput(String),
    #[error("change intake advisor policy violation: {0}")]
    PolicyViolation(String),
    #[error("change intake advisor serialization failed: {0}")]
    Serialization(String),
    #[error("change intake advisor runtime failed: {0}")]
    Runtime(String),
}

impl From<std::io::Error> for ChangeIntakeAdvisorError {
    fn from(error: std::io::Error) -> Self {
        Self::Runtime(error.to_string())
    }
}

impl From<ChangeIntakeParseError> for ChangeIntakeAdvisorError {
    fn from(error: ChangeIntakeParseError) -> Self {
        Self::InvalidOutput(error.to_string())
    }
}
