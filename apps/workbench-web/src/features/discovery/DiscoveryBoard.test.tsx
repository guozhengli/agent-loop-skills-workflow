import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { DiscoveryWorkbenchSnapshot } from "../../api/client";
import { DiscoveryBoard } from "./DiscoveryBoard";

describe("DiscoveryBoard", () => {
  it("marks Freeze as current while awaiting snapshot confirmation", () => {
    const snapshot = {
      session: { status: "awaiting_freeze_confirmation" },
      demand: { title: "Demand", raw_text: "Body" },
      domains: [],
      confirmations: {},
      readiness_gates: [],
      open_decision_count: 0,
      execution_allowed: false
    } as unknown as DiscoveryWorkbenchSnapshot;

    render(
      <DiscoveryBoard
        snapshot={snapshot}
        source={null}
        submitting={false}
        onFreeze={vi.fn()}
      />
    );

    expect(screen.getByText("冻结").closest(".stage")).toHaveClass("current");
    expect(screen.getByText("需求发现").closest(".stage")).toHaveClass("done");
  });
});
