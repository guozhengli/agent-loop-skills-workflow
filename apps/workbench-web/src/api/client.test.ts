import { describe, expect, it, vi } from "vitest";
import {
  acknowledgePolicy,
  acknowledgePolicyPresentation,
  authenticatedWorkbenchFetch,
  cancelRun,
  createProject,
  captureWorkbenchToken,
  confirmDiscoveryCheckpoint,
  confirmLoopContract,
  fetchHealth,
  fetchRunEventStream,
  getAcceptancePolicy,
  getLatestDiscovery,
  getPolicyAcknowledgementStatus,
  getRun,
  getSourceOfTruth,
  getTaskEvidence,
  listLoopContracts,
  listProjects,
  recordAcceptance,
  recordKnowledgeFeedback,
  startTaskRun,
  workbenchFetch,
  WORKBENCH_TOKEN_STORAGE_KEY
} from "./client";

describe("fetchHealth", () => {
  it("loads workbench API health status", async () => {
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({ status: "ok", service: "workbench-api" })
    });

    const result = await fetchHealth(fetchMock);

    expect(fetchMock).toHaveBeenCalledWith("/api/health");
    expect(result).toEqual({ status: "ok", service: "workbench-api" });
  });

  it("captures the startup token in session storage and removes it from the URL", () => {
    window.history.replaceState({}, "", "/?view=board#workbench_token=startup-token&panel=contract");

    captureWorkbenchToken();

    expect(window.sessionStorage.getItem(WORKBENCH_TOKEN_STORAGE_KEY)).toBe("startup-token");
    expect(window.location.search).toBe("?view=board");
    expect(window.location.hash).toBe("#panel=contract");
  });

  it("adds the workbench token only to state-changing requests", async () => {
    window.sessionStorage.setItem(WORKBENCH_TOKEN_STORAGE_KEY, "session-token");
    const fetchMock = vi.fn().mockResolvedValue({ ok: true });

    await workbenchFetch("/api/projects", { method: "POST" }, fetchMock);
    await workbenchFetch("/api/projects", { method: "GET" }, fetchMock);

    const writeHeaders = new Headers(fetchMock.mock.calls[0][1].headers);
    const readHeaders = new Headers(fetchMock.mock.calls[1][1].headers);
    expect(writeHeaders.get("X-Workbench-Token")).toBe("session-token");
    expect(readHeaders.has("X-Workbench-Token")).toBe(false);
  });

  it("loads projects through the typed JSON client", async () => {
    const projects = [{
      id: "project_1",
      name: "Demo",
      root_path: "/workspace/demo",
      ai_dev_path: "/workspace/demo/.ai-dev",
      status: "active"
    }];
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => projects
    });

    await expect(listProjects(fetchMock)).resolves.toEqual(projects);
    expect(fetchMock).toHaveBeenCalledWith("/api/projects", { method: "GET" });
  });

  it("serializes project creation and uses the authenticated client", async () => {
    window.sessionStorage.setItem(WORKBENCH_TOKEN_STORAGE_KEY, "session-token");
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({ id: "project_1" })
    });

    await createProject({ name: "Demo", root_path: "/workspace/demo" }, fetchMock);

    const [uri, init] = fetchMock.mock.calls[0];
    expect(uri).toBe("/api/projects");
    expect(init.method).toBe("POST");
    expect(new Headers(init.headers).get("X-Workbench-Token")).toBe("session-token");
    expect(JSON.parse(init.body)).toEqual({ name: "Demo", root_path: "/workspace/demo" });
  });

  it("treats a missing latest discovery session as an empty state", async () => {
    const fetchMock = vi.fn().mockResolvedValue({
      ok: false,
      status: 404,
      json: async () => ({ error: "resource not found" })
    });

    await expect(getLatestDiscovery("demand_1", fetchMock)).resolves.toBeNull();
  });

  it("uses authenticated gate routes for confirmations", async () => {
    window.sessionStorage.setItem(WORKBENCH_TOKEN_STORAGE_KEY, "session-token");
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({ status: "confirmed" })
    });

    await confirmDiscoveryCheckpoint(
      "discovery_1",
      "source_of_truth_freeze_confirmation",
      {
        subject_type: "source_of_truth_draft",
        subject_id: "demand_1",
        subject_hash: "displayed-hash"
      },
      fetchMock
    );
    await confirmLoopContract("contract_1", fetchMock);

    expect(fetchMock.mock.calls[0][0]).toBe(
      "/api/discovery-sessions/discovery_1/checkpoints/source_of_truth_freeze_confirmation/confirm"
    );
    expect(fetchMock.mock.calls[1][0]).toBe("/api/loop-contracts/contract_1/confirm");
    expect(new Headers(fetchMock.mock.calls[0][1].headers).get("X-Workbench-Token")).toBe(
      "session-token"
    );
    expect(JSON.parse(fetchMock.mock.calls[0][1].body)).toEqual({
      subject_type: "source_of_truth_draft",
      subject_id: "demand_1",
      subject_hash: "displayed-hash"
    });
  });

  it("loads Source of Truth and task contracts through typed read routes", async () => {
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => []
    });

    await getSourceOfTruth("demand_1", fetchMock);
    await listLoopContracts("demand_1", fetchMock);

    expect(fetchMock.mock.calls[0]).toEqual([
      "/api/demands/demand_1/source-of-truth",
      { method: "GET" }
    ]);
    expect(fetchMock.mock.calls[1]).toEqual([
      "/api/demands/demand_1/loop-contracts",
      { method: "GET" }
    ]);
  });

  it("serializes runtime, acceptance, and feedback commands", async () => {
    window.sessionStorage.setItem(WORKBENCH_TOKEN_STORAGE_KEY, "session-token");
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({ id: "response_1" })
    });
    const acceptancePolicy = {
      policy_id: "system.acceptance",
      version: "1.0.0",
      content_hash: "acceptance-hash"
    };
    const acceptancePresentation = {
      policy_id: "system.acceptance",
      policy_version: "1.0.0",
      policy_hash: "acceptance-hash",
      locale: "zh-CN",
      presentation_version: "1.0.0",
      presentation_hash: "presentation-hash"
    } as const;

    await startTaskRun("task_1", fetchMock);
    await cancelRun("run_1", fetchMock);
    await acknowledgePolicy("project_1", acceptancePolicy, fetchMock);
    await acknowledgePolicyPresentation("project_1", acceptancePresentation, fetchMock);
    await recordAcceptance("run_1", "accepted", undefined, fetchMock);
    await recordAcceptance("run_2", "change_requested", "Tighten the edge case", fetchMock);
    await recordKnowledgeFeedback("knowledge_1", 1, "Useful", fetchMock);

    expect(fetchMock.mock.calls.map(([uri]) => uri)).toEqual([
      "/api/tasks/task_1/runs",
      "/api/runs/run_1/cancel",
      "/api/projects/project_1/policy-acknowledgements",
      "/api/projects/project_1/policy-presentation-acknowledgements",
      "/api/runs/run_1/acceptance",
      "/api/runs/run_2/acceptance",
      "/api/knowledge-candidates/knowledge_1/feedback"
    ]);
    expect(fetchMock.mock.calls.map(([, init]) => JSON.parse(init.body))).toEqual([
      {},
      {},
      acceptancePolicy,
      acceptancePresentation,
      { decision: "accepted" },
      { decision: "change_requested", reason: "Tighten the edge case" },
      { value: 1, note: "Useful" }
    ]);
    for (const [, init] of fetchMock.mock.calls) {
      expect(new Headers(init.headers).get("X-Workbench-Token")).toBe("session-token");
    }
  });

  it("loads runtime and evidence reads without attaching the write token", async () => {
    window.sessionStorage.setItem(WORKBENCH_TOKEN_STORAGE_KEY, "session-token");
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({})
    });
    const acceptancePolicy = {
      policy_id: "system.acceptance",
      version: "1.0.0",
      content_hash: "acceptance-hash"
    };

    await getRun("run_1", fetchMock);
    await getTaskEvidence("task_1", fetchMock);
    await getAcceptancePolicy(fetchMock);
    await getPolicyAcknowledgementStatus("project_1", acceptancePolicy, fetchMock);

    expect(fetchMock.mock.calls.map(([uri]) => uri)).toEqual([
      "/api/runs/run_1",
      "/api/tasks/task_1/evidence",
      "/api/system-loop-policies/system.acceptance/versions/1.0.0?locale=zh-CN",
      "/api/projects/project_1/policy-acknowledgements?locale=zh-CN&policy_id=system.acceptance&version=1.0.0"
    ]);
    for (const [, init] of fetchMock.mock.calls) {
      expect(new Headers(init.headers).has("X-Workbench-Token")).toBe(false);
    }
  });

  it("authenticates SSE GET without putting the token in the stream URL", async () => {
    window.sessionStorage.setItem(WORKBENCH_TOKEN_STORAGE_KEY, "session-token");
    const fetchMock = vi.fn().mockResolvedValue({ ok: true, body: new ReadableStream() });

    await fetchRunEventStream("run_1", 17, undefined, fetchMock);

    const [uri, init] = fetchMock.mock.calls[0];
    expect(uri).toBe("/api/runs/run_1/events/stream?after_seq=17");
    expect(uri).not.toContain("session-token");
    expect(new Headers(init.headers).get("X-Workbench-Token")).toBe("session-token");
  });

  it("surfaces SSE authentication failures when no token is available", async () => {
    const fetchMock = vi.fn().mockResolvedValue({
      ok: false,
      status: 401,
      json: async () => ({ error: "browser command authentication required" })
    });

    await expect(fetchRunEventStream("run_1", 0, undefined, fetchMock)).rejects.toMatchObject({
      status: 401,
      message: "browser command authentication required"
    });
    const [uri, init] = fetchMock.mock.calls[0];
    expect(uri).toBe("/api/runs/run_1/events/stream?after_seq=0");
    expect(new Headers(init.headers).has("X-Workbench-Token")).toBe(false);
  });

  it("always uses the authenticated helper for explicit browser commands", async () => {
    window.sessionStorage.setItem(WORKBENCH_TOKEN_STORAGE_KEY, "session-token");
    const fetchMock = vi.fn().mockResolvedValue({ ok: true });

    await authenticatedWorkbenchFetch("/api/runs/run_1/events/stream", {}, fetchMock);

    expect(new Headers(fetchMock.mock.calls[0][1].headers).get("X-Workbench-Token")).toBe(
      "session-token"
    );
  });
});
