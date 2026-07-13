use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::db::DbError;
use crate::domain::acceptance::ReviewerFinding;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletionArtifact {
    pub kind: String,
    pub path: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletionManifest {
    pub schema_version: u32,
    pub run_id: String,
    pub task_id: String,
    pub final_iteration_id: String,
    pub final_iteration_sequence: i64,
    pub source_snapshot_id: String,
    pub source_snapshot_hash: String,
    pub loop_contract_id: String,
    pub loop_contract_hash: String,
    pub task_context_hash: String,
    pub generated_at: String,
    pub evidence_ids: Vec<String>,
    pub artifacts: Vec<CompletionArtifact>,
}

#[derive(Debug, Clone)]
pub struct ReviewerProjection {
    pub status: String,
    pub summary: String,
    pub findings: Vec<String>,
    pub finding_details: Vec<ReviewerFinding>,
    pub criterion_results: BTreeMap<String, bool>,
    pub evidence_results: BTreeMap<String, bool>,
    pub criterion_evidence_refs: BTreeMap<String, Vec<String>>,
    pub evidence_evidence_refs: BTreeMap<String, Vec<String>>,
}

pub fn render_reviewer(projection: &ReviewerProjection) -> Result<Vec<u8>, DbError> {
    let mut output = String::from("# Independent Checker Review\n\n");
    output.push_str(&format!("- Status: {}\n", projection.status));
    output.push_str(&format!("- Summary: {}\n", projection.summary));
    output.push_str("\n## Findings\n");
    if projection.finding_details.is_empty() && projection.findings.is_empty() {
        output.push_str("\n- None\n");
    } else if !projection.finding_details.is_empty() {
        for finding in &projection.finding_details {
            output.push_str(&format!(
                "\n- [{:?}] {}: {}\n  - Evidence: {}\n",
                finding.severity,
                finding.criterion,
                finding.message,
                finding.evidence_refs.join(", ")
            ));
        }
    } else {
        for finding in &projection.findings {
            output.push_str(&format!("\n- {finding}\n"));
        }
    }
    output.push_str("\n## Success Criteria\n");
    render_coverage(
        &mut output,
        &projection.criterion_results,
        &projection.criterion_evidence_refs,
    );
    output.push_str("\n## Required Evidence\n");
    render_coverage(
        &mut output,
        &projection.evidence_results,
        &projection.evidence_evidence_refs,
    );
    Ok(output.into_bytes())
}

pub fn render_change_summary(summaries: &[(i64, String)]) -> Vec<u8> {
    let mut output = String::from("# Change Summary\n");
    for (sequence, summary) in summaries {
        output.push_str(&format!("\n## Iteration {sequence}\n\n{summary}\n"));
    }
    output.into_bytes()
}

pub fn render_file_changes(changes: &[(i64, Vec<String>)]) -> Vec<u8> {
    let mut output = String::from("# File Changes\n");
    for (sequence, files) in changes {
        output.push_str(&format!("\n## Iteration {sequence}\n"));
        for file in files {
            output.push_str(&format!("\n- `{file}`"));
        }
        output.push('\n');
    }
    output.into_bytes()
}

pub fn canonical_manifest_bytes(manifest: &CompletionManifest) -> Result<Vec<u8>, DbError> {
    let mut bytes = serde_json::to_vec_pretty(manifest)?;
    bytes.push(b'\n');
    Ok(bytes)
}

pub fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn render_coverage(
    output: &mut String,
    results: &BTreeMap<String, bool>,
    evidence_refs: &BTreeMap<String, Vec<String>>,
) {
    if results.is_empty() {
        output.push_str("\n- None\n");
        return;
    }
    for (name, satisfied) in results {
        let refs = evidence_refs.get(name).cloned().unwrap_or_default();
        output.push_str(&format!(
            "\n- [{}] {}\n  - Evidence: {}\n",
            if *satisfied { "x" } else { " " },
            name,
            refs.join(", ")
        ));
    }
}
