import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { RunEventTimeline } from "./RunEventTimeline";

describe("RunEventTimeline", () => {
  it("将固定事件类型和机器状态显示为中文", () => {
    const { container } = render(
      <RunEventTimeline events={[
        { id: 1, event: "guard_authorized", data: { status: "authorized" } },
        { id: 2, event: "iteration_prepared", data: { sequence: 1 } },
        { id: 3, event: "iteration_disposition", data: { disposition: "passed" } }
      ]} />
    );

    expect(screen.getByText("已授权")).toBeInTheDocument();
    expect(screen.getByText("本次迭代已准备")).toBeInTheDocument();
    expect(screen.getByText("已通过")).toBeInTheDocument();
    expect(container.textContent).not.toContain("authorized");
    expect(container.textContent).not.toContain("iteration_prepared");
  });
});
