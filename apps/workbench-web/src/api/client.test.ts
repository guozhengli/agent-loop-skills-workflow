import { describe, expect, it, vi } from "vitest";
import {
  createProject,
  captureWorkbenchToken,
  confirmDiscoveryCheckpoint,
  confirmLoopContract,
  fetchHealth,
  getLatestDiscovery,
  getSourceOfTruth,
  listLoopContracts,
  listProjects,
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
});
