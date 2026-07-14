import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import {
  WorkbenchApiError,
  type KnowledgeCandidate,
  type KnowledgeFeedbackResult
} from "../../api/client";
import { KnowledgeCandidateCard } from "./KnowledgeCandidateCard";

describe("KnowledgeCandidateCard", () => {
  it("submits positive feedback once with an accessible icon button", async () => {
    const onFeedback = vi.fn().mockResolvedValue(feedbackResult(1));
    render(
      <KnowledgeCandidateCard candidate={candidate()} feedback={null} onFeedback={onFeedback} />
    );

    const useful = screen.getByRole("button", { name: "标记为有帮助" });
    expect(useful).toHaveAttribute("title", "标记为有帮助");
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

    fireEvent.click(screen.getByRole("button", { name: "标记为无帮助" }));
    await waitFor(() => expect(onFeedback).toHaveBeenCalledWith("knowledge_1", -1, undefined));
    await waitFor(() => expect(screen.getByText("无帮助")).toBeInTheDocument());
    expect(screen.getByText("已拒绝")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "标记为有帮助" })).not.toBeInTheDocument();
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

    expect(screen.getByText("有帮助")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "标记为无帮助" })).not.toBeInTheDocument();
  });

  it("does not expose an English backend error to the user", async () => {
    const onFeedback = vi.fn().mockRejectedValue(
      new WorkbenchApiError(409, "knowledge feedback already exists")
    );
    render(
      <KnowledgeCandidateCard candidate={candidate()} feedback={null} onFeedback={onFeedback} />
    );

    fireEvent.click(screen.getByRole("button", { name: "标记为有帮助" }));

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "当前状态已发生变化，请刷新后重试"
    );
    expect(screen.queryByText("knowledge feedback already exists")).not.toBeInTheDocument();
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
    fireEvent.click(screen.getByRole("button", { name: "标记为有帮助" }));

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
    expect(screen.queryByText("有帮助")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "标记为有帮助" })).toBeInTheDocument();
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
