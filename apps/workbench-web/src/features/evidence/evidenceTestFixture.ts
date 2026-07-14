import type { TaskEvidence } from "../../api/client";

export const acceptancePresentationReference = {
  policy_id: "system.acceptance",
  policy_version: "1.0.0",
  policy_hash: "acceptance-hash",
  locale: "zh-CN",
  presentation_version: "1.0.0",
  presentation_hash: "acceptance-presentation-hash"
} as const;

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
    iterations: [],
    evidence_items: [],
    artifacts: [],
    acceptance_policy: {
      policy_id: "system.acceptance",
      version: "1.0.0",
      content_hash: "acceptance-hash",
      acknowledged: true,
      acknowledgement_id: "ack_1",
      presentation: acceptancePresentationReference,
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
