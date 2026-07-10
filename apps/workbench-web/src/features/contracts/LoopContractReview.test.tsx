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
        onConfirm={onConfirm}
        onRun={vi.fn()}
      />
    );

    expect(screen.getByRole("button", { name: "Run task" })).toBeDisabled();
    expect(screen.getByText("Routine implementation details")).toBeInTheDocument();
    expect(screen.getByText("Frozen Source of Truth")).toBeInTheDocument();
    expect(screen.getByText("Success criteria pass")).toBeInTheDocument();
    expect(screen.getByText("Boundary is exceeded")).toBeInTheDocument();
    expect(screen.getByText("Scope must change")).toBeInTheDocument();
    expect(screen.getByText("Ready for acceptance")).toBeInTheDocument();
    expect(screen.getByText((_, node) => node?.tagName === "CODE" && Boolean(node.textContent?.includes("bounded_automatic_repair")))).toBeInTheDocument();
    expect(screen.getByText("3600s")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Confirm task contract" }));
    expect(onConfirm).toHaveBeenCalledWith("contract_1");

    rerender(
      <LoopContractReview
        contracts={[contract("confirmed")]}
        submitting={false}
        onConfirm={onConfirm}
        onRun={vi.fn()}
      />
    );
    expect(screen.getByRole("button", { name: "Run task" })).toBeEnabled();
    expect(screen.queryByRole("button", { name: "Confirm task contract" })).not.toBeInTheDocument();
  });
});
