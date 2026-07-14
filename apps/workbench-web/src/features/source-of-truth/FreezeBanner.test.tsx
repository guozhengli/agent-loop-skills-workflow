import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FreezeBanner } from "./FreezeBanner";

describe("FreezeBanner", () => {
  it("requires an explicit user action before freezing the current draft", () => {
    const onFreeze = vi.fn();
    render(
      <FreezeBanner
        fileCount={7}
        freezeConfirmed={false}
        submitting={false}
        onFreeze={onFreeze}
      />
    );

    fireEvent.click(screen.getByRole("button", { name: "确认并冻结" }));

    expect(onFreeze).toHaveBeenCalledTimes(1);
    expect(screen.getByText(/7 个事实源文件/)).toBeInTheDocument();
  });
});
