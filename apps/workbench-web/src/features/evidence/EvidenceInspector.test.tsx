import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { TaskEvidence } from "../../api/client";
import { EvidenceInspector } from "./EvidenceInspector";

describe("EvidenceInspector", () => {
  it("renders bindings, evidence kinds, reviewer matrices, findings, and changed files", () => {
    render(<EvidenceInspector evidence={evidenceFixture()} />);

    expect(screen.getByText("绑定关系为当前版本")).toBeInTheDocument();
    expect(screen.getByText("cargo test --workspace")).toBeInTheDocument();
    expect(screen.getByText("Browser verification")).toBeInTheDocument();
    expect(screen.getByText("Criterion A")).toBeInTheDocument();
    expect(screen.getByText("Evidence A")).toBeInTheDocument();
    expect(screen.getByText("Fix the edge case")).toBeInTheDocument();
    expect(screen.getByText("src/actual.rs")).toBeInTheDocument();
  });

  it("将固定机器证据术语转换为中文展示", () => {
    const evidence = evidenceFixture();
    evidence.evidence_items = [
      {
        id: "summary_1",
        kind: "verification_summary",
        title: "Verification iteration 1",
        status: "passed",
        command: null,
        artifact_path: ".ai-dev/evidence/task_1/run_1/evidence.md",
        summary: "1 authorized verification command(s) passed; browser verification was not applicable",
        metadata: {}
      },
      {
        id: "browser_1",
        kind: "browser_verification",
        title: "Browser verification iteration 1",
        status: "passed",
        command: null,
        artifact_path: ".ai-dev/evidence/task_1/run_1/browser-check.md",
        summary: "Browser verification is not applicable to this backend-only change",
        metadata: {}
      }
    ];
    evidence.iterations[0].reviewer = {
      status: "approved",
      criterion_results: {
        "Required deterministic verification passes": true,
        "Required evidence and change summary are recorded": true
      },
      evidence_results: {
        "Browser and console evidence when UI is in scope": true,
        "Verification command results": true
      }
    };

    const { container } = render(<EvidenceInspector evidence={evidence} />);

    expect(screen.getByText("第 1 次验证")).toBeInTheDocument();
    expect(screen.getByText("本次变更仅涉及后端，不需要浏览器验证")).toBeInTheDocument();
    expect(screen.getByText("规定的确定性验证全部通过")).toBeInTheDocument();
    expect(screen.getByText("验证命令结果")).toBeInTheDocument();
    expect(container.textContent).not.toContain("authorized verification command");
    expect(container.textContent).not.toContain("Browser verification iteration");
  });

  it("为固定产物类型显示中文名称", () => {
    const evidence = evidenceFixture();
    evidence.artifacts[0] = {
      ...evidence.artifacts[0],
      kind: "browser_check"
    };

    render(<EvidenceInspector evidence={evidence} />);

    expect(screen.getByRole("button", { name: /浏览器验证.*产物完整有效/ })).toBeInTheDocument();
  });

  it.each([
    ["valid", "产物完整有效"],
    ["missing", "产物缺失"],
    ["hash_mismatch", "产物哈希不匹配"],
    ["invalid_path", "产物路径无效"]
  ])("renders %s artifact status with text", (integrity, label) => {
    const evidence = evidenceFixture();
    evidence.artifacts[0] = { ...evidence.artifacts[0], integrity };

    render(<EvidenceInspector evidence={evidence} />);

    expect(screen.getByRole("button", { name: new RegExp(label, "i") })).toBeInTheDocument();
  });

  it("opens selected Markdown and JSON artifact content without exposing absolute paths", () => {
    const evidence = evidenceFixture();
    evidence.artifacts.push({
      kind: "reviewer_json",
      path: ".ai-dev/evidence/task_1/run_1/reviewer.json",
      expected_hash: "reviewer-hash",
      actual_hash: "reviewer-hash",
      integrity: "valid",
      content: '{"status":"approved"}',
      content_truncated: false
    });

    render(<EvidenceInspector evidence={evidence} />);
    fireEvent.click(screen.getByRole("button", { name: /产物（reviewer_json）.*产物完整有效/i }));

    expect(screen.getByText(/"status": "approved"/)).toBeInTheDocument();
    expect(screen.getAllByText(".ai-dev/evidence/task_1/run_1/reviewer.json")).toHaveLength(2);
    expect(screen.queryByText(/Users\/ligz/)).not.toBeInTheDocument();
  });

  it("redacts an unexpected absolute artifact path", () => {
    const evidence = evidenceFixture();
    evidence.artifacts[0] = {
      ...evidence.artifacts[0],
      path: "/Users/ligz/private/project/.ai-dev/changes/secret.md",
      integrity: "invalid_path",
      content: null
    };

    render(<EvidenceInspector evidence={evidence} />);

    expect(screen.getAllByText("无效的产物路径").length).toBeGreaterThan(0);
    expect(screen.queryByText(/Users\/ligz/)).not.toBeInTheDocument();
  });

  it("never renders content from an invalid artifact path", () => {
    const evidence = evidenceFixture();
    evidence.artifacts[0] = {
      ...evidence.artifacts[0],
      path: ".ai-dev/../../private/secret.md",
      integrity: "invalid_path",
      content: "must never be exposed"
    };

    render(<EvidenceInspector evidence={evidence} />);

    expect(screen.queryByText("must never be exposed")).not.toBeInTheDocument();
    expect(screen.getAllByText("无效的产物路径").length).toBeGreaterThan(0);
  });

  it("resets the selected artifact when evidence changes", () => {
    const first = evidenceFixture();
    const second = evidenceFixture();
    second.artifacts = [{
      ...second.artifacts[0],
      kind: "reviewer",
      path: ".ai-dev/evidence/task_2/run_2/reviewer.md",
      content: "# Reviewer\n\nApproved second task."
    }];
    const { rerender } = render(<EvidenceInspector evidence={first} />);

    rerender(<EvidenceInspector evidence={second} />);

    expect(screen.getAllByText(".ai-dev/evidence/task_2/run_2/reviewer.md")).toHaveLength(2);
    expect(screen.getByText(/Approved second task/)).toBeInTheDocument();
  });
});

export function evidenceFixture(): TaskEvidence {
  return {
    task: { id: "task_1", title: "Implement feature", body: "Bound task", status: "passed" },
    demand: { id: "demand_1", title: "Feature demand", status: "awaiting_acceptance" },
    run: {
      id: "run_1",
      status: "passed",
      attempt: 1,
      adapter_kind: "codex_cli",
      loop_contract_id: "contract_1",
      source_snapshot_id: "snapshot_1",
      source_snapshot_hash: "snapshot-hash",
      task_context_hash: "task-context-hash",
      started_at: "2026-07-13 10:00:00",
      finished_at: "2026-07-13 10:01:00",
      stop_reason: null
    },
    bindings: {
      current: true,
      source_of_truth_integrity: true,
      execution_authority_integrity: true,
      snapshot_id: "snapshot_1",
      snapshot_hash: "snapshot-hash",
      snapshot_hash_matches: true,
      loop_contract_id: "contract_1",
      loop_contract_hash: "contract-hash",
      contract_binding_matches: true,
      run_binding_matches: true,
      task_context_hash: "task-context-hash",
      task_context_matches: true
    },
    completion_integrity: { status: "valid", reason: null },
    iterations: [
      {
        id: "iteration_1",
        sequence: 1,
        status: "completed",
        observed_state_hash: "state-hash",
        result: {
          summary: "Implemented feature A",
          change_summary: "Updated the bounded feature",
          changed_files: ["src/actual.rs"]
        },
        verification: {
          status: "passed",
          summary: "All verification passed",
          evidence: { browser: { status: "not_applicable" } }
        },
        reviewer: {
          status: "approved",
          summary: "Approved",
          criterion_results: { "Criterion A": true },
          evidence_results: { "Evidence A": true },
          finding_details: [
            {
              severity: "warning",
              criterion: "Criterion A",
              message: "Fix the edge case",
              evidence_refs: ["src/actual.rs"]
            }
          ]
        },
        disposition: "passed"
      }
    ],
    evidence_items: [
      {
        id: "command_1",
        kind: "verification_command",
        title: "Verification command",
        status: "passed",
        command: "cargo test --workspace",
        artifact_path: ".ai-dev/evidence/task_1/run_1/test-output.md",
        summary: "Tests passed",
        metadata: {}
      },
      {
        id: "browser_1",
        kind: "browser_verification",
        title: "Browser verification",
        status: "not_applicable",
        command: null,
        artifact_path: ".ai-dev/evidence/task_1/run_1/browser-check.md",
        summary: "Not applicable for backend-only task",
        metadata: {}
      }
    ],
    artifacts: [
      {
        kind: "change_summary",
        path: ".ai-dev/changes/task_1/run_1/change-summary.md",
        expected_hash: "change-hash",
        actual_hash: "change-hash",
        integrity: "valid",
        content: "# Change summary\n\nUpdated the bounded feature.",
        content_truncated: false
      }
    ],
    acceptance_policy: {
      policy_id: "system.acceptance",
      version: "1.0.0",
      content_hash: "acceptance-hash",
      acknowledged: true,
      acknowledgement_id: "ack_1",
      presentation: {
        policy_id: "system.acceptance",
        policy_version: "1.0.0",
        policy_hash: "acceptance-hash",
        locale: "zh-CN",
        presentation_version: "1.0.0",
        presentation_hash: "acceptance-presentation-hash"
      },
      presentation_acknowledged: true,
      presentation_acknowledgement_id: "presentation_ack_1"
    },
    acceptance: null,
    acceptance_integrity: { status: "not_available", reason: null, artifact: null },
    knowledge_candidate: null,
    knowledge_candidate_integrity: { status: "not_available", reason: null, artifact: null },
    feedback: null
  };
}
