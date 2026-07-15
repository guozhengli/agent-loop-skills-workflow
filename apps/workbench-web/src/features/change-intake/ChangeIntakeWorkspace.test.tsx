import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import type {
  ChangeIntakeWorkbenchView,
  ConfirmChangeIntakeRouteRequest
} from "../../api/client";
import {
  ChangeIntakeWorkspace,
  type ChangeIntakeWorkspaceActions
} from "./ChangeIntakeWorkspace";

describe("嵌入式变更受理工作区", () => {
  it("展示七个中文阶段，并标记当前阶段", () => {
    renderWorkspace(view({ session: { stage: "clarify_intent", status: "clarifying" } }));

    const strip = screen.getByRole("navigation", { name: "变更受理阶段" });
    for (const label of [
      "加载上下文",
      "澄清变更意图",
      "评估影响",
      "推荐路线",
      "用户确认",
      "生成变更结果",
      "固化记录"
    ]) {
      expect(within(strip).getByText(label)).toBeInTheDocument();
    }
    expect(within(strip).getByText("澄清变更意图").closest("li")).toHaveAttribute(
      "aria-current",
      "step"
    );
  });

  it("六个固定问题未完成时禁止分析，完成后才允许继续", () => {
    const incomplete = view();
    incomplete.questions[5] = {
      ...incomplete.questions[5],
      answered: false,
      answer: null
    };
    const { rerender } = renderWorkspace(incomplete);

    expect(screen.getAllByRole("textbox")).toHaveLength(6);
    expect(screen.getByRole("button", { name: "分析变更路线" })).toBeDisabled();

    rerender(
      <ChangeIntakeWorkspace
        view={view()}
        actions={actions()}
        pendingAction={null}
        error={null}
      />
    );
    expect(screen.getByRole("button", { name: "分析变更路线" })).toBeEnabled();
  });

  it("将 AI 推荐与用户选择分开，并严格执行路线确认条件", () => {
    const onConfirmRoute = vi.fn();
    renderWorkspace(proposalView(), { onConfirmRoute });

    const recommended = screen.getByRole("button", { name: /修正当前实现/ });
    expect(recommended).toHaveTextContent("AI 推荐");
    expect(screen.getByRole("button", { name: /加入待办/ })).toBeDisabled();
    expect(screen.getByText("当前变化不属于后续待办。" )).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /变更当前需求/ }));
    expect(screen.getByLabelText("选择非推荐路线的原因")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "确认变更路线" })).toBeDisabled();

    fireEvent.change(screen.getByLabelText("选择非推荐路线的原因"), {
      target: { value: "用户流程已经发生实质变化。" }
    });
    const confirmation = screen.getByRole("region", { name: "精确变更方案确认" });
    expect(confirmation).toHaveTextContent("用户流程");
    expect(confirmation).toHaveTextContent("重新讨论");
    fireEvent.click(screen.getByRole("checkbox", { name: "我已核对以上精确变更方案" }));
    fireEvent.click(screen.getByRole("button", { name: "确认变更路线" }));

    expect(onConfirmRoute).toHaveBeenCalledWith(expect.objectContaining({
      selected_route: "current_demand_change",
      override_reason: "用户流程已经发生实质变化。",
      current_delivery_disposition: null
    } satisfies Partial<ConfirmChangeIntakeRouteRequest>));
  });

  it("待办和新需求路线必须确认当前交付的处置方式", () => {
    const onConfirmRoute = vi.fn();
    const backlog = proposalView();
    backlog.current_proposal!.recommended_route = "backlog";
    backlog.current_proposal!.route_blueprints.backlog = {
      available: true,
      unavailable_reason: null,
      draft_demand: { title: "后续体验优化", raw_text: "放入后续待办。" },
      requires_correction_blueprint: correctionBlueprint()
    };
    renderWorkspace(backlog, { onConfirmRoute });

    fireEvent.click(screen.getByRole("button", { name: /加入待办/ }));
    expect(screen.getByRole("button", { name: "确认变更路线" })).toBeDisabled();
    fireEvent.click(screen.getByLabelText(/需要修正当前交付/));
    fireEvent.click(screen.getByRole("checkbox", { name: "我已核对以上精确变更方案" }));
    fireEvent.click(screen.getByRole("button", { name: "确认变更路线" }));

    expect(onConfirmRoute).toHaveBeenCalledWith(expect.objectContaining({
      selected_route: "backlog",
      current_delivery_disposition: "requires_correction"
    }));
  });

  it("路线确认后仍允许用户显式启动变更结果生成", () => {
    const onMaterialize = vi.fn();
    const confirmed = proposalView();
    confirmed.session.status = "materializing";
    confirmed.session.stage = "materialize";
    confirmed.confirmation = confirmation(confirmed);

    const { rerender } = renderWorkspace(confirmed, { onMaterialize });

    const generate = screen.getByRole("button", { name: "生成变更结果" });
    expect(generate).toBeEnabled();
    fireEvent.click(generate);
    expect(onMaterialize).toHaveBeenCalledTimes(1);

    rerender(
      <ChangeIntakeWorkspace
        view={confirmed}
        actions={actions({ onMaterialize })}
        pendingAction="materialize"
        error={null}
      />
    );
    expect(screen.getByRole("button", { name: "正在生成" })).toBeDisabled();
  });

  it("覆盖生成中、失败重试和不可变完成记录，且不创建第二套应用外壳", () => {
    const onRetryMaterialization = vi.fn();
    const failed = proposalView();
    failed.session.status = "materialization_failed";
    failed.session.stage = "materialize";
    failed.materialization_intent = {
      id: "intent_1",
      session_id: failed.session.id,
      confirmation_id: "confirmation_1",
      subject_hash: "subject-hash",
      route: "implementation_correction",
      expected_state: {},
      output_ids: {},
      projection: {},
      owned_paths: [],
      installed_hashes: null,
      status: "failed",
      owner_token: null,
      lease_expires_at: null,
      state_revision: 4,
      failure_reason: "文件完整性校验失败",
      attempt_count: 1,
      created_at: "2026-07-14 10:00:00",
      updated_at: "2026-07-14 10:01:00"
    };
    failed.confirmation = confirmation(failed);
    const { rerender, container } = renderWorkspace(failed, { onRetryMaterialization });

    expect(screen.getByText("变更结果生成失败")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "重试生成" }));
    expect(onRetryMaterialization).toHaveBeenCalledTimes(1);

    const completed = proposalView();
    completed.session.status = "completed";
    completed.session.stage = "finalize_record";
    completed.record = {
      id: "record_1",
      session_id: completed.session.id,
      project_id: completed.session.project_id,
      demand_id: completed.session.demand_id,
      acceptance_id: completed.session.acceptance_id,
      confirmation_id: "confirmation_1",
      selected_route: "implementation_correction",
      current_delivery_disposition: null,
      proposal_hash: "proposal-hash",
      context_hash: "context-hash",
      output_refs: { replacement_task_id: "task_replacement_1" },
      presentation: completed.session.presentation,
      presentation_acknowledgement_id: completed.session.presentation_acknowledgement_id,
      record_path: ".ai-dev/change-intake/demand_1/intake_1/record.md",
      record_hash: "record-hash",
      created_at: "2026-07-14 10:02:00"
    };
    completed.integrity.record_current = true;
    rerender(
      <ChangeIntakeWorkspace
        view={completed}
        actions={actions()}
        pendingAction={null}
        error={null}
      />
    );

    const record = screen.getByRole("region", { name: "不可变变更受理记录" });
    expect(record).toHaveTextContent("record_1");
    expect(record).toHaveTextContent("task_replacement_1");
    expect(screen.getByRole("button", { name: "查看新任务合同" })).toBeInTheDocument();
    expect(within(record).queryByRole("textbox")).not.toBeInTheDocument();
    expect(container.querySelector(".topbar")).toBeNull();
    expect(container.querySelector(".project-sidebar")).toBeNull();
  });
});

function renderWorkspace(
  value: ChangeIntakeWorkbenchView,
  overrides: Partial<ChangeIntakeWorkspaceActions> = {}
) {
  return render(
    <ChangeIntakeWorkspace
      view={value}
      actions={actions(overrides)}
      pendingAction={null}
      error={null}
    />
  );
}

function actions(overrides: Partial<ChangeIntakeWorkspaceActions> = {}): ChangeIntakeWorkspaceActions {
  return {
    onAnswer: vi.fn(),
    onAnalyze: vi.fn(),
    onConfirmRoute: vi.fn(),
    onMaterialize: vi.fn(),
    onRetryMaterialization: vi.fn(),
    onPause: vi.fn(),
    onResume: vi.fn(),
    onCancel: vi.fn(),
    onBack: vi.fn(),
    onContinue: vi.fn(),
    ...overrides
  };
}

function view(
  overrides: {
    session?: Partial<ChangeIntakeWorkbenchView["session"]>;
  } = {}
): ChangeIntakeWorkbenchView {
  const session: ChangeIntakeWorkbenchView["session"] = {
    id: "intake_1",
    project_id: "project_1",
    demand_id: "demand_1",
    acceptance_id: "acceptance_1",
    run_id: "run_1",
    task_id: "task_1",
    loop_contract_id: "contract_1",
    source_snapshot_id: "snapshot_1",
    restarts_session_id: null,
    policy: {
      policy_id: "system.change-intake",
      version: "1.0.0",
      content_hash: "policy-hash"
    },
    policy_acknowledgement_id: "policy_ack_1",
    presentation: {
      policy_id: "system.change-intake",
      policy_version: "1.0.0",
      policy_hash: "policy-hash",
      locale: "zh-CN",
      presentation_version: "1.0.0",
      presentation_hash: "presentation-hash"
    },
    presentation_acknowledgement_id: "presentation_ack_1",
    status: "clarifying",
    resume_status: null,
    stage: "clarify_intent",
    context_hash: "context-hash",
    clarification: {},
    current_proposal_id: null,
    selected_route: null,
    current_delivery_disposition: null,
    blocked_reason: null,
    state_revision: 3,
    draft_path: ".ai-dev/change-intake/demand_1/intake_1/draft.md",
    created_at: "2026-07-14 09:00:00",
    updated_at: "2026-07-14 09:01:00",
    completed_at: null,
    ...overrides.session
  };
  const answers = [
    ["change_reason", "为什么需要变更", "实现偏离已确认行为。"],
    ["needed_timing", "何时需要处理", "当前迭代。"],
    ["expected_scope", "变化涉及什么范围", "仅当前实现。"],
    ["expected_outcome", "期望结果是什么", "恢复已确认行为。"],
    ["success_criteria", "成功标准是什么", "原验收标准通过。"],
    ["preserved_items", "哪些内容不能改变", "需求、架构和权限边界。"]
  ] as const;
  return {
    session,
    questions: answers.map(([field, label, answer]) => ({
      field,
      label,
      answered: true,
      answer
    })),
    interactions: [],
    current_proposal: null,
    confirmation: null,
    materialization_intent: null,
    record: null,
    integrity: { context_current: true, record_current: false },
    execution_allowed: false
  };
}

function proposalView() {
  const value = view({
    session: {
      status: "awaiting_route_confirmation",
      stage: "user_confirmation",
      current_proposal_id: "proposal_1"
    }
  });
  value.current_proposal = {
    id: "proposal_1",
    session_id: value.session.id,
    sequence: 1,
    advisor_kind: "codex_cli",
    context_hash: value.session.context_hash,
    summary: "建议优先修正当前实现。",
    recommended_route: "implementation_correction",
    rationale: "需求与边界保持不变。",
    impact: {
      requirements: { classification: "preserved", reason: "需求不变。" },
      architecture: { classification: "preserved", reason: "架构不变。" },
      ui: { classification: "implementation_gap", reason: "交互实现存在偏差。" },
      testing: { classification: "implementation_gap", reason: "需要补齐验证。" },
      permissions: { classification: "preserved", reason: "权限不变。" },
      decision_boundary: { classification: "preserved", reason: "边界不变。" }
    },
    preserved_items: ["需求", "架构", "权限边界"],
    changed_items: ["实现", "测试"],
    route_blueprints: {
      implementation_correction: {
        available: true,
        unavailable_reason: null,
        blueprint: correctionBlueprint()
      },
      current_demand_change: {
        available: true,
        unavailable_reason: null,
        domain_plan: domainPlan()
      },
      backlog: {
        available: false,
        unavailable_reason: "当前变化不属于后续待办。",
        draft_demand: null,
        requires_correction_blueprint: null
      },
      new_demand: {
        available: false,
        unavailable_reason: "当前变化不构成独立新需求。",
        draft_demand: null,
        requires_correction_blueprint: null
      }
    },
    missing_questions: [],
    proposal_hash: "proposal-hash",
    created_at: "2026-07-14 09:02:00"
  };
  return value;
}

function correctionBlueprint() {
  return {
    replacement_story: {
      title: "修正当前实现",
      body: "恢复已确认行为。",
      acceptance_criteria: ["原验收标准通过"]
    },
    replacement_task: {
      title: "修正实现偏差",
      body: "只修改实现和测试。",
      goal: "恢复已确认行为",
      verification_commands: ["cargo test"]
    },
    contract_scope: {
      allowed_actions: ["修改实现和测试"],
      forbidden_actions: ["改变需求和权限"],
      human_decision_points: ["需要改变产品决定时停止"]
    }
  };
}

function confirmation(value: ChangeIntakeWorkbenchView) {
  return {
    id: "confirmation_1",
    session_id: value.session.id,
    proposal_id: value.current_proposal!.id,
    proposal_hash: value.current_proposal!.proposal_hash,
    recommended_route: value.current_proposal!.recommended_route,
    selected_route: "implementation_correction" as const,
    override_reason: null,
    current_delivery_disposition: null,
    selected_blueprint: correctionBlueprint(),
    subject_hash: "subject-hash",
    confirmed_at: "2026-07-14 09:03:00"
  };
}

function domainPlan() {
  const inherit = {
    mode: "inherit" as const,
    source_status: "confirmed" as const,
    inherit_reason: "从当前事实源继承。",
    draft_delta: null
  };
  const reopen = {
    mode: "reopen" as const,
    source_status: "confirmed" as const,
    inherit_reason: null,
    draft_delta: "重新讨论。"
  };
  return {
    product_intent: inherit,
    scope: inherit,
    user_flows: reopen,
    functional_requirements: inherit,
    architecture: inherit,
    ui_ux: reopen,
    testing: reopen,
    security_permissions: inherit,
    execution_boundary: inherit,
    delivery_plan: reopen,
    risks_assumptions: inherit
  };
}
