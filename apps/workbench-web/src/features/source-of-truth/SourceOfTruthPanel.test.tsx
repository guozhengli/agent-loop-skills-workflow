import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import type { SourceOfTruthView } from "../../api/client";
import { SourceOfTruthPanel } from "./SourceOfTruthPanel";

const source: SourceOfTruthView = {
  demand_id: "demand_1",
  mode: "draft",
  content_hash: "draft-hash",
  snapshot: null,
  files: [
    { name: "PRD.md", path: ".ai-dev/demands/demand_1/source-of-truth-draft/PRD.md", content: "# PRD\n\nProduct scope" },
    { name: "ARCHITECTURE.md", path: ".ai-dev/demands/demand_1/source-of-truth-draft/ARCHITECTURE.md", content: "# Architecture\n\nAxum and React" }
  ]
};

describe("SourceOfTruthPanel", () => {
  it("switches the preview across the fixed Source of Truth files", () => {
    render(<SourceOfTruthPanel source={source} />);

    expect(screen.getByText((_, node) => node?.tagName === "CODE" && Boolean(node.textContent?.includes("Product scope")))).toBeInTheDocument();
    fireEvent.click(screen.getByRole("tab", { name: "ARCHITECTURE.md" }));

    expect(screen.getByText((_, node) => node?.tagName === "CODE" && Boolean(node.textContent?.includes("Axum and React")))).toBeInTheDocument();
    expect(screen.getByText(source.files[1].path)).toBeInTheDocument();
  });
});
