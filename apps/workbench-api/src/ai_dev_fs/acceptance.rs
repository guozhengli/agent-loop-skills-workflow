use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::domain::policy::PolicyPresentationReference;

#[derive(Debug, Clone, Serialize)]
pub struct AcceptanceProjection<'a> {
    pub acceptance_id: &'a str,
    pub project_id: &'a str,
    pub demand_id: &'a str,
    pub task_id: &'a str,
    pub run_id: &'a str,
    pub decision: &'a str,
    pub reason: Option<&'a str>,
    pub policy_id: &'a str,
    pub policy_version: &'a str,
    pub policy_hash: &'a str,
    pub acknowledgement_id: &'a str,
    pub presentation: Option<&'a PolicyPresentationReference>,
    pub presentation_acknowledgement_id: Option<&'a str>,
    pub source_snapshot_id: &'a str,
    pub source_snapshot_hash: &'a str,
    pub task_context_hash: &'a str,
    pub loop_contract_id: &'a str,
    pub loop_contract_hash: &'a str,
    pub evidence_manifest_hash: &'a str,
    pub change_summary_hash: &'a str,
    pub reviewer_result_hash: &'a str,
    pub knowledge_candidate_id: Option<&'a str>,
    pub created_at: &'a str,
}

pub fn render(projection: &AcceptanceProjection<'_>) -> Vec<u8> {
    let mut output = String::from("# Acceptance Decision\n\n");
    for (label, value) in [
        ("Acceptance id", projection.acceptance_id),
        ("Project id", projection.project_id),
        ("Demand id", projection.demand_id),
        ("Task id", projection.task_id),
        ("Run id", projection.run_id),
        ("Decision", projection.decision),
        ("Policy id", projection.policy_id),
        ("Policy version", projection.policy_version),
        ("Policy hash", projection.policy_hash),
        ("Acknowledgement id", projection.acknowledgement_id),
        ("Source snapshot id", projection.source_snapshot_id),
        ("Source snapshot hash", projection.source_snapshot_hash),
        ("Task context hash", projection.task_context_hash),
        ("Loop contract id", projection.loop_contract_id),
        ("Loop contract hash", projection.loop_contract_hash),
        ("Evidence manifest hash", projection.evidence_manifest_hash),
        ("Change summary hash", projection.change_summary_hash),
        ("Reviewer result hash", projection.reviewer_result_hash),
        ("Created at", projection.created_at),
    ] {
        output.push_str(&format!("- {label}: `{value}`\n"));
    }
    if let Some(presentation) = projection.presentation {
        output.push_str(&format!(
            "- Presentation locale: `{}`\n- Presentation version: `{}`\n- Presentation hash: `{}`\n",
            presentation.locale,
            presentation.presentation_version,
            presentation.presentation_hash
        ));
    }
    if let Some(acknowledgement_id) = projection.presentation_acknowledgement_id {
        output.push_str(&format!(
            "- Presentation acknowledgement id: `{acknowledgement_id}`\n"
        ));
    }
    if let Some(candidate_id) = projection.knowledge_candidate_id {
        output.push_str(&format!("- Knowledge candidate id: `{candidate_id}`\n"));
    }
    output.push_str("\n## Reason\n\n");
    output.push_str(
        projection
            .reason
            .unwrap_or("No change-request reason was required."),
    );
    output.push('\n');
    if projection.decision == "change_requested" {
        output.push_str(
            "\n## Next Required Control-Plane Step\n\nReturn this demand to Change Intake. Preserve the passed run and evidence; do not start another run or supersede the confirmed Loop Contract automatically.\n",
        );
    }
    output.into_bytes()
}

pub fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
