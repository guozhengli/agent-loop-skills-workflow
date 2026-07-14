#![cfg(unix)]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use workbench_api::ai_dev_fs::change_intake::{
    render_draft, write_draft, ChangeIntakeClarificationProjection, ChangeIntakeDraftProjection,
};
use workbench_api::ai_dev_fs::layout::AiDevLayout;
use workbench_api::db::DbError;
use workbench_api::domain::change_intake::{ChangeIntakeStage, ChangeIntakeStatus};

#[test]
fn layout_uses_exact_change_intake_paths() {
    let layout = AiDevLayout::new(Path::new("/workspace/sample-project"));

    assert_eq!(
        layout.change_intake_draft_path("demand_1", "intake_1"),
        Path::new("/workspace/sample-project/.ai-dev/change-intake/demand_1/intake_1/draft.md")
    );
    assert_eq!(
        layout.change_intake_record_path("demand_1", "intake_1"),
        Path::new("/workspace/sample-project/.ai-dev/change-intake/demand_1/intake_1/record.md")
    );
}

#[test]
fn draft_rendering_is_deterministic_and_chinese() {
    let projection = sample_projection("修复登录按钮的禁用状态");

    let first = render_draft(&projection);
    let second = render_draft(&projection);
    let markdown = String::from_utf8(first.clone()).unwrap();

    assert_eq!(first, second);
    assert_eq!(
        markdown,
        "# 变更受理草稿\n\n\
         ## 当前状态\n\n\
         - 状态：`澄清中`\n\
         - 阶段：`澄清意图`\n\n\
         ## 绑定上下文\n\n\
         - 需求：`demand_1`\n\
         - 变更受理：`intake_1`\n\
         - 验收记录：`acceptance_1`\n\
         - 运行：`run_1`\n\
         - 任务：`task_1`\n\
         - 循环合同：`contract_1`\n\
         - 事实源快照：`snapshot_1`\n\
         - 上下文哈希：`context_hash_1`\n\n\
         ## 原始变更请求\n\n\
         登录按钮点击后没有进入加载状态\n\n\
         ## 澄清答案\n\n\
         ### 变更原因\n\n\
         当前交付与验收标准不一致\n\n\
         ### 需要时间\n\n\
         当前交付继续前\n\n\
         ### 预期范围\n\n\
         修复登录按钮的禁用状态\n\n\
         ### 预期结果\n\n\
         提交期间按钮禁用并显示加载状态\n\n\
         ### 成功标准\n\n\
         鼠标和键盘提交都不会重复发送请求\n\n\
         ### 保留内容\n\n\
         已有接口协议和页面布局\n"
    );
    assert!(markdown.starts_with("# 变更受理草稿\n"));
    assert!(markdown.contains("- 状态：`澄清中`"));
    assert!(markdown.contains("- 阶段：`澄清意图`"));
    assert!(!markdown.contains("clarifying"));
    assert!(!markdown.contains("clarify_intent"));
    for heading in [
        "## 当前状态",
        "## 绑定上下文",
        "## 原始变更请求",
        "## 澄清答案",
        "### 变更原因",
        "### 需要时间",
        "### 预期范围",
        "### 预期结果",
        "### 成功标准",
        "### 保留内容",
    ] {
        assert!(markdown.contains(heading), "missing heading: {heading}");
    }
    assert!(markdown.contains("登录按钮点击后没有进入加载状态"));
    assert!(markdown.contains("修复登录按钮的禁用状态"));
    assert!(markdown.contains("已有接口协议和页面布局"));
}

#[test]
fn draft_writer_rewrites_exact_bytes_without_creating_record() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    let layout = AiDevLayout::new(&project);

    let first = sample_projection("修复登录按钮的禁用状态");
    let draft_path = write_draft(&project, &first).unwrap();
    let first_bytes = fs::read(&draft_path).unwrap();

    assert_eq!(
        draft_path,
        layout.change_intake_draft_path("demand_1", "intake_1")
    );
    assert_eq!(first_bytes, render_draft(&first));
    assert!(!layout
        .change_intake_record_path("demand_1", "intake_1")
        .exists());

    let updated = sample_projection("修复登录按钮状态，并补充键盘提交场景");
    let rewritten_path = write_draft(&project, &updated).unwrap();
    let updated_bytes = fs::read(&rewritten_path).unwrap();

    assert_eq!(rewritten_path, draft_path);
    assert_eq!(updated_bytes, render_draft(&updated));
    assert_ne!(updated_bytes, first_bytes);
    assert!(!layout
        .change_intake_record_path("demand_1", "intake_1")
        .exists());
}

#[test]
fn draft_writer_rejects_malicious_demand_and_intake_ids() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    let outside = root.path().join("outside.md");
    fs::write(&outside, "must remain\n").unwrap();

    for (demand_id, intake_id) in [
        ("../outside", "intake_1"),
        ("demand_1", "../../outside"),
        ("/tmp/outside-demand", "intake_1"),
        ("demand_1", "/tmp/outside-intake"),
        ("nested/demand", "intake_1"),
        ("demand_1", "nested/intake"),
        ("demand_1/", "intake_1"),
        ("demand_1", "intake_1/"),
        ("demand_1/.", "intake_1"),
        ("demand_1", "intake_1/."),
        ("demand.1", "intake_1"),
        ("demand_1", "intake.1"),
    ] {
        let projection = ChangeIntakeDraftProjection {
            demand_id,
            intake_id,
            ..sample_projection("修复登录按钮的禁用状态")
        };

        let error = write_draft(&project, &projection).unwrap_err();

        assert!(matches!(error, DbError::ContextMismatch));
    }

    assert_eq!(fs::read_to_string(outside).unwrap(), "must remain\n");
    assert!(!project.join("outside").exists());
}

#[test]
fn draft_writer_rejects_symlinked_parent_and_existing_draft() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    let outside = root.path().join("outside");
    fs::create_dir(&project).unwrap();
    fs::create_dir(&outside).unwrap();
    fs::create_dir(project.join(".ai-dev")).unwrap();
    symlink(&outside, project.join(".ai-dev/change-intake")).unwrap();

    let error = write_draft(&project, &sample_projection("修复登录按钮的禁用状态")).unwrap_err();

    assert!(matches!(error, DbError::ContextMismatch));
    assert!(!outside.join("demand_1/intake_1/draft.md").exists());

    fs::remove_file(project.join(".ai-dev/change-intake")).unwrap();
    let layout = AiDevLayout::new(&project);
    let draft_path = layout.change_intake_draft_path("demand_1", "intake_1");
    fs::create_dir_all(draft_path.parent().unwrap()).unwrap();
    let protected = outside.join("protected.md");
    fs::write(&protected, "must remain\n").unwrap();
    symlink(&protected, &draft_path).unwrap();

    let error = write_draft(&project, &sample_projection("修复登录按钮的禁用状态")).unwrap_err();

    assert!(matches!(error, DbError::ContextMismatch));
    assert_eq!(fs::read_to_string(protected).unwrap(), "must remain\n");
}

fn sample_projection(expected_scope: &str) -> ChangeIntakeDraftProjection<'_> {
    ChangeIntakeDraftProjection {
        demand_id: "demand_1",
        intake_id: "intake_1",
        status: ChangeIntakeStatus::Clarifying,
        stage: ChangeIntakeStage::ClarifyIntent,
        acceptance_id: "acceptance_1",
        run_id: "run_1",
        task_id: "task_1",
        loop_contract_id: "contract_1",
        source_snapshot_id: "snapshot_1",
        context_hash: "context_hash_1",
        change_request: "登录按钮点击后没有进入加载状态",
        clarification: ChangeIntakeClarificationProjection {
            change_reason: "当前交付与验收标准不一致",
            needed_timing: "当前交付继续前",
            expected_scope,
            expected_outcome: "提交期间按钮禁用并显示加载状态",
            success_criteria: "鼠标和键盘提交都不会重复发送请求",
            preserved_items: "已有接口协议和页面布局",
        },
    }
}
