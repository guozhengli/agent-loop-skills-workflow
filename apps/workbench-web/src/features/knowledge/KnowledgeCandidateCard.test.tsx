import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import type { KnowledgeCandidate, KnowledgeFeedbackResult } from "../../api/client";
import { KnowledgeCandidateCard } from "./KnowledgeCandidateCard";

describe("KnowledgeCandidateCard", () => {
  it("submits positive feedback once with an accessible icon button", async () => {
    const onFeedback = vi.fn().mockResolvedValue(feedbackResult(1));
    render(
      <KnowledgeCandidateCard candidate={candidate()} feedback={null} onFeedback={onFeedback} />
    );

    const useful = screen.getByRole("button", { name: "Mark knowledge useful" });
    expect(useful).toHaveAttribute("title", "Mark knowledge useful");
    fireEvent.click(useful);
    fireEvent.click(useful);

    await waitFor(() => expect(onFeedback).toHaveBeenCalledTimes(1));
    expect(onFeedback).toHaveBeenCalledWith("knowledge_1", 1, undefined);
  });

  it("supports negative feedback and becomes immutable after feedback", async () => {
    const onFeedback = vi.fn().mockResolvedValue(feedbackResult(-1));
    render(
      <KnowledgeCandidateCard candidate={candidate()} feedback={null} onFeedback={onFeedback} />
    );

    fireEvent.click(screen.getByRole("button", { name: "Mark knowledge not useful" }));
    await waitFor(() => expect(onFeedback).toHaveBeenCalledWith("knowledge_1", -1, undefined));
    await waitFor(() => expect(screen.getByText("Not useful")).toBeInTheDocument());
    expect(screen.getByText("rejected")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Mark knowledge useful" })).not.toBeInTheDocument();
  });

  it("restores immutable feedback supplied after reload", () => {
    const { rerender } = render(
      <KnowledgeCandidateCard candidate={candidate()} feedback={null} onFeedback={vi.fn()} />
    );

    rerender(
      <KnowledgeCandidateCard
        candidate={{ ...candidate(), status: "trusted" }}
        feedback={feedbackResult(1).feedback}
        onFeedback={vi.fn()}
      />
    );

    expect(screen.getByText("Useful")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Mark knowledge not useful" })).not.toBeInTheDocument();
  });

  it("ignores feedback returned for a previously selected candidate", async () => {
    let resolveFeedback: (result: KnowledgeFeedbackResult) => void = () => undefined;
    const pendingFeedback = new Promise<KnowledgeFeedbackResult>((resolve) => {
      resolveFeedback = resolve;
    });
    const onFeedback = vi.fn().mockReturnValue(pendingFeedback);
    const { rerender } = render(
      <KnowledgeCandidateCard candidate={candidate()} feedback={null} onFeedback={onFeedback} />
    );
    fireEvent.click(screen.getByRole("button", { name: "Mark knowledge useful" }));

    rerender(
      <KnowledgeCandidateCard
        candidate={{ ...candidate(), id: "knowledge_2", title: "Second candidate" }}
        feedback={null}
        onFeedback={onFeedback}
      />
    );
    resolveFeedback(feedbackResult(1));

    await waitFor(() => expect(onFeedback).toHaveBeenCalledTimes(1));
    expect(screen.getByText("Second candidate")).toBeInTheDocument();
    expect(screen.queryByText("Useful")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Mark knowledge useful" })).toBeInTheDocument();
  });
});

function candidate(): KnowledgeCandidate {
  return {
    id: "knowledge_1",
    project_id: "project_1",
    demand_id: "demand_1",
    task_id: "task_1",
    title: "Accepted learning",
    body: "Reusable bounded implementation guidance",
    status: "suggested",
    source_kind: "acceptance",
    usage_count: 0,
    metadata: {},
    created_at: "2026-07-13 10:03:00"
  };
}

function feedbackResult(value: -1 | 1): KnowledgeFeedbackResult {
  return {
    candidate: { ...candidate(), status: value === 1 ? "trusted" : "rejected" },
    feedback: {
      id: "feedback_1",
      knowledge_candidate_id: "knowledge_1",
      value,
      note: null,
      created_at: "2026-07-13 10:04:00"
    }
  };
}
