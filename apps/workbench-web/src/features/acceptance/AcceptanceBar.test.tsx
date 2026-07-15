import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import type { AcceptanceRecord, SystemLoopPolicy, TaskEvidence } from "../../api/client";
import { acceptancePresentationReference, evidenceFixture } from "../evidence/evidenceTestFixture";
import { AcceptanceBar, type AcceptanceActions } from "./AcceptanceBar";

describe("AcceptanceBar", () => {
  it("shows only the exact policy acknowledgement gate before decisions", async () => {
    const evidence = evidenceFixture();
    evidence.acceptance_policy.acknowledged = false;
    evidence.acceptance_policy.acknowledgement_id = null;
    evidence.acceptance_policy.presentation_acknowledged = false;
    evidence.acceptance_policy.presentation_acknowledgement_id = null;
    const actions = acceptanceActions();

    render(<AcceptanceBar projectId="project_1" evidence={evidence} actions={actions} onEvidenceChange={vi.fn()} />);

    expect(await screen.findByText("展示完整且经过独立检查的证据，并记录用户明确的接受或请求变更决定。")).toBeInTheDocument();
    expect(actions.getAcceptancePolicy).toHaveBeenCalledTimes(1);
    expect(screen.getByText("system.acceptance@1.0.0")).toBeInTheDocument();
    expect(screen.getByText("acceptance-hash")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "接受" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "请求变更" })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "确认验收策略" }));

    await waitFor(() => expect(actions.acknowledgePolicy).toHaveBeenCalledWith(
      "project_1",
      {
        policy_id: "system.acceptance",
        version: "1.0.0",
        content_hash: "acceptance-hash"
      }
    ));
    await waitFor(() => expect(actions.acknowledgePolicyPresentation).toHaveBeenCalledWith(
      "project_1",
      acceptancePresentationReference
    ));
  });

  it("fails closed when the loaded acceptance presentation does not match the evidence binding", async () => {
    const evidence = evidenceFixture();
    evidence.acceptance_policy.presentation_acknowledged = false;
    evidence.acceptance_policy.presentation_acknowledgement_id = null;
    const stalePolicy = acceptanceSystemPolicy();
    stalePolicy.content_hash = "stale-acceptance-hash";
    const actions = acceptanceActions({
      getAcceptancePolicy: vi.fn().mockResolvedValue(stalePolicy)
    });

    render(
      <AcceptanceBar
        projectId="project_1"
        evidence={evidence}
        actions={actions}
        onEvidenceChange={vi.fn()}
      />
    );

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "验收策略展示版本与当前证据绑定不一致，已锁定确认。"
    );
    expect(screen.getByRole("button", { name: "确认验收策略" })).toBeDisabled();
    expect(actions.acknowledgePolicyPresentation).not.toHaveBeenCalled();
  });

  it("shows decisions only for complete passed evidence and accepts without inventing a reason", async () => {
    const evidence = evidenceFixture();
    const refreshed = evidenceFixture();
    const accepted = acceptanceRecord("accepted");
    const projected = {
      ...refreshed,
      acceptance: accepted,
      knowledge_candidate: {
        id: "knowledge_1",
        project_id: "project_1",
        demand_id: "demand_1",
        task_id: "task_1",
        title: "Accepted learning",
        body: "The backend-generated candidate",
        status: "suggested",
        source_kind: "acceptance",
        usage_count: 0,
        metadata: {},
        created_at: "2026-07-13 10:02:00"
      }
    } satisfies TaskEvidence;
    const actions = acceptanceActions({
      getTaskEvidence: vi.fn()
        .mockResolvedValueOnce(refreshed)
        .mockResolvedValueOnce(projected),
      recordAcceptance: vi.fn().mockResolvedValue(accepted)
    });
    const onEvidenceChange = vi.fn();

    render(<AcceptanceBar projectId="project_1" evidence={evidence} actions={actions} onEvidenceChange={onEvidenceChange} />);
    fireEvent.click(screen.getByRole("button", { name: "接受" }));

    await waitFor(() => expect(actions.getTaskEvidence).toHaveBeenCalledTimes(2));
    expect(actions.recordAcceptance).toHaveBeenCalledWith("run_1", "accepted", undefined);
    expect(onEvidenceChange).toHaveBeenCalledWith(projected);
  });

  it("posts acceptance against the refreshed latest passed run", async () => {
    const evidence = evidenceFixture();
    const refreshed = evidenceFixture();
    refreshed.run = refreshed.run ? { ...refreshed.run, id: "run_2", attempt: 2 } : null;
    const actions = acceptanceActions({
      getTaskEvidence: vi.fn().mockResolvedValue(refreshed)
    });

    render(
      <AcceptanceBar
        projectId="project_1"
        evidence={evidence}
        actions={actions}
        onEvidenceChange={vi.fn()}
      />
    );
    fireEvent.click(screen.getByRole("button", { name: "接受" }));

    await waitFor(() => expect(actions.recordAcceptance).toHaveBeenCalledWith(
      "run_2",
      "accepted",
      undefined
    ));
  });

  it("requires a trimmed reason for Request changes and never starts a run", async () => {
    const evidence = evidenceFixture();
    const changed = acceptanceRecord("change_requested", "Tighten the edge case");
    const actions = acceptanceActions({ recordAcceptance: vi.fn().mockResolvedValue(changed) });

    render(<AcceptanceBar projectId="project_1" evidence={evidence} actions={actions} onEvidenceChange={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "请求变更" }));
    const submit = screen.getByRole("button", { name: "提交变更请求" });
    expect(submit).toBeDisabled();
    fireEvent.change(screen.getByLabelText("变更原因"), {
      target: { value: "  Tighten the edge case  " }
    });
    fireEvent.click(submit);

    await waitFor(() => expect(actions.recordAcceptance).toHaveBeenCalledWith(
      "run_1",
      "change_requested",
      "Tighten the edge case"
    ));
    expect(actions).not.toHaveProperty("startTaskRun");
  });

  it("replaces controls with the immutable acceptance record", () => {
    const evidence = evidenceFixture();
    evidence.acceptance = acceptanceRecord("change_requested", "Tighten the edge case");

    render(<AcceptanceBar projectId="project_1" evidence={evidence} actions={acceptanceActions()} onEvidenceChange={vi.fn()} />);

    expect(screen.getByText("已请求变更")).toBeInTheDocument();
    expect(screen.getByText("Tighten the edge case")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "接受" })).not.toBeInTheDocument();
  });

  it("uses the backend Change Intake presentation before exposing the start action", async () => {
    const evidence = evidenceFixture();
    evidence.acceptance = acceptanceRecord("change_requested", "需要恢复已确认行为");
    const changePolicy = changeIntakeSystemPolicy();
    Reflect.deleteProperty(changePolicy.presentation.sections, "authority");
    changePolicy.presentation.sections.routes = ["实现修正", "当前需求变更", "转入待办", "拆分为新需求"];
    changePolicy.presentation.sections.stages = ["加载上下文", "澄清意图", "评估影响", "推荐路线", "用户确认", "生成后续对象", "固化记录"];
    const actions = acceptanceActions({
      getChangeIntakePolicy: vi.fn().mockResolvedValue(changePolicy),
      getPolicyAcknowledgementStatus: vi.fn().mockResolvedValue({
        acknowledged: false,
        policy: changePolicy,
        acknowledgement: null,
        presentation: changePolicy.presentation.reference,
        presentation_acknowledged: false,
        presentation_acknowledgement: null
      }),
      getChangeIntakeForAcceptance: vi.fn().mockResolvedValue(null)
    });

    render(<AcceptanceBar projectId="project_1" evidence={evidence} actions={actions} onEvidenceChange={vi.fn()} />);

    expect(await screen.findByText(changePolicy.presentation.sections.goal)).toBeInTheDocument();
    expect(screen.getByText("实现修正、当前需求变更、转入待办、拆分为新需求")).toBeInTheDocument();
    expect(screen.getByText("加载上下文、澄清意图、评估影响、推荐路线、用户确认、生成后续对象、固化记录")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "启动变更受理" })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "确认变更受理策略" }));
    await waitFor(() => expect(actions.acknowledgePolicy).toHaveBeenCalledWith(
      "project_1",
      {
        policy_id: changePolicy.policy_id,
        version: changePolicy.version,
        content_hash: changePolicy.content_hash
      }
    ));
    expect(actions.acknowledgePolicyPresentation).toHaveBeenCalledWith(
      "project_1",
      changePolicy.presentation.reference
    );
    expect(await screen.findByRole("button", { name: "启动变更受理" })).toBeEnabled();
  });

  it("continues an existing Change Intake without creating another session", async () => {
    const evidence = evidenceFixture();
    evidence.acceptance = acceptanceRecord("change_requested", "需要恢复已确认行为");
    const existing = changeIntakeView();
    const onOpenChangeIntake = vi.fn();
    const actions = acceptanceActions({
      getChangeIntakePolicy: vi.fn().mockResolvedValue(changeIntakeSystemPolicy()),
      getPolicyAcknowledgementStatus: vi.fn().mockResolvedValue(acknowledgedChangeIntakeStatus()),
      getChangeIntakeForAcceptance: vi.fn().mockResolvedValue(existing)
    });

    render(
      <AcceptanceBar
        projectId="project_1"
        evidence={evidence}
        actions={actions}
        onEvidenceChange={vi.fn()}
        onOpenChangeIntake={onOpenChangeIntake}
      />
    );

    fireEvent.click(await screen.findByRole("button", { name: "继续变更受理" }));
    expect(onOpenChangeIntake).toHaveBeenCalledWith(existing);
    expect(actions.startChangeIntake).not.toHaveBeenCalled();
  });

  it("marks an acceptance record with invalid projection integrity as blocked", () => {
    const evidence = evidenceFixture();
    evidence.acceptance = acceptanceRecord("accepted");
    evidence.acceptance_integrity = {
      status: "invalid",
      reason: "Acceptance record hash mismatch",
      artifact: null
    };

    render(
      <AcceptanceBar
        projectId="project_1"
        evidence={evidence}
        actions={acceptanceActions()}
        onEvidenceChange={vi.fn()}
      />
    );

    expect(screen.getByText("验收记录完整性异常")).toBeInTheDocument();
    expect(screen.getByText("Acceptance record hash mismatch")).toBeInTheDocument();
  });

  it("hides decisions when evidence is stale or incomplete", () => {
    const evidence = evidenceFixture();
    evidence.bindings.current = false;

    render(<AcceptanceBar projectId="project_1" evidence={evidence} actions={acceptanceActions()} onEvidenceChange={vi.fn()} />);

    expect(screen.getByText("验收已锁定")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "接受" })).not.toBeInTheDocument();
  });

  it("does not submit when refreshed authority integrity is incomplete", async () => {
    const evidence = evidenceFixture();
    const refreshed = evidenceFixture();
    refreshed.bindings.execution_authority_integrity = false;
    const actions = acceptanceActions({ getTaskEvidence: vi.fn().mockResolvedValue(refreshed) });

    render(
      <AcceptanceBar
        projectId="project_1"
        evidence={evidence}
        actions={actions}
        onEvidenceChange={vi.fn()}
      />
    );
    fireEvent.click(screen.getByRole("button", { name: "接受" }));

    await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent(
      "证据状态已经变化，验收已锁定。"
    ));
    expect(actions.recordAcceptance).not.toHaveBeenCalled();
  });

  it("restores an acceptance discovered during the pre-submit refresh", async () => {
    const evidence = evidenceFixture();
    const refreshed = evidenceFixture();
    refreshed.acceptance = acceptanceRecord("change_requested", "Already recorded");
    const actions = acceptanceActions({ getTaskEvidence: vi.fn().mockResolvedValue(refreshed) });
    const onEvidenceChange = vi.fn();

    render(
      <AcceptanceBar
        projectId="project_1"
        evidence={evidence}
        actions={actions}
        onEvidenceChange={onEvidenceChange}
      />
    );
    fireEvent.click(screen.getByRole("button", { name: "接受" }));

    await waitFor(() => expect(onEvidenceChange).toHaveBeenCalledWith(refreshed));
    expect(actions.recordAcceptance).not.toHaveBeenCalled();
  });

  it("ignores an old acceptance result after the selected task changes", async () => {
    let resolveRecord: (record: AcceptanceRecord) => void = () => undefined;
    const pendingRecord = new Promise<AcceptanceRecord>((resolve) => {
      resolveRecord = resolve;
    });
    const first = evidenceFixture();
    const second = evidenceFixture();
    second.task = { ...second.task, id: "task_2" };
    second.run = second.run ? { ...second.run, id: "run_2" } : null;
    const actions = acceptanceActions({ recordAcceptance: vi.fn().mockReturnValue(pendingRecord) });
    const onEvidenceChange = vi.fn();
    const { rerender } = render(
      <AcceptanceBar
        projectId="project_1"
        evidence={first}
        actions={actions}
        onEvidenceChange={onEvidenceChange}
      />
    );
    fireEvent.click(screen.getByRole("button", { name: "接受" }));
    await waitFor(() => expect(actions.recordAcceptance).toHaveBeenCalled());

    rerender(
      <AcceptanceBar
        projectId="project_1"
        evidence={second}
        actions={actions}
        onEvidenceChange={onEvidenceChange}
      />
    );
    resolveRecord(acceptanceRecord("accepted"));

    await waitFor(() => expect(actions.recordAcceptance).toHaveBeenCalledTimes(1));
    expect(onEvidenceChange).not.toHaveBeenCalled();
  });

  it("resets busy and composer state when the selected task changes", async () => {
    let resolveEvidence: (evidence: TaskEvidence) => void = () => undefined;
    const pendingEvidence = new Promise<TaskEvidence>((resolve) => {
      resolveEvidence = resolve;
    });
    const first = evidenceFixture();
    const second = evidenceFixture();
    second.task = { ...second.task, id: "task_2" };
    second.run = second.run ? { ...second.run, id: "run_2" } : null;
    const actions = acceptanceActions({ getTaskEvidence: vi.fn().mockReturnValue(pendingEvidence) });
    const { rerender } = render(
      <AcceptanceBar
        projectId="project_1"
        evidence={first}
        actions={actions}
        onEvidenceChange={vi.fn()}
      />
    );
    fireEvent.click(screen.getByRole("button", { name: "请求变更" }));
    fireEvent.change(screen.getByLabelText("变更原因"), {
      target: { value: "Old task reason" }
    });
    fireEvent.click(screen.getByRole("button", { name: "提交变更请求" }));

    rerender(
      <AcceptanceBar
        projectId="project_1"
        evidence={second}
        actions={actions}
        onEvidenceChange={vi.fn()}
      />
    );

    await waitFor(() => expect(screen.getByRole("button", { name: "接受" })).toBeEnabled());
    expect(screen.queryByLabelText("变更原因")).not.toBeInTheDocument();
    resolveEvidence(first);
  });
});

function acceptanceActions(overrides: Partial<AcceptanceActions> = {}): AcceptanceActions {
  return {
    getTaskEvidence: vi.fn().mockResolvedValue(evidenceFixture()),
    getAcceptancePolicy: vi.fn().mockResolvedValue(acceptanceSystemPolicy()),
    getChangeIntakePolicy: vi.fn().mockResolvedValue(changeIntakeSystemPolicy()),
    getPolicyAcknowledgementStatus: vi.fn().mockResolvedValue(acknowledgedChangeIntakeStatus()),
    getChangeIntakeForAcceptance: vi.fn().mockResolvedValue(null),
    startChangeIntake: vi.fn().mockResolvedValue(changeIntakeView()),
    acknowledgePolicy: vi.fn().mockResolvedValue({ id: "ack_1" }),
    acknowledgePolicyPresentation: vi.fn().mockResolvedValue({ id: "presentation_ack_1" }),
    recordAcceptance: vi.fn().mockResolvedValue(acceptanceRecord("accepted")),
    ...overrides
  } as AcceptanceActions;
}

function changeIntakeSystemPolicy(): SystemLoopPolicy {
  return {
    policy_id: "system.change-intake",
    version: "1.0.0",
    content_hash: "change-policy-hash",
    contract_path: "docs/contracts/CHANGE_INTAKE_LOOP_CONTRACT_V1.json",
    allow_project_execution: false,
    presentation: {
      reference: {
        policy_id: "system.change-intake",
        policy_version: "1.0.0",
        policy_hash: "change-policy-hash",
        locale: "zh-CN",
        presentation_version: "1.0.0",
        presentation_hash: "change-presentation-hash"
      },
      sections: {
        title: "变更受理循环合同",
        goal: "先澄清变更意图，再由用户确认后续路线。",
        authority: ["只允许写入受控规划对象"],
        confirmations: ["用户明确确认变更路线"],
        forbidden_operations: ["不得修改产品文件", "不得启动任务"]
      }
    }
  };
}

function acknowledgedChangeIntakeStatus() {
  const policy = changeIntakeSystemPolicy();
  return {
    acknowledged: true,
    policy,
    acknowledgement: { id: "change_ack_1", project_id: "project_1", policy },
    presentation: policy.presentation.reference,
    presentation_acknowledged: true,
    presentation_acknowledgement: {
      id: "change_presentation_ack_1",
      project_id: "project_1",
      presentation: policy.presentation.reference
    }
  };
}

function changeIntakeView() {
  const policy = changeIntakeSystemPolicy();
  return {
    session: {
      id: "intake_1",
      project_id: "project_1",
      demand_id: "demand_1",
      acceptance_id: "acceptance_1",
      run_id: "run_1",
      task_id: "task_1",
      loop_contract_id: "contract_1",
      source_snapshot_id: "snapshot_1",
      restarts_session_id: null,
      policy,
      policy_acknowledgement_id: "change_ack_1",
      presentation: policy.presentation.reference,
      presentation_acknowledgement_id: "change_presentation_ack_1",
      status: "clarifying" as const,
      resume_status: null,
      stage: "clarify_intent" as const,
      context_hash: "context-hash",
      clarification: {},
      current_proposal_id: null,
      selected_route: null,
      current_delivery_disposition: null,
      blocked_reason: null,
      state_revision: 1,
      draft_path: ".ai-dev/change-intake/demand_1/intake_1/draft.md",
      created_at: "2026-07-14 09:00:00",
      updated_at: "2026-07-14 09:00:00",
      completed_at: null
    },
    questions: [],
    interactions: [],
    current_proposal: null,
    confirmation: null,
    materialization_intent: null,
    record: null,
    integrity: { context_current: true, record_current: false },
    execution_allowed: false as const
  };
}

function acceptanceSystemPolicy(): SystemLoopPolicy {
  return {
    policy_id: "system.acceptance",
    version: "1.0.0",
    content_hash: "acceptance-hash",
    contract_path: "docs/contracts/ACCEPTANCE_LOOP_CONTRACT_V1.json",
    allow_project_execution: false,
    presentation: {
      reference: acceptancePresentationReference,
      sections: {
        title: "验收循环合同",
        goal: "展示完整且经过独立检查的证据，并记录用户明确的接受或请求变更决定。",
        authority: ["仅允许规划读取和规划写入", "禁止项目执行"],
        confirmations: ["查看完整证据", "由用户明确选择接受或请求变更"],
        forbidden_operations: ["不得修改产品文件", "不得启动任务"]
      }
    }
  };
}

function acceptanceRecord(
  decision: AcceptanceRecord["decision"],
  reason: string | null = null
): AcceptanceRecord {
  return {
    id: "acceptance_1",
    project_id: "project_1",
    demand_id: "demand_1",
    task_id: "task_1",
    run_id: "run_1",
    policy: { policy_id: "system.acceptance", version: "1.0.0", content_hash: "acceptance-hash" },
    policy_acknowledgement_id: "ack_1",
    presentation: acceptancePresentationReference,
    presentation_acknowledgement_id: "presentation_ack_1",
    decision,
    reason,
    source_snapshot_id: "snapshot_1",
    source_snapshot_hash: "snapshot-hash",
    task_context_hash: "task-context-hash",
    loop_contract_id: "contract_1",
    loop_contract_hash: "contract-hash",
    evidence_manifest_hash: "manifest-hash",
    change_summary_hash: "change-hash",
    reviewer_result_hash: "reviewer-hash",
    knowledge_candidate_id: decision === "accepted" ? "knowledge_1" : null,
    record_path: ".ai-dev/acceptance/demand_1/acceptance_1.md",
    record_hash: "record-hash",
    created_at: "2026-07-13 10:02:00"
  };
}
