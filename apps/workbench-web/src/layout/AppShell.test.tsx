import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { AppShell } from "./AppShell";

describe("AppShell", () => {
  it("renders the project sidebar, active workspace, and inspector panel", () => {
    render(<AppShell />);

    expect(screen.getByRole("complementary", { name: "Projects" })).toBeInTheDocument();
    expect(screen.getByRole("main", { name: "Active demand workspace" })).toBeInTheDocument();
    expect(screen.getByRole("complementary", { name: "Source and evidence" })).toBeInTheDocument();
  });
});
