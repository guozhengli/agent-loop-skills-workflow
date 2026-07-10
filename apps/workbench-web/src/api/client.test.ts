import { describe, expect, it, vi } from "vitest";
import {
  createProject,
  captureWorkbenchToken,
  fetchHealth,
  getLatestDiscovery,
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
});
