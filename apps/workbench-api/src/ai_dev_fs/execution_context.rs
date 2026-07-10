use std::fs;
use std::path::{Path, PathBuf};

use crate::domain::discovery::ExecutionArtifactBundle;

pub fn write_execution_artifacts(
    project_root: &Path,
    bundles: &[ExecutionArtifactBundle],
) -> std::io::Result<()> {
    for bundle in bundles {
        for (path, contents) in rendered_files(project_root, bundle) {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, contents)?;
        }
    }
    Ok(())
}

pub fn execution_artifacts_match(
    project_root: &Path,
    bundles: &[ExecutionArtifactBundle],
) -> std::io::Result<bool> {
    for bundle in bundles {
        for (path, contents) in rendered_files(project_root, bundle) {
            if !path.is_file() || fs::read_to_string(path)? != contents {
                return Ok(false);
            }
        }
    }
    Ok(!bundles.is_empty())
}

fn rendered_files(project_root: &Path, bundle: &ExecutionArtifactBundle) -> Vec<(PathBuf, String)> {
    let task_dir = project_root
        .join(".ai-dev/tasks")
        .join(bundle.task_id.as_str());
    let contract_path = project_root
        .join(".ai-dev/loop-contracts")
        .join(format!("{}.md", bundle.contract_id.as_str()));
    vec![
        (task_dir.join("task.md"), render_task(bundle)),
        (
            task_dir.join("task-context.md"),
            render_task_context(bundle),
        ),
        (
            task_dir.join("progress.md"),
            "# Progress\n\n## Status\n\nNot started. Execution requires a separately confirmed Task Loop Contract.\n"
                .to_string(),
        ),
        (
            task_dir.join("findings.md"),
            "# Findings\n\nNo findings recorded.\n".to_string(),
        ),
        (
            task_dir.join("decisions.md"),
            "# Decisions\n\nNo task decisions recorded.\n".to_string(),
        ),
        (contract_path, render_contract(bundle)),
    ]
}

fn render_task(bundle: &ExecutionArtifactBundle) -> String {
    format!(
        "# Task\n\n## Identity\n\n- Task id: `{}`\n- Contract id: `{}`\n\n## Title\n\n{}\n\n## Body\n\n{}\n\n## Acceptance Criteria\n\n{}\n",
        bundle.task_id,
        bundle.contract_id,
        bundle.task_title,
        bundle.task_body,
        bullets(&bundle.acceptance_criteria)
    )
}

fn render_task_context(bundle: &ExecutionArtifactBundle) -> String {
    format!(
        "# Task Context\n\n## Source of Truth Binding\n\n- Snapshot id: `{}`\n- Snapshot hash: `{}`\n- Task-context hash: `{}`\n\n## Execution Gate\n\nNo automated execution until the linked Task Loop Contract is separately confirmed by the user.\n",
        bundle.source_snapshot_id, bundle.source_snapshot_hash, bundle.task_context_hash
    )
}

fn render_contract(bundle: &ExecutionArtifactBundle) -> String {
    let contract = &bundle.contract;
    format!(
        "# Task Loop Contract\n\n## Identity\n\n- Contract id: `{}`\n- Task id: `{}`\n- Status: `draft`\n- Loop type: `{}`\n\n## Goal\n\n{}\n\n## Inputs\n\n{}\n\n## Allowed Actions\n\n{}\n\n## Forbidden Actions\n\n{}\n\n## Success Criteria\n\n{}\n\n## Stop Conditions\n\n{}\n\n## Violation Conditions\n\n{}\n\n## Retry Policy\n\n```json\n{}\n```\n\n## Human Decision Points\n\n{}\n\n## Evidence Required\n\n{}\n\n## Downstream Effects\n\n{}\n\n## Decision Boundary\n\n- Allows execution after user confirmation: `{}`\n\n### Autonomous Decisions\n\n{}\n\n### Requires Human\n\n{}\n\n### Always Forbidden\n\n{}\n\n## Source of Truth Binding\n\n- Snapshot id: `{}`\n- Snapshot hash: `{}`\n- Task-context hash: `{}`\n\n## Execution Budgets\n\n- Max attempts: {}\n- Max wall-clock seconds: {}\n- No-progress attempts: {}\n- Command timeout seconds: {}\n- Max output bytes: {}\n- Max agent turns: {}\n\n## Confirmation Gate\n\nThis draft grants no execution authority until the user separately confirms it after Discovery completes.\n",
        bundle.contract_id,
        bundle.task_id,
        contract.loop_type,
        contract.goal,
        bullets(&contract.inputs),
        bullets(&contract.allowed_actions),
        bullets(&contract.forbidden_actions),
        bullets(&contract.success_criteria),
        bullets(&contract.stop_conditions),
        bullets(&contract.violation_conditions),
        serde_json::to_string_pretty(&contract.retry_policy).unwrap_or_else(|_| "{}".to_string()),
        bullets(&contract.human_decision_points),
        bullets(&contract.evidence_required),
        bullets(&contract.downstream_effects),
        contract.decision_boundary.allows_execution,
        bullets(&contract.decision_boundary.autonomous_decisions),
        bullets(&contract.decision_boundary.requires_human),
        bullets(&contract.decision_boundary.forbidden_actions),
        bundle.source_snapshot_id,
        bundle.source_snapshot_hash,
        bundle.task_context_hash,
        contract.budgets.max_attempts,
        contract.budgets.max_wall_clock_seconds,
        contract.budgets.no_progress_attempts,
        contract.budgets.command_timeout_seconds,
        contract.budgets.max_output_bytes,
        contract.budgets.max_agent_turns,
    )
}

fn bullets(items: &[String]) -> String {
    items
        .iter()
        .map(|item| format!("- {item}"))
        .collect::<Vec<_>>()
        .join("\n")
}
