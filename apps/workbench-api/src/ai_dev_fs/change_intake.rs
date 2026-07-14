use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::ai_dev_fs::file_transaction::install_temp;
use crate::ai_dev_fs::layout::AiDevLayout;
use crate::db::DbError;
use crate::domain::change_intake::{ChangeIntakeStage, ChangeIntakeStatus};
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeIntakeClarificationProjection<'a> {
    pub change_reason: &'a str,
    pub needed_timing: &'a str,
    pub expected_scope: &'a str,
    pub expected_outcome: &'a str,
    pub success_criteria: &'a str,
    pub preserved_items: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeIntakeDraftProjection<'a> {
    pub demand_id: &'a str,
    pub intake_id: &'a str,
    pub status: ChangeIntakeStatus,
    pub stage: ChangeIntakeStage,
    pub acceptance_id: &'a str,
    pub run_id: &'a str,
    pub task_id: &'a str,
    pub loop_contract_id: &'a str,
    pub source_snapshot_id: &'a str,
    pub context_hash: &'a str,
    pub change_request: &'a str,
    pub clarification: ChangeIntakeClarificationProjection<'a>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChangeIntakeRecordProjection<'a> {
    pub record_id: &'a str,
    pub intake_id: &'a str,
    pub project_id: &'a str,
    pub demand_id: &'a str,
    pub acceptance_id: &'a str,
    pub confirmation_id: &'a str,
    pub selected_route: &'a str,
    pub current_delivery_disposition: Option<&'a str>,
    pub proposal_hash: &'a str,
    pub context_hash: &'a str,
    pub subject_hash: &'a str,
    pub output_refs: &'a Value,
    pub presentation_locale: &'a str,
    pub presentation_version: &'a str,
    pub presentation_hash: &'a str,
    pub presentation_acknowledgement_id: &'a str,
}

pub fn render_draft(projection: &ChangeIntakeDraftProjection<'_>) -> Vec<u8> {
    format!(
        "# 变更受理草稿\n\n\
         ## 当前状态\n\n\
         - 状态：`{}`\n\
         - 阶段：`{}`\n\n\
         ## 绑定上下文\n\n\
         - 需求：`{}`\n\
         - 变更受理：`{}`\n\
         - 验收记录：`{}`\n\
         - 运行：`{}`\n\
         - 任务：`{}`\n\
         - 循环合同：`{}`\n\
         - 事实源快照：`{}`\n\
         - 上下文哈希：`{}`\n\n\
         ## 原始变更请求\n\n\
         {}\n\n\
         ## 澄清答案\n\n\
         ### 变更原因\n\n\
         {}\n\n\
         ### 需要时间\n\n\
         {}\n\n\
         ### 预期范围\n\n\
         {}\n\n\
         ### 预期结果\n\n\
         {}\n\n\
         ### 成功标准\n\n\
         {}\n\n\
         ### 保留内容\n\n\
         {}\n",
        status_label(projection.status),
        stage_label(projection.stage),
        projection.demand_id,
        projection.intake_id,
        projection.acceptance_id,
        projection.run_id,
        projection.task_id,
        projection.loop_contract_id,
        projection.source_snapshot_id,
        projection.context_hash,
        projection.change_request,
        projection.clarification.change_reason,
        projection.clarification.needed_timing,
        projection.clarification.expected_scope,
        projection.clarification.expected_outcome,
        projection.clarification.success_criteria,
        projection.clarification.preserved_items,
    )
    .into_bytes()
}

pub fn render_record(projection: &ChangeIntakeRecordProjection<'_>) -> Result<Vec<u8>, DbError> {
    let output_refs = serde_json::to_string(&projection.output_refs)?;
    Ok(format!(
        "# 变更受理记录\n\n\
         ## 不可变绑定\n\n\
         - 记录：`{}`\n\
         - 变更受理：`{}`\n\
         - 项目：`{}`\n\
         - 需求：`{}`\n\
         - 验收记录：`{}`\n\
         - 路线确认：`{}`\n\
         - 选择路线：`{}`\n\
         - 当前交付处置：`{}`\n\
         - proposal hash：`{}`\n\
         - context hash：`{}`\n\
         - subject hash：`{}`\n\
         - 输出引用：`{}`\n\
         - 中文展示：`{}@{}`\n\
         - 展示 hash：`{}`\n\
         - 展示确认：`{}`\n",
        projection.record_id,
        projection.intake_id,
        projection.project_id,
        projection.demand_id,
        projection.acceptance_id,
        projection.confirmation_id,
        projection.selected_route,
        projection.current_delivery_disposition.unwrap_or("none"),
        projection.proposal_hash,
        projection.context_hash,
        projection.subject_hash,
        output_refs,
        projection.presentation_locale,
        projection.presentation_version,
        projection.presentation_hash,
        projection.presentation_acknowledgement_id,
    )
    .into_bytes())
}

fn status_label(status: ChangeIntakeStatus) -> &'static str {
    match status {
        ChangeIntakeStatus::Created => "已创建",
        ChangeIntakeStatus::Clarifying => "澄清中",
        ChangeIntakeStatus::Assessing => "评估中",
        ChangeIntakeStatus::AwaitingRouteConfirmation => "等待路线确认",
        ChangeIntakeStatus::Materializing => "正在生成后续对象",
        ChangeIntakeStatus::MaterializationFailed => "生成后续对象失败",
        ChangeIntakeStatus::Completed => "已完成",
        ChangeIntakeStatus::Blocked => "已阻断",
        ChangeIntakeStatus::Paused => "已暂停",
        ChangeIntakeStatus::Cancelled => "已取消",
        ChangeIntakeStatus::PolicyViolation => "策略违规",
    }
}

fn stage_label(stage: ChangeIntakeStage) -> &'static str {
    match stage {
        ChangeIntakeStage::LoadContext => "加载上下文",
        ChangeIntakeStage::ClarifyIntent => "澄清意图",
        ChangeIntakeStage::AssessImpact => "评估影响",
        ChangeIntakeStage::RecommendRoute => "推荐路线",
        ChangeIntakeStage::UserConfirmation => "用户确认",
        ChangeIntakeStage::Materialize => "生成后续对象",
        ChangeIntakeStage::FinalizeRecord => "固化记录",
    }
}

pub fn write_draft(
    project_root: &Path,
    projection: &ChangeIntakeDraftProjection<'_>,
) -> Result<PathBuf, DbError> {
    validate_identifier(projection.demand_id)?;
    validate_identifier(projection.intake_id)?;
    let path = AiDevLayout::new(project_root)
        .change_intake_draft_path(projection.demand_id, projection.intake_id);
    install_temp(project_root, &path, &render_draft(projection))?;
    Ok(path)
}

pub fn install_record_noclobber(
    project_root: &Path,
    path: &Path,
    temporary_path: &Path,
    content: &[u8],
) -> Result<(), DbError> {
    let snapshot = crate::ai_dev_fs::file_transaction::capture(project_root, path)?;
    if snapshot.contents().is_some() {
        return Err(DbError::ContextMismatch);
    }
    let parent = path.parent().ok_or(DbError::ContextMismatch)?;
    fs::create_dir_all(parent)?;
    crate::ai_dev_fs::file_transaction::capture(project_root, temporary_path)?;
    if crate::ai_dev_fs::file_transaction::capture(project_root, path)?
        .contents()
        .is_some()
    {
        return Err(DbError::ContextMismatch);
    }
    let mut temporary = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temporary_path)?;
    temporary.write_all(content)?;
    temporary.flush()?;
    temporary.sync_all()?;
    fs::hard_link(temporary_path, path)?;
    fs::remove_file(temporary_path)?;
    fs::File::open(parent)?.sync_all()?;
    Ok(())
}

fn validate_identifier(value: &str) -> Result<(), DbError> {
    if !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    {
        Ok(())
    } else {
        Err(DbError::ContextMismatch)
    }
}
