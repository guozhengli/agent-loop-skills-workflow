import { describe, expect, it, vi } from "vitest";
import {
  captureWorkbenchToken,
  fetchHealth,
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
});
