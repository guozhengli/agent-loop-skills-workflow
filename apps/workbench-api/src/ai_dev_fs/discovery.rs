use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::ai_dev_fs::layout::{AiDevLayout, DEMAND_DISCOVERY_FILES, SOURCE_OF_TRUTH_FILES};
use crate::ai_dev_fs::markdown::write_markdown_if_missing;
use crate::ai_dev_fs::path_security::{read_file_within_root, PathAccessError};
use crate::ai_dev_fs::sync::initialize_demand_source_of_truth_draft;
use crate::domain::demand::Demand;
use crate::domain::discovery::{
    DiscoveryDecisionRecord, DiscoveryDomainState, DiscoveryInteraction,
    DiscoveryReadinessGateState, DiscoverySession, REQUIRED_DISCOVERY_DOMAINS,
};
use crate::domain::policy::PolicyReference;

pub fn initialize_discovery_artifacts(
    project_root: &Path,
    demand: &Demand,
    session: &DiscoverySession,
    policy: &PolicyReference,
) -> std::io::Result<()> {
    let layout = AiDevLayout::new(project_root);
    let demand_dir = layout.demand_dir(demand.id.as_str());
    let templates = [
        (
            "policy-reference.md",
            format!(
                "# Policy Reference\n\n## Policy\n\n- Id: `{}`\n- Version: `{}`\n- Content hash: `{}`\n\n## Acknowledgement\n\n- Id: `{}`\n\n## Session\n\n- Id: `{}`\n",
                policy.policy_id,
                policy.version,
                policy.content_hash,
                session.acknowledgement_id,
                session.id
            ),
        ),
        (
            "demand.md",
            format!(
                "# Demand\n\n## Raw Demand\n\n{}\n\n## Normalized Intent\n\nTBD\n\n## Scope\n\nTBD\n\n## Non-Goals\n\nTBD\n\n## Status\n\nDiscovering\n",
                demand.raw_text
            ),
        ),
        (
            "discovery.md",
            "# Discovery\n\n## Interaction Log\n\nNo interactions recorded.\n".to_string(),
        ),
        (
            "assumptions.md",
            "# Assumptions\n\n## Assumption Register\n\nNo assumptions recorded.\n".to_string(),
        ),
        (
            "decisions.md",
            "# Decisions\n\n## Decision Log\n\nNo decisions recorded.\n".to_string(),
        ),
        (
            "readiness.md",
            format!(
                "# Readiness\n\n## Domain Matrix\n\n{}\n\n## Blockers\n\nNo blockers recorded.\n",
                REQUIRED_DISCOVERY_DOMAINS
                    .iter()
                    .map(|domain| format!("- [ ] `{}`: unresolved", domain.as_str()))
                    .collect::<Vec<_>>()
                    .join("\n")
            ),
        ),
    ];

    for (file_name, contents) in templates {
        write_markdown_if_missing(&demand_dir.join(file_name), &contents)?;
    }
    initialize_demand_source_of_truth_draft(project_root, &demand.id)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactValidation {
    pub valid: bool,
    pub checked_files: usize,
    pub issues: Vec<ArtifactIssue>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactIssue {
    pub path: PathBuf,
    pub missing_sections: Vec<String>,
}

pub fn validate_discovery_artifacts(
    project_root: &Path,
    demand_id: &str,
) -> std::io::Result<ArtifactValidation> {
    let layout = AiDevLayout::new(project_root);
    let mut issues = Vec::new();

    for file_name in DEMAND_DISCOVERY_FILES {
        validate_file(
            &layout.demand_dir(demand_id).join(file_name),
            required_demand_sections(file_name),
            &mut issues,
        )?;
    }
    for file_name in SOURCE_OF_TRUTH_FILES {
        validate_file(
            &layout
                .demand_source_of_truth_draft_dir(demand_id)
                .join(file_name),
            required_source_sections(file_name),
            &mut issues,
        )?;
    }

    Ok(ArtifactValidation {
        valid: issues.is_empty(),
        checked_files: DEMAND_DISCOVERY_FILES.len() + SOURCE_OF_TRUTH_FILES.len(),
        issues,
    })
}

pub fn content_set_hash(project_root: &Path, paths: &[PathBuf]) -> Result<String, PathAccessError> {
    let mut hashes = BTreeMap::new();
    for path in paths {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string();
        hashes.insert(
            name,
            format!(
                "{:x}",
                Sha256::digest(read_file_within_root(project_root, path)?)
            ),
        );
    }

    let mut hasher = Sha256::new();
    for (name, hash) in hashes {
        hasher.update(name.as_bytes());
        hasher.update([0]);
        hasher.update(hash.as_bytes());
        hasher.update([0]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub fn write_discovery_projection(
    project_root: &Path,
    demand_id: &str,
    interactions: &[DiscoveryInteraction],
) -> std::io::Result<()> {
    let layout = AiDevLayout::new(project_root);
    let mut contents = String::from("# Discovery\n\n## Interaction Log\n");
    if interactions.is_empty() {
        contents.push_str("\nNo interactions recorded.\n");
    } else {
        for interaction in interactions {
            contents.push_str(&format!(
                "\n### {}. {}\n\n- Domain: {}\n- Progress: {}\n\n```json\n{}\n```\n",
                interaction.sequence,
                interaction.interaction_type,
                interaction
                    .domain
                    .map(|domain| format!("{domain:?}"))
                    .unwrap_or_else(|| "General".to_string()),
                interaction.made_progress,
                serde_json::to_string_pretty(&interaction.body)
                    .unwrap_or_else(|_| "{}".to_string())
            ));
        }
    }
    fs::write(layout.demand_dir(demand_id).join("discovery.md"), contents)
}

pub fn write_readiness_projection(
    project_root: &Path,
    demand_id: &str,
    domains: &[DiscoveryDomainState],
    gates: &[DiscoveryReadinessGateState],
) -> std::io::Result<()> {
    let layout = AiDevLayout::new(project_root);
    let mut contents = String::from("# Readiness\n\n## Domain Matrix\n\n");
    for state in domains {
        contents.push_str(&format!(
            "- `{}`: {}{}\n",
            state.domain.as_str(),
            state.status.as_str(),
            state
                .reason
                .as_ref()
                .map(|reason| format!(" - {reason}"))
                .unwrap_or_default()
        ));
    }
    contents.push_str("\n## Readiness Gates\n\n");
    for state in gates {
        contents.push_str(&format!(
            "- [{}] `{}`{}\n",
            if state.passed { "x" } else { " " },
            state.gate.as_str(),
            state
                .evidence_summary
                .as_ref()
                .map(|summary| format!(" - {summary}"))
                .unwrap_or_default()
        ));
    }
    contents.push_str("\n## Blockers\n\n");
    let blockers = domains
        .iter()
        .filter(|state| {
            state.status == crate::domain::discovery::DiscoveryDomainStatus::BlockedForUserDecision
        })
        .collect::<Vec<_>>();
    if blockers.is_empty() {
        contents.push_str("No blockers recorded.\n");
    } else {
        for blocker in blockers {
            contents.push_str(&format!(
                "- `{}`: {}\n",
                blocker.domain.as_str(),
                blocker
                    .reason
                    .as_deref()
                    .unwrap_or("User decision required")
            ));
        }
    }
    fs::write(layout.demand_dir(demand_id).join("readiness.md"), contents)
}

pub fn write_decisions_projection(
    project_root: &Path,
    demand_id: &str,
    decisions: &[DiscoveryDecisionRecord],
) -> std::io::Result<()> {
    let layout = AiDevLayout::new(project_root);
    let mut contents = String::from("# Decisions\n\n## Decision Log\n");
    if decisions.is_empty() {
        contents.push_str("\nNo decisions recorded.\n");
    } else {
        for (index, decision) in decisions.iter().enumerate() {
            contents.push_str(&format!(
                "\n### {}. {}\n\n- Status: {}\n- Reason: {}\n- Resolution: {}\n",
                index + 1,
                decision.question,
                decision.status,
                decision.reason,
                decision.resolution.as_deref().unwrap_or("Pending")
            ));
        }
    }
    fs::write(layout.demand_dir(demand_id).join("decisions.md"), contents)
}

fn validate_file(
    path: &Path,
    required_sections: &[&str],
    issues: &mut Vec<ArtifactIssue>,
) -> std::io::Result<()> {
    if !path.is_file() {
        issues.push(ArtifactIssue {
            path: path.to_path_buf(),
            missing_sections: required_sections
                .iter()
                .map(|section| section.to_string())
                .collect(),
        });
        return Ok(());
    }

    let contents = fs::read_to_string(path)?;
    let missing_sections = required_sections
        .iter()
        .filter(|section| !contents.contains(&format!("## {section}")))
        .map(|section| section.to_string())
        .collect::<Vec<_>>();
    if !missing_sections.is_empty() {
        issues.push(ArtifactIssue {
            path: path.to_path_buf(),
            missing_sections,
        });
    }
    Ok(())
}

fn required_demand_sections(file_name: &str) -> &'static [&'static str] {
    match file_name {
        "policy-reference.md" => &["Policy", "Acknowledgement", "Session"],
        "demand.md" => &[
            "Raw Demand",
            "Normalized Intent",
            "Scope",
            "Non-Goals",
            "Status",
        ],
        "discovery.md" => &["Interaction Log"],
        "assumptions.md" => &["Assumption Register"],
        "decisions.md" => &["Decision Log"],
        "readiness.md" => &["Domain Matrix", "Blockers"],
        _ => &[],
    }
}

fn required_source_sections(file_name: &str) -> &'static [&'static str] {
    match file_name {
        "PROJECT_SOURCE_OF_TRUTH.md" => &[
            "Stable Project Facts",
            "Existing Constraints",
            "Glossary",
            "Demand Relationship",
        ],
        "PRD.md" => &[
            "Problem",
            "Users",
            "Use Cases",
            "Scope",
            "Non-Goals",
            "Functional Requirements",
            "States",
            "Edge Cases",
            "Acceptance Outcomes",
        ],
        "ARCHITECTURE.md" => &[
            "System Shape",
            "Module Boundaries",
            "Data Ownership",
            "APIs",
            "Integrations",
            "Persistence",
            "Permissions",
            "Failure Handling",
            "Deferred Architecture",
        ],
        "UI_SPEC.md" => &[
            "Information Architecture",
            "Screens",
            "Components",
            "Interaction States",
            "Empty State",
            "Loading State",
            "Error State",
            "Responsive Behavior",
            "Accessibility",
        ],
        "TEST_PLAN.md" => &[
            "Requirement Mapping",
            "Unit",
            "Integration",
            "End-to-End",
            "Browser Verification",
            "Console Verification",
            "Evidence",
            "Verification Commands",
        ],
        "ACCEPTANCE.md" => &[
            "Criteria",
            "Evidence Required",
            "Warning Policy",
            "Final Human Gate",
        ],
        "DECISION_BOUNDARY.md" => &[
            "Autonomous Decisions",
            "User Decisions",
            "Forbidden Actions",
            "Per-Action Confirmations",
            "Retry and Timeout Defaults",
            "Escalation",
            "New Ideas During Execution",
        ],
        _ => &[],
    }
}
