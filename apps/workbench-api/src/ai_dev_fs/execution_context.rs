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

pub fn write_confirmed_contract_artifact(
    project_root: &Path,
    bundle: &ExecutionArtifactBundle,
) -> std::io::Result<()> {
    let path = contract_path(project_root, bundle);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(
        path,
        render_contract(bundle, ContractProjectionStatus::Confirmed),
    )
}

pub fn write_draft_contract_artifact(
    project_root: &Path,
    bundle: &ExecutionArtifactBundle,
) -> std::io::Result<()> {
    let path = contract_path(project_root, bundle);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(
        path,
        render_contract(bundle, ContractProjectionStatus::Draft),
    )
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

pub fn confirmed_execution_authority_matches(
    project_root: &Path,
    bundle: &ExecutionArtifactBundle,
) -> std::io::Result<bool> {
    immutable_execution_artifacts_match(project_root, bundle, ContractProjectionStatus::Confirmed)
}

pub fn draft_execution_authority_matches(
    project_root: &Path,
    bundle: &ExecutionArtifactBundle,
) -> std::io::Result<bool> {
    immutable_execution_artifacts_match(project_root, bundle, ContractProjectionStatus::Draft)
}

fn immutable_execution_artifacts_match(
    project_root: &Path,
    bundle: &ExecutionArtifactBundle,
    contract_status: ContractProjectionStatus,
) -> std::io::Result<bool> {
    let immutable_paths = ["task.md", "task-context.md"];
    for (path, contents) in
        rendered_files_with_contract_status(project_root, bundle, contract_status)
    {
        let is_contract = path
            .parent()
            .is_some_and(|parent| parent.ends_with(".ai-dev/loop-contracts"));
        let is_immutable_task_file = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| immutable_paths.contains(&name));
        if (is_contract || is_immutable_task_file)
            && (!path.is_file() || fs::read_to_string(path)? != contents)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn rendered_files(project_root: &Path, bundle: &ExecutionArtifactBundle) -> Vec<(PathBuf, String)> {
    rendered_draft_execution_files(bundle)
        .into_iter()
        .map(|(path, contents)| (project_root.join(path), contents))
        .collect()
}

pub(crate) fn rendered_draft_execution_files(
    bundle: &ExecutionArtifactBundle,
) -> Vec<(PathBuf, String)> {
    relative_rendered_files(bundle, ContractProjectionStatus::Draft)
}

pub(crate) fn rendered_confirmed_contract_file(
    bundle: &ExecutionArtifactBundle,
) -> (PathBuf, String) {
    (
        relative_contract_path(bundle),
        render_contract(bundle, ContractProjectionStatus::Confirmed),
    )
}

fn rendered_files_with_contract_status(
    project_root: &Path,
    bundle: &ExecutionArtifactBundle,
    contract_status: ContractProjectionStatus,
) -> Vec<(PathBuf, String)> {
    relative_rendered_files(bundle, contract_status)
        .into_iter()
        .map(|(path, contents)| (project_root.join(path), contents))
        .collect()
}

fn relative_rendered_files(
    bundle: &ExecutionArtifactBundle,
    contract_status: ContractProjectionStatus,
) -> Vec<(PathBuf, String)> {
    let task_dir = PathBuf::from(".ai-dev/tasks").join(bundle.task_id.as_str());
    vec![
        (task_dir.join("task.md"), render_task(bundle)),
        (
            task_dir.join("task-context.md"),
            render_task_context(bundle),
        ),
        (
            task_dir.join("progress.md"),
            "# 进度\n\n## 状态\n\n尚未开始。只有用户单独确认任务循环合同后才允许执行。\n"
                .to_string(),
        ),
        (
            task_dir.join("findings.md"),
            "# 发现\n\n尚未记录发现。\n".to_string(),
        ),
        (
            task_dir.join("decisions.md"),
            "# 决策\n\n尚未记录任务决策。\n".to_string(),
        ),
        (
            relative_contract_path(bundle),
            render_contract(bundle, contract_status),
        ),
    ]
}

fn contract_path(project_root: &Path, bundle: &ExecutionArtifactBundle) -> PathBuf {
    project_root.join(relative_contract_path(bundle))
}

fn relative_contract_path(bundle: &ExecutionArtifactBundle) -> PathBuf {
    PathBuf::from(".ai-dev/loop-contracts").join(format!("{}.md", bundle.contract_id.as_str()))
}

fn render_task(bundle: &ExecutionArtifactBundle) -> String {
    format!(
        "# 任务\n\n## 标识\n\n- 任务 ID：`{}`\n- 合同 ID：`{}`\n\n## 标题\n\n{}\n\n## 内容\n\n{}\n\n## 验收标准\n\n{}\n",
        bundle.task_id,
        bundle.contract_id,
        bundle.task_title,
        bundle.task_body,
        display_bullets(&bundle.acceptance_criteria)
    )
}

fn render_task_context(bundle: &ExecutionArtifactBundle) -> String {
    format!(
        "# 任务上下文\n\n## Source of Truth 绑定\n\n- 快照 ID：`{}`\n- 快照 hash：`{}`\n- 任务上下文 hash：`{}`\n\n## 执行门禁\n\n关联的任务循环合同由用户单独确认前，不允许自动执行。\n",
        bundle.source_snapshot_id, bundle.source_snapshot_hash, bundle.task_context_hash
    )
}

fn render_contract(bundle: &ExecutionArtifactBundle, status: ContractProjectionStatus) -> String {
    let contract = &bundle.contract;
    let confirmation_gate = match status {
        ContractProjectionStatus::Draft => "这是合同草稿。在用户单独确认前，不授予任何执行权限。",
        ContractProjectionStatus::Confirmed => {
            "已记录用户确认。执行权限仍以当前 Source of Truth 和任务上下文绑定有效为前提。"
        }
    };
    format!(
        "# 任务循环合同\n\n## 标识\n\n- 合同 ID：`{}`\n- 任务 ID：`{}`\n- 状态：`{}`\n- 循环类型：`{}`\n\n## 目标\n\n{}\n\n## 输入\n\n{}\n\n## 允许的操作\n\n{}\n\n## 禁止的操作\n\n{}\n\n## 成功标准\n\n{}\n\n## 停止条件\n\n{}\n\n## 违规条件\n\n{}\n\n## 重试策略\n\n```json\n{}\n```\n\n## 需要用户决策的情况\n\n{}\n\n## 验证命令\n\n{}\n\n## 所需证据\n\n{}\n\n## 下游影响\n\n{}\n\n## 决策边界\n\n- 用户确认后允许执行：`{}`\n\n### 可自主决策\n\n{}\n\n### 必须询问用户\n\n{}\n\n### 始终禁止\n\n{}\n\n## Source of Truth 绑定\n\n- 快照 ID：`{}`\n- 快照 hash：`{}`\n- 任务上下文 hash：`{}`\n\n## 执行预算\n\n- 最大尝试次数：{}\n- 最大运行秒数：{}\n- 无进展尝试次数：{}\n- 命令超时秒数：{}\n- 最大输出字节数：{}\n- 最大 Agent 轮数：{}\n\n## 确认门禁\n\n{}\n",
        bundle.contract_id,
        bundle.task_id,
        status.as_str(),
        contract.loop_type,
        contract.goal,
        display_bullets(&contract.inputs),
        display_bullets(&contract.allowed_actions),
        display_bullets(&contract.forbidden_actions),
        display_bullets(&contract.success_criteria),
        display_bullets(&contract.stop_conditions),
        display_bullets(&contract.violation_conditions),
        serde_json::to_string_pretty(&contract.retry_policy).unwrap_or_else(|_| "{}".to_string()),
        display_bullets(&contract.human_decision_points),
        display_bullets(&contract.verification_commands),
        display_bullets(&contract.evidence_required),
        display_bullets(&contract.downstream_effects),
        contract.decision_boundary.allows_execution,
        display_bullets(&contract.decision_boundary.autonomous_decisions),
        display_bullets(&contract.decision_boundary.requires_human),
        display_bullets(&contract.decision_boundary.forbidden_actions),
        bundle.source_snapshot_id,
        bundle.source_snapshot_hash,
        bundle.task_context_hash,
        contract.budgets.max_attempts,
        contract.budgets.max_wall_clock_seconds,
        contract.budgets.no_progress_attempts,
        contract.budgets.command_timeout_seconds,
        contract.budgets.max_output_bytes,
        contract.budgets.max_agent_turns,
        confirmation_gate,
    )
}

#[derive(Clone, Copy)]
enum ContractProjectionStatus {
    Draft,
    Confirmed,
}

impl ContractProjectionStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Confirmed => "confirmed",
        }
    }
}

fn display_bullets(items: &[String]) -> String {
    items
        .iter()
        .map(|item| format!("- {}", display_text(item)))
        .collect::<Vec<_>>()
        .join("\n")
}

fn display_text(value: &str) -> &str {
    match value {
        "Frozen Source of Truth snapshot and content hash" => {
            "已冻结的 Source of Truth 快照及内容 hash"
        }
        "Task context and acceptance criteria" => "任务上下文与验收标准",
        "Authorized project files inside the task boundary" => "任务边界内获授权的项目文件",
        "Read non-sensitive files inside the authorized project root" => {
            "读取已授权项目根目录内的非敏感文件"
        }
        "Modify product and test files required by this task" => {
            "修改本任务所需的产品代码与测试文件"
        }
        "Run contract-defined verification commands" => "运行合同规定的验证命令",
        "Repair verification failures inside the confirmed boundary" => {
            "在已确认边界内修复验证失败"
        }
        "Change the frozen Source of Truth or this contract" => {
            "修改已冻结的 Source of Truth 或本合同"
        }
        "Expand product scope or acceptance criteria" => "扩大产品范围或验收标准",
        "Read secrets or expand filesystem/network authority" => {
            "读取秘密信息或扩大文件系统、网络权限"
        }
        "Deploy, publish, or create paid resources" => "部署、发布或创建付费资源",
        "Discard unrelated user changes" => "丢弃与任务无关的用户修改",
        "The task goal is satisfied and observable" => "任务目标已达成且结果可观察",
        "Required deterministic verification passes" => "规定的确定性验证全部通过",
        "Required evidence and change summary are recorded" => "所需证据与变更摘要已记录",
        "All success criteria and required evidence pass" => "全部成功标准与所需证据通过",
        "A budget or no-progress threshold is reached" => "达到预算或无进展阈值",
        "The user cancels or pauses the task" => "用户取消或暂停任务",
        "An action exceeds the confirmed task or permission boundary" => {
            "操作超出已确认的任务或权限边界"
        }
        "Snapshot or task-context bindings become stale" => "快照或任务上下文绑定已失效",
        "A forbidden action is proposed or attempted" => "提出或尝试了禁止操作",
        "Product behavior or acceptance criteria must change" => "必须修改产品行为或验收标准",
        "Architecture, persistence, dependency class, or permission must expand" => {
            "必须扩大架构、持久化、依赖类别或权限"
        }
        "Security, destructive recovery, publication, or deployment is required" => {
            "需要安全相关操作、破坏性恢复、发布或部署"
        }
        "Verification command results" => "验证命令结果",
        "Changed-file summary" => "变更文件摘要",
        "Browser and console evidence when UI is in scope" => "涉及 UI 时的浏览器与控制台证据",
        "Independent review result" => "独立审查结果",
        "The task may become ready for evidence-backed human acceptance" => {
            "任务可进入基于证据的用户验收阶段"
        }
        "Stable accepted facts may later be proposed for project Source of Truth" => {
            "稳定且已验收的事实可在之后提议写入项目 Source of Truth"
        }
        "Routine implementation details within the confirmed architecture" => {
            "已确认架构内的常规实现细节"
        }
        "Test organization and bounded bug repair" => "测试组织与边界内缺陷修复",
        "Implementation order inside this task" => "本任务内部的实现顺序",
        "Scope, product, architecture, permission, or acceptance changes" => {
            "范围、产品、架构、权限或验收标准发生变化"
        }
        "Repeated failure or uncertainty beyond the configured threshold" => {
            "重复失败或不确定性超过配置阈值"
        }
        "Self-confirm this contract or declare completion without evidence" => {
            "自行确认本合同或在没有证据时宣告完成"
        }
        "Bypass verification, review, or user acceptance gates" => "绕过验证、审查或用户验收门禁",
        _ => value,
    }
}
