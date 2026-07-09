import { describe, expect, it, vi } from "vitest";
import { fetchHealth } from "./client";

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
});
