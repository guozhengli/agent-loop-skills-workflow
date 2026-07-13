import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import type { AcceptanceRecord, TaskEvidence } from "../../api/client";
import { evidenceFixture } from "../evidence/evidenceTestFixture";
import { AcceptanceBar, type AcceptanceActions } from "./AcceptanceBar";

describe("AcceptanceBar", () => {
  it("shows only the exact policy acknowledgement gate before decisions", async () => {
    const evidence = evidenceFixture();
    evidence.acceptance_policy.acknowledged = false;
    evidence.acceptance_policy.acknowledgement_id = null;
    const actions = acceptanceActions();

    render(<AcceptanceBar projectId="project_1" evidence={evidence} actions={actions} onEvidenceChange={vi.fn()} />);

    expect(screen.getByText("system.acceptance@1.0.0")).toBeInTheDocument();
    expect(screen.getByText("acceptance-hash")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Accept" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Request changes" })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Acknowledge acceptance policy" }));

    await waitFor(() => expect(actions.acknowledgePolicy).toHaveBeenCalledWith(
      "project_1",
      evidence.acceptance_policy
    ));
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
    fireEvent.click(screen.getByRole("button", { name: "Accept" }));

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
    fireEvent.click(screen.getByRole("button", { name: "Accept" }));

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
    fireEvent.click(screen.getByRole("button", { name: "Request changes" }));
    const submit = screen.getByRole("button", { name: "Submit change request" });
    expect(submit).toBeDisabled();
    fireEvent.change(screen.getByLabelText("Change request reason"), {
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

    expect(screen.getByText("change_requested")).toBeInTheDocument();
    expect(screen.getByText("Tighten the edge case")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Accept" })).not.toBeInTheDocument();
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

    expect(screen.getByText("Acceptance integrity invalid")).toBeInTheDocument();
    expect(screen.getByText("Acceptance record hash mismatch")).toBeInTheDocument();
  });

  it("hides decisions when evidence is stale or incomplete", () => {
    const evidence = evidenceFixture();
    evidence.bindings.current = false;

    render(<AcceptanceBar projectId="project_1" evidence={evidence} actions={acceptanceActions()} onEvidenceChange={vi.fn()} />);

    expect(screen.getByText("Acceptance locked")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Accept" })).not.toBeInTheDocument();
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
    fireEvent.click(screen.getByRole("button", { name: "Accept" }));

    await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent(
      "Evidence changed; acceptance is locked."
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
    fireEvent.click(screen.getByRole("button", { name: "Accept" }));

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
    fireEvent.click(screen.getByRole("button", { name: "Accept" }));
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
    fireEvent.click(screen.getByRole("button", { name: "Request changes" }));
    fireEvent.change(screen.getByLabelText("Change request reason"), {
      target: { value: "Old task reason" }
    });
    fireEvent.click(screen.getByRole("button", { name: "Submit change request" }));

    rerender(
      <AcceptanceBar
        projectId="project_1"
        evidence={second}
        actions={actions}
        onEvidenceChange={vi.fn()}
      />
    );

    await waitFor(() => expect(screen.getByRole("button", { name: "Accept" })).toBeEnabled());
    expect(screen.queryByLabelText("Change request reason")).not.toBeInTheDocument();
    resolveEvidence(first);
  });
});

function acceptanceActions(overrides: Partial<AcceptanceActions> = {}): AcceptanceActions {
  return {
    getTaskEvidence: vi.fn().mockResolvedValue(evidenceFixture()),
    acknowledgePolicy: vi.fn().mockResolvedValue({ id: "ack_1" }),
    recordAcceptance: vi.fn().mockResolvedValue(acceptanceRecord("accepted")),
    ...overrides
  } as AcceptanceActions;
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
