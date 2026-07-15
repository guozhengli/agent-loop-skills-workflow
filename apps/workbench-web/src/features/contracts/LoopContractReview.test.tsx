import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { LoopContractReview as ContractReview } from "../../api/client";
import { LoopContractReview } from "./LoopContractReview";

function contract(status: "draft" | "confirmed"): ContractReview {
  return {
    id: "contract_1",
    task_id: "task_1",
    task_title: "Implement vertical slice",
    task_body: "Implement only the confirmed slice.",
    status,
    source_snapshot_id: "snapshot_1",
    source_snapshot_hash: "snapshot-hash",
    task_context_hash: "task-hash",
    execution_authorized: status === "confirmed",
    terms: {
      loop_type: "task_development",
      goal: "Complete the first vertical slice",
      inputs: ["Frozen Source of Truth"],
      allowed_actions: ["Modify bounded product files"],
      forbidden_actions: ["Expand product scope"],
      success_criteria: ["Verification passes"],
      stop_conditions: ["Success criteria pass"],
      violation_conditions: ["Boundary is exceeded"],
      retry_policy: { mode: "bounded_automatic_repair" },
      human_decision_points: ["Scope must change"],
      evidence_required: ["Verification results"],
      downstream_effects: ["Ready for acceptance"],
      decision_boundary: {
        allows_execution: true,
        autonomous_decisions: ["Routine implementation details"],
        requires_human: ["Architecture expansion"],
        forbidden_actions: ["Self-confirm contract"]
      },
      budgets: {
        max_attempts: 3,
        max_wall_clock_seconds: 3600,
        no_progress_attempts: 3,
        command_timeout_seconds: 300,
        max_output_bytes: 1048576,
        max_agent_turns: 20
      }
    }
  };
}

describe("LoopContractReview", () => {
  it("keeps Run disabled until the task contract is confirmed", () => {
    const onConfirm = vi.fn();
    const { rerender } = render(
      <LoopContractReview
        contracts={[contract("draft")]}
        submitting={false}
        onSelectTask={vi.fn()}
        onConfirm={onConfirm}
        onRun={vi.fn()}
      />
    );

    expect(screen.getByRole("button", { name: "运行任务" })).toBeDisabled();
    expect(screen.getByText("Routine implementation details")).toBeInTheDocument();
    expect(screen.getByText("Frozen Source of Truth")).toBeInTheDocument();
    expect(screen.getByText("Success criteria pass")).toBeInTheDocument();
    expect(screen.getByText("Boundary is exceeded")).toBeInTheDocument();
    expect(screen.getByText("Scope must change")).toBeInTheDocument();
    expect(screen.getByText("Ready for acceptance")).toBeInTheDocument();
    expect(screen.getByText("边界内自动修复")).toBeInTheDocument();
    expect(screen.getByText("3600s")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "确认任务循环合同" }));
    expect(onConfirm).toHaveBeenCalledWith("contract_1");

    rerender(
      <LoopContractReview
        contracts={[contract("confirmed")]}
        submitting={false}
        onSelectTask={vi.fn()}
        onConfirm={onConfirm}
        onRun={vi.fn()}
      />
    );
    expect(screen.getByRole("button", { name: "运行任务" })).toBeEnabled();
    expect(screen.queryByRole("button", { name: "确认任务循环合同" })).not.toBeInTheDocument();
  });

  it("将任务选择同步给 Workbench 以便回看旧运行和验收", () => {
    const oldContract = contract("confirmed");
    const replacement = {
      ...contract("draft"),
      id: "contract_2",
      task_id: "task_2",
      task_title: "修正实现偏差"
    };
    const onSelectTask = vi.fn();
    render(
      <LoopContractReview
        contracts={[oldContract, replacement]}
        preferredTaskId="task_2"
        submitting={false}
        onSelectTask={onSelectTask}
        onConfirm={vi.fn()}
        onRun={vi.fn()}
      />
    );

    fireEvent.click(screen.getByRole("button", { name: /01 Implement vertical slice/ }));

    expect(onSelectTask).toHaveBeenCalledWith("task_1");
  });
});
