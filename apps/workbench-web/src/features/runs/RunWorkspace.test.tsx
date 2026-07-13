import { act, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type {
  LoopContractReview,
  RunSummary,
  TaskEvidence
} from "../../api/client";
import { RunWorkspace } from "./RunWorkspace";
import { useTaskExecution, type TaskExecutionApi } from "./useTaskExecution";
import { useRunEventStream } from "./useRunEventStream";

vi.mock("./useRunEventStream", () => ({
  useRunEventStream: vi.fn()
}));

const mockedUseRunEventStream = vi.mocked(useRunEventStream);

function contract(): LoopContractReview {
  return {
    id: "contract_1",
    task_id: "task_1",
    task_title: "Implement the vertical slice marker",
    task_body: "Update only the confirmed README marker.",
    status: "confirmed",
    source_snapshot_id: "snapshot_1",
    source_snapshot_hash: "snapshot-hash",
    task_context_hash: "task-context-hash",
    execution_authorized: true,
    terms: {
      loop_type: "task_development",
      goal: "Close the bounded task loop",
      inputs: ["Frozen Source of Truth"],
      allowed_actions: ["Modify bounded project files"],
      forbidden_actions: ["Expand scope"],
      success_criteria: ["README contains the accepted completion marker"],
      stop_conditions: ["All checks pass"],
      violation_conditions: ["Contract boundary changes"],
      retry_policy: { mode: "bounded_automatic_repair" },
      human_decision_points: ["Scope must change"],
      evidence_required: ["Verification command results"],
      downstream_effects: ["Ready for acceptance"],
      decision_boundary: {
        allows_execution: true,
        autonomous_decisions: ["Routine implementation order"],
        requires_human: ["Architecture expansion"],
        forbidden_actions: ["Self-confirm completion"]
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

function run(status: RunSummary["status"] = "running"): RunSummary {
  return {
    id: "run_1",
    task_id: "task_1",
    demand_id: "demand_1",
    project_id: "project_1",
    loop_contract_id: "contract_1",
    source_snapshot_id: "snapshot_1",
    source_snapshot_hash: "snapshot-hash",
    task_context_hash: "task-context-hash",
    adapter_kind: "codex_cli",
    status,
    stage: status === "passed" ? "run_passed" : "execution_started",
    attempt: 1,
    cancellation_requested_at: null,
    started_at: "2026-07-13 10:00:00",
    finished_at: status === "running" ? null : "2026-07-13 10:01:00",
    stop_reason: status === "blocked" ? "Decision boundary exceeded" : null
  };
}

function evidence(status: RunSummary["status"] = "passed"): TaskEvidence {
  return {
    task: {
      id: "task_1",
      title: "Implement the vertical slice marker",
      body: "Update only the confirmed README marker.",
      status: status === "passed" ? "passed" : status
    },
    demand: {
      id: "demand_1",
      title: "Close one task loop",
      status: status === "passed" ? "awaiting_acceptance" : status
    },
    run: {
      id: "run_1",
      status,
      attempt: 1,
      adapter_kind: "codex_cli",
      loop_contract_id: "contract_1",
      source_snapshot_id: "snapshot_1",
      source_snapshot_hash: "snapshot-hash",
      task_context_hash: "task-context-hash",
      started_at: "2026-07-13 10:00:00",
      finished_at: status === "running" ? null : "2026-07-13 10:01:00",
      stop_reason: status === "blocked" ? "Decision boundary exceeded" : null
    },
    bindings: {
      current: true,
      source_of_truth_integrity: true,
      execution_authority_integrity: true,
      snapshot_id: "snapshot_1",
      snapshot_hash: "snapshot-hash",
      snapshot_hash_matches: true,
      loop_contract_id: "contract_1",
      loop_contract_hash: "contract-hash",
      contract_binding_matches: true,
      run_binding_matches: true,
      task_context_hash: "task-context-hash",
      task_context_matches: true
    },
    completion_integrity: {
      status: status === "passed" ? "valid" : "not_available",
      reason: null
    },
    iterations: [
      {
        id: "iteration_1",
        sequence: 1,
        status: "completed",
        observed_state_hash: "state-hash",
        result: {
          summary: "Updated the authorized README file",
          change_summary: "README.md now contains the accepted vertical slice marker",
          changed_files: ["README.md"]
        },
        verification: {
          status: "passed",
          summary: "cargo test passed"
        },
        reviewer: {
          status: "approved",
          summary: "The implementation satisfies the contract"
        },
        disposition: status === "passed" ? "passed" : null
      }
    ],
    evidence_items: [
      {
        id: "evidence_1",
        kind: "verification_command",
        title: "Verification command: cargo test",
        status: "passed",
        command: "cargo test",
        artifact_path: ".ai-dev/evidence/task_1/run_1/test-output.md",
        summary: "cargo test finished with status passed",
        metadata: {}
      }
    ],
    artifacts: [
      {
        kind: "change_summary",
        path: ".ai-dev/changes/task_1/run_1/change-summary.md",
        expected_hash: "change-hash",
        actual_hash: "change-hash",
        integrity: "valid",
        content: "README.md now contains the accepted vertical slice marker",
        content_truncated: false
      }
    ],
    acceptance_policy: {
      policy_id: "system.acceptance",
      version: "1.0.0",
      content_hash: "acceptance-hash",
      acknowledged: false,
      acknowledgement_id: null
    },
    acceptance: null,
    acceptance_integrity: { status: "not_available", reason: null, artifact: null },
    knowledge_candidate: null,
    knowledge_candidate_integrity: { status: "not_available", reason: null, artifact: null },
    feedback: null
  };
}

function workspaceProps(overrides: Partial<Parameters<typeof RunWorkspace>[0]> = {}) {
  return {
    contract: contract(),
    run: run(),
    evidence: null,
    events: [
      { id: 1, event: "planning_started", data: { sequence: 1 } },
      { id: 2, event: "codex_jsonl", data: { type: "turn.started" } },
      { id: 3, event: "execution_completed", data: { sequence: 1 } },
      { id: 4, event: "checker_jsonl", data: { type: "turn.started" } }
    ],
    streamStatus: "open" as const,
    starting: false,
    cancelling: false,
    error: null,
    onStart: vi.fn(),
    onCancel: vi.fn(),
    ...overrides
  };
}

describe("RunWorkspace", () => {
  it("maps persisted events onto fixed execution stages", () => {
    render(<RunWorkspace {...workspaceProps()} />);

    const stages = screen.getByRole("list", { name: "Run stages" });
    expect(screen.getByRole("listitem", { name: "Planning complete" })).toHaveAttribute(
      "data-state",
      "complete"
    );
    expect(screen.getByRole("listitem", { name: "Execution complete" })).toHaveAttribute(
      "data-state",
      "complete"
    );
    expect(screen.getByRole("listitem", { name: "Verification pending" })).toHaveAttribute(
      "data-state",
      "pending"
    );
    expect(withinStageLabels(stages)).toEqual([
      "Planning",
      "Execution",
      "Verification",
      "Review",
      "Evidence"
    ]);
  });

  it("shows high-signal events by default and expands Maker and Checker rows", () => {
    render(<RunWorkspace {...workspaceProps()} />);

    expect(screen.getByText("Planning started")).toBeInTheDocument();
    expect(screen.getByText("Execution completed")).toBeInTheDocument();
    expect(screen.queryByText('"turn.started"')).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Expand Maker event 2" }));
    expect(screen.getAllByText(/turn.started/)).toHaveLength(1);
    fireEvent.click(screen.getByRole("button", { name: "Expand Checker event 4" }));
    expect(screen.getAllByText(/turn.started/)).toHaveLength(2);
    expect(screen.getByRole("region", { name: "Run controls" })).toHaveClass("run-control-bar");
  });

  it("offers cancel only for active runs and invokes it once", () => {
    const onCancel = vi.fn();
    const { rerender } = render(<RunWorkspace {...workspaceProps({ onCancel })} />);

    fireEvent.click(screen.getByRole("button", { name: "Cancel run" }));
    expect(onCancel).toHaveBeenCalledTimes(1);

    rerender(<RunWorkspace {...workspaceProps({ run: run("passed"), evidence: evidence() })} />);
    expect(screen.queryByRole("button", { name: "Cancel run" })).not.toBeInTheDocument();
  });

  it("shows passed evidence and leaves final decisions to the acceptance surface", () => {
    render(<RunWorkspace {...workspaceProps({ run: run("passed"), evidence: evidence() })} />);

    expect(screen.getByText("Ready for acceptance")).toBeInTheDocument();
    expect(screen.getByText("README.md now contains the accepted vertical slice marker")).toBeInTheDocument();
    expect(screen.getByText("cargo test passed")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Accept" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Request changes" })).not.toBeInTheDocument();
  });

  it("retains evidence for blocked, failed, and cancelled runs", () => {
    const { rerender } = render(
      <RunWorkspace {...workspaceProps({ run: run("blocked"), evidence: evidence("blocked") })} />
    );
    expect(screen.getByText("Evidence retained")).toBeInTheDocument();
    expect(screen.getByText("Verification command: cargo test")).toBeInTheDocument();

    for (const status of ["failed", "cancelled"] as const) {
      rerender(
        <RunWorkspace {...workspaceProps({ run: run(status), evidence: evidence(status) })} />
      );
      expect(screen.getByText("Evidence retained")).toBeInTheDocument();
      expect(screen.getByText("Verification command: cargo test")).toBeInTheDocument();
    }
  });

  it("renders restored run and evidence state before SSE reconnect completes", () => {
    render(
      <RunWorkspace
        {...workspaceProps({
          run: run("passed"),
          evidence: evidence(),
          events: [],
          streamStatus: "connecting"
        })}
      />
    );

    expect(screen.getByText("Run passed")).toBeInTheDocument();
    expect(screen.getByText("README.md now contains the accepted vertical slice marker")).toBeInTheDocument();
    expect(screen.getByText("Reconnecting to persisted events")).toBeInTheDocument();
  });

  it("restores active stages from the persisted run stage before SSE events arrive", () => {
    render(
      <RunWorkspace
        {...workspaceProps({
          run: { ...run("reviewing"), stage: "review_started" },
          evidence: null,
          events: [],
          streamStatus: "connecting"
        })}
      />
    );

    for (const stage of ["Planning", "Execution", "Verification"]) {
      expect(screen.getByRole("listitem", { name: `${stage} complete` })).toBeInTheDocument();
    }
    expect(screen.getByRole("listitem", { name: "Review current" })).toBeInTheDocument();
    expect(screen.getByRole("listitem", { name: "Evidence pending" })).toBeInTheDocument();
  });

  it("uses only the latest iteration when a repair retry starts", () => {
    render(
      <RunWorkspace
        {...workspaceProps({
          run: { ...run("running"), stage: "planning_started" },
          evidence: null,
          events: [
            { id: 1, event: "planning_completed", data: { sequence: 1 } },
            { id: 2, event: "execution_completed", data: { sequence: 1 } },
            { id: 3, event: "verification_completed", data: { sequence: 1 } },
            { id: 4, event: "review_completed", data: { sequence: 1 } },
            { id: 5, event: "planning_started", data: { sequence: 2 } }
          ]
        })}
      />
    );

    expect(screen.getByRole("listitem", { name: "Planning current" })).toBeInTheDocument();
    for (const stage of ["Execution", "Verification", "Review", "Evidence"]) {
      expect(screen.getByRole("listitem", { name: `${stage} pending` })).toBeInTheDocument();
    }
  });

  it("prefers the active persisted stage over evidence from a previous iteration", () => {
    render(
      <RunWorkspace
        {...workspaceProps({
          run: { ...run("running"), stage: "planning_started" },
          evidence: evidence("running"),
          events: [],
          streamStatus: "connecting"
        })}
      />
    );

    expect(screen.getByRole("listitem", { name: "Planning current" })).toBeInTheDocument();
    for (const stage of ["Execution", "Verification", "Review", "Evidence"]) {
      expect(screen.getByRole("listitem", { name: `${stage} pending` })).toBeInTheDocument();
    }
  });

  it("uses status text and icons for failed retained evidence", () => {
    const failedEvidence = evidence("failed");
    failedEvidence.evidence_items[0] = {
      ...failedEvidence.evidence_items[0],
      status: "failed",
      summary: "cargo test failed"
    };
    render(
      <RunWorkspace
        {...workspaceProps({ run: run("failed"), evidence: failedEvidence })}
      />
    );

    expect(screen.getByText("failed", { selector: ".evidence-item-status" })).toBeInTheDocument();
    expect(screen.getByText("cargo test failed")).toBeInTheDocument();
  });

  it("does not offer acceptance when passed evidence integrity is invalid", () => {
    const invalidEvidence = evidence();
    invalidEvidence.completion_integrity = {
      status: "invalid",
      reason: "Evidence manifest hash mismatch"
    };
    render(
      <RunWorkspace
        {...workspaceProps({ run: run("passed"), evidence: invalidEvidence, events: [] })}
      />
    );

    expect(screen.getByText("Evidence integrity issue")).toBeInTheDocument();
    expect(screen.queryByText("Ready for acceptance")).not.toBeInTheDocument();
    expect(screen.getByRole("listitem", { name: "Evidence pending" })).toBeInTheDocument();
    expect(screen.getByText("invalid", { selector: ".completion-integrity-status" })).toHaveClass(
      "invalid"
    );
  });

  it("does not reuse prior iteration progress for an unknown terminal stage", () => {
    render(
      <RunWorkspace
        {...workspaceProps({
          run: { ...run("failed"), stage: "run_failed" },
          evidence: evidence("failed"),
          events: []
        })}
      />
    );

    for (const stage of ["Planning", "Execution", "Verification", "Review", "Evidence"]) {
      expect(screen.getByRole("listitem", { name: `${stage} pending` })).toBeInTheDocument();
    }
  });

  it("keeps change summaries from every persisted iteration", () => {
    const iterativeEvidence = evidence("failed");
    iterativeEvidence.iterations = [
      {
        ...iterativeEvidence.iterations[0],
        id: "iteration_1",
        sequence: 1,
        result: { summary: "First attempt changed README" },
        reviewer: { status: "changes_requested", summary: "Marker was incomplete" },
        disposition: "repair"
      },
      {
        ...iterativeEvidence.iterations[0],
        id: "iteration_2",
        sequence: 2,
        result: { summary: "Second attempt completed the marker" },
        reviewer: { status: "approved", summary: "Marker is complete" },
        disposition: "passed"
      }
    ];
    render(
      <RunWorkspace
        {...workspaceProps({ run: run("failed"), evidence: iterativeEvidence })}
      />
    );

    expect(screen.getByText("First attempt changed README")).toBeInTheDocument();
    expect(screen.getByText("Marker was incomplete")).toBeInTheDocument();
    expect(screen.getByText("Second attempt completed the marker")).toBeInTheDocument();
    expect(screen.getByText("Marker is complete")).toBeInTheDocument();
  });
});

describe("useTaskExecution", () => {
  beforeEach(() => {
    mockedUseRunEventStream.mockReturnValue({
      events: [],
      cursor: 0,
      status: "idle",
      error: null
    });
  });

  it("restores the latest run and evidence before connecting the stream", async () => {
    const restoredEvidence = evidence();
    const restoredRun = run("passed");
    const api = executionApi({
      getTaskEvidence: vi.fn().mockResolvedValue(restoredEvidence),
      getRun: vi.fn().mockResolvedValue(restoredRun)
    });

    const { result } = renderHook(() => useTaskExecution("task_1", api));

    await waitFor(() => expect(result.current.run).toEqual(restoredRun));
    expect(result.current.evidence).toEqual(restoredEvidence);
    expect(api.getTaskEvidence).toHaveBeenCalledWith("task_1");
    expect(api.getRun).toHaveBeenCalledWith("run_1");
  });

  it("starts, refreshes terminal evidence, and cancels through the typed API", async () => {
    const activeRun = run("running");
    const terminalRun = run("passed");
    const api = executionApi({
      getTaskEvidence: vi.fn().mockResolvedValue({ ...evidence(), run: null }),
      startTaskRun: vi.fn().mockResolvedValue(activeRun),
      getRun: vi.fn().mockResolvedValue(terminalRun),
      cancelRun: vi.fn().mockResolvedValue(run("cancelled"))
    });
    let onEvent: ((event: { id: number | null; event: string; data: unknown }) => void) | undefined;
    mockedUseRunEventStream.mockImplementation((_runId, options) => {
      onEvent = options?.onEvent;
      return { events: [], cursor: 0, status: "open", error: null };
    });
    const { result } = renderHook(() => useTaskExecution("task_1", api));
    await waitFor(() => expect(result.current.loading).toBe(false));

    await result.current.start();
    expect(api.startTaskRun).toHaveBeenCalledWith("task_1");
    await waitFor(() => expect(result.current.run).toEqual(activeRun));
    await result.current.cancel();
    expect(api.cancelRun).toHaveBeenCalledWith("run_1");
    await waitFor(() => expect(api.getTaskEvidence).toHaveBeenCalledTimes(2));

    onEvent?.({ id: 9, event: "run_passed", data: {} });
    await waitFor(() => expect(api.getTaskEvidence).toHaveBeenCalledTimes(3));
  });

  it("cancels an active run only once across same-tick calls", async () => {
    let resolveCancel: (value: RunSummary) => void = () => undefined;
    const cancelRequest = new Promise<RunSummary>((resolve) => {
      resolveCancel = resolve;
    });
    const api = executionApi({
      getTaskEvidence: vi.fn().mockResolvedValue(evidence("running")),
      getRun: vi.fn().mockResolvedValue(run("running")),
      cancelRun: vi.fn().mockReturnValue(cancelRequest)
    });
    const { result } = renderHook(() => useTaskExecution("task_1", api));
    await waitFor(() => expect(result.current.run?.status).toBe("running"));

    const first = result.current.cancel();
    const second = result.current.cancel();
    expect(api.cancelRun).toHaveBeenCalledTimes(1);
    resolveCancel(run("cancelled"));
    await Promise.all([first, second]);
  });

  it("starts a task only once across same-tick calls", async () => {
    let resolveStart: (value: RunSummary) => void = () => undefined;
    const startRequest = new Promise<RunSummary>((resolve) => {
      resolveStart = resolve;
    });
    const api = executionApi({
      startTaskRun: vi.fn().mockReturnValue(startRequest)
    });
    const { result } = renderHook(() => useTaskExecution("task_1", api));
    await waitFor(() => expect(result.current.loading).toBe(false));

    const first = result.current.start();
    const second = result.current.start();
    expect(api.startTaskRun).toHaveBeenCalledTimes(1);
    resolveStart(run("running"));
    await Promise.all([first, second]);
  });

  it("clears busy state and ignores an old request error when the task changes", async () => {
    let rejectStart: (reason: Error) => void = () => undefined;
    const startRequest = new Promise<RunSummary>((_resolve, reject) => {
      rejectStart = reject;
    });
    const api = executionApi({
      startTaskRun: vi.fn().mockReturnValue(startRequest),
      getTaskEvidence: vi.fn().mockResolvedValue({ ...evidence(), run: null })
    });
    const { result, rerender } = renderHook(
      ({ taskId }) => useTaskExecution(taskId, api),
      { initialProps: { taskId: "task_1" } }
    );
    await waitFor(() => expect(result.current.loading).toBe(false));

    void result.current.start();
    await waitFor(() => expect(result.current.starting).toBe(true));
    rerender({ taskId: "task_2" });
    await waitFor(() => expect(result.current.starting).toBe(false));
    await act(async () => rejectStart(new Error("old task failed")));

    expect(result.current.error).toBeNull();
  });

  it("ignores an old request after switching away from and back to the same task", async () => {
    let rejectStart: (reason: Error) => void = () => undefined;
    const startRequest = new Promise<RunSummary>((_resolve, reject) => {
      rejectStart = reject;
    });
    const api = executionApi({
      startTaskRun: vi.fn().mockReturnValue(startRequest),
      getTaskEvidence: vi.fn().mockResolvedValue({ ...evidence(), run: null })
    });
    const { result, rerender } = renderHook(
      ({ taskId }) => useTaskExecution(taskId, api),
      { initialProps: { taskId: "task_1" } }
    );
    await waitFor(() => expect(result.current.loading).toBe(false));

    void result.current.start();
    rerender({ taskId: "task_2" });
    rerender({ taskId: "task_1" });
    await act(async () => rejectStart(new Error("stale task selection failed")));

    expect(result.current.error).toBeNull();
  });

  it("recovers a pending start after switching away from and back to the same task", async () => {
    let resolveStart: (value: RunSummary) => void = () => undefined;
    const startRequest = new Promise<RunSummary>((resolve) => {
      resolveStart = resolve;
    });
    const api = executionApi({
      startTaskRun: vi.fn().mockReturnValue(startRequest),
      getTaskEvidence: vi.fn().mockResolvedValue({ ...evidence(), run: null })
    });
    const { result, rerender } = renderHook(
      ({ taskId }) => useTaskExecution(taskId, api),
      { initialProps: { taskId: "task_1" } }
    );
    await waitFor(() => expect(result.current.loading).toBe(false));

    void result.current.start();
    rerender({ taskId: "task_2" });
    rerender({ taskId: "task_1" });
    resolveStart(run("running"));

    await waitFor(() => expect(result.current.run?.status).toBe("running"));
    expect(api.startTaskRun).toHaveBeenCalledTimes(1);
  });

  it("keeps the newest refresh when an older request finishes last", async () => {
    let releaseFirst: (value: TaskEvidence) => void = () => undefined;
    const firstEvidence = new Promise<TaskEvidence>((resolve) => {
      releaseFirst = resolve;
    });
    const api = executionApi({
      getTaskEvidence: vi
        .fn()
        .mockReturnValueOnce(firstEvidence)
        .mockResolvedValueOnce(evidence("passed")),
      getRun: vi
        .fn()
        .mockResolvedValueOnce(run("passed"))
        .mockResolvedValueOnce(run("running"))
    });
    const { result } = renderHook(() => useTaskExecution("task_1", api));

    await result.current.refresh();
    await waitFor(() => expect(result.current.run?.status).toBe("passed"));
    releaseFirst(evidence("running"));

    await waitFor(() => expect(api.getRun).toHaveBeenCalledTimes(2));
    expect(result.current.run?.status).toBe("passed");
    expect(result.current.evidence?.run?.status).toBe("passed");
  });

  it("ignores an older refresh error after a newer snapshot succeeds", async () => {
    let rejectFirst: (reason: Error) => void = () => undefined;
    const firstEvidence = new Promise<TaskEvidence>((_resolve, reject) => {
      rejectFirst = reject;
    });
    const api = executionApi({
      getTaskEvidence: vi
        .fn()
        .mockReturnValueOnce(firstEvidence)
        .mockResolvedValueOnce(evidence("passed")),
      getRun: vi.fn().mockResolvedValue(run("passed"))
    });
    const { result } = renderHook(() => useTaskExecution("task_1", api));

    await result.current.refresh();
    await waitFor(() => expect(result.current.run?.status).toBe("passed"));
    await act(async () => rejectFirst(new Error("stale refresh failed")));

    expect(result.current.error).toBeNull();
  });

  it("retries a snapshot when run and evidence statuses disagree", async () => {
    const api = executionApi({
      getTaskEvidence: vi
        .fn()
        .mockResolvedValueOnce(evidence("running"))
        .mockResolvedValueOnce(evidence("passed")),
      getRun: vi
        .fn()
        .mockResolvedValueOnce(run("passed"))
        .mockResolvedValueOnce(run("passed"))
    });
    const { result } = renderHook(() => useTaskExecution("task_1", api));

    await waitFor(() => expect(result.current.run?.status).toBe("passed"));
    expect(result.current.evidence?.run?.status).toBe("passed");
    expect(api.getTaskEvidence).toHaveBeenCalledTimes(2);
  });

  it("retries a terminal refresh and commits run and evidence together", async () => {
    const activeEvidence = evidence("running");
    const terminalEvidence = evidence("passed");
    let releaseRetry: (value: TaskEvidence) => void = () => undefined;
    const retryEvidence = new Promise<TaskEvidence>((resolve) => {
      releaseRetry = resolve;
    });
    const api = executionApi({
      getTaskEvidence: vi
        .fn()
        .mockResolvedValueOnce(activeEvidence)
        .mockResolvedValueOnce(terminalEvidence)
        .mockReturnValueOnce(retryEvidence),
      getRun: vi
        .fn()
        .mockResolvedValueOnce(run("running"))
        .mockRejectedValueOnce(new Error("transient read failure"))
        .mockResolvedValueOnce(run("passed"))
    });
    let onEvent: ((event: { id: number | null; event: string; data: unknown }) => void) | undefined;
    mockedUseRunEventStream.mockImplementation((_runId, options) => {
      onEvent = options?.onEvent;
      return { events: [], cursor: 0, status: "open", error: null };
    });
    const { result } = renderHook(() => useTaskExecution("task_1", api));
    await waitFor(() => expect(result.current.run?.status).toBe("running"));

    onEvent?.({ id: 9, event: "run_passed", data: {} });
    await waitFor(() => expect(api.getTaskEvidence).toHaveBeenCalledTimes(3));
    expect(result.current.run?.status).toBe("running");
    expect(result.current.evidence?.run?.status).toBe("running");
    releaseRetry(terminalEvidence);

    await waitFor(() => expect(result.current.run?.status).toBe("passed"));
    expect(result.current.evidence?.run?.status).toBe("passed");
  });

  it("updates evidence only for the currently selected task", async () => {
    const api = executionApi({
      getTaskEvidence: vi.fn().mockResolvedValue(evidence("running")),
      getRun: vi.fn().mockResolvedValue(run("running"))
    });
    const { result, rerender } = renderHook(
      ({ taskId }) => useTaskExecution(taskId, api),
      { initialProps: { taskId: "task_1" } }
    );
    await waitFor(() => expect(result.current.evidence?.task.id).toBe("task_1"));
    const accepted = evidence("passed");

    act(() => result.current.updateEvidence(accepted));
    expect(result.current.evidence).toEqual(accepted);

    rerender({ taskId: "task_2" });
    act(() => result.current.updateEvidence(accepted));
    expect(result.current.evidence).toBeNull();
  });
});

function withinStageLabels(stages: HTMLElement) {
  return Array.from(stages.querySelectorAll("[data-stage-label]")).map((node) => node.textContent);
}

function executionApi(overrides: Partial<TaskExecutionApi> = {}): TaskExecutionApi {
  return {
    startTaskRun: vi.fn().mockResolvedValue(run()),
    getRun: vi.fn().mockResolvedValue(run()),
    cancelRun: vi.fn().mockResolvedValue(run("cancelled")),
    getTaskEvidence: vi.fn().mockResolvedValue({ ...evidence(), run: null }),
    ...overrides
  };
}
