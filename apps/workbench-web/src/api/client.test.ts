import { describe, expect, it, vi } from "vitest";
import {
  analyzeChangeIntake,
  acknowledgePolicy,
  acknowledgePolicyPresentation,
  authenticatedWorkbenchFetch,
  cancelRun,
  cancelChangeIntake,
  confirmChangeIntakeRoute,
  createProject,
  captureWorkbenchToken,
  confirmDiscoveryCheckpoint,
  confirmLoopContract,
  fetchHealth,
  fetchRunEventStream,
  getAcceptancePolicy,
  getChangeIntake,
  getChangeIntakeForAcceptance,
  getChangeIntakePolicy,
  getLatestDiscovery,
  getPolicyAcknowledgementStatus,
  getRun,
  getSourceOfTruth,
  getTaskEvidence,
  isCurrentDemandRequest,
  listLoopContracts,
  listProjects,
  materializeChangeIntake,
  pauseChangeIntake,
  recordAcceptance,
  recordChangeIntakeInteraction,
  recordKnowledgeFeedback,
  resumeChangeIntake,
  retryChangeIntakeMaterialization,
  startChangeIntake,
  startTaskRun,
  submitManualChangeIntakeProposal,
  WorkbenchApiError,
  workbenchFetch,
  WORKBENCH_TOKEN_STORAGE_KEY
} from "./client";
import { localizedWorkbenchError } from "../localization/zh-CN";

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

  it("captures the startup token in session storage and removes it from the URL", () => {
    window.history.replaceState({}, "", "/?view=board#workbench_token=startup-token&panel=contract");

    captureWorkbenchToken();

    expect(window.sessionStorage.getItem(WORKBENCH_TOKEN_STORAGE_KEY)).toBe("startup-token");
    expect(window.location.search).toBe("?view=board");
    expect(window.location.hash).toBe("#panel=contract");
  });

  it("adds the workbench token only to state-changing requests", async () => {
    window.sessionStorage.setItem(WORKBENCH_TOKEN_STORAGE_KEY, "session-token");
    const fetchMock = vi.fn().mockResolvedValue({ ok: true });

    await workbenchFetch("/api/projects", { method: "POST" }, fetchMock);
    await workbenchFetch("/api/projects", { method: "GET" }, fetchMock);

    const writeHeaders = new Headers(fetchMock.mock.calls[0][1].headers);
    const readHeaders = new Headers(fetchMock.mock.calls[1][1].headers);
    expect(writeHeaders.get("X-Workbench-Token")).toBe("session-token");
    expect(readHeaders.has("X-Workbench-Token")).toBe(false);
  });

  it("loads projects through the typed JSON client", async () => {
    const projects = [{
      id: "project_1",
      name: "Demo",
      root_path: "/workspace/demo",
      ai_dev_path: "/workspace/demo/.ai-dev",
      status: "active"
    }];
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => projects
    });

    await expect(listProjects(fetchMock)).resolves.toEqual(projects);
    expect(fetchMock).toHaveBeenCalledWith("/api/projects", { method: "GET" });
  });

  it("serializes project creation and uses the authenticated client", async () => {
    window.sessionStorage.setItem(WORKBENCH_TOKEN_STORAGE_KEY, "session-token");
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({ id: "project_1" })
    });

    await createProject({ name: "Demo", root_path: "/workspace/demo" }, fetchMock);

    const [uri, init] = fetchMock.mock.calls[0];
    expect(uri).toBe("/api/projects");
    expect(init.method).toBe("POST");
    expect(new Headers(init.headers).get("X-Workbench-Token")).toBe("session-token");
    expect(JSON.parse(init.body)).toEqual({ name: "Demo", root_path: "/workspace/demo" });
  });

  it("treats a missing latest discovery session as an empty state", async () => {
    const fetchMock = vi.fn().mockResolvedValue({
      ok: false,
      status: 404,
      json: async () => ({ error: "resource not found" })
    });

    await expect(getLatestDiscovery("demand_1", fetchMock)).resolves.toBeNull();
  });

  it("uses authenticated gate routes for confirmations", async () => {
    window.sessionStorage.setItem(WORKBENCH_TOKEN_STORAGE_KEY, "session-token");
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({ status: "confirmed" })
    });

    await confirmDiscoveryCheckpoint(
      "discovery_1",
      "source_of_truth_freeze_confirmation",
      {
        subject_type: "source_of_truth_draft",
        subject_id: "demand_1",
        subject_hash: "displayed-hash"
      },
      fetchMock
    );
    await confirmLoopContract("contract_1", fetchMock);

    expect(fetchMock.mock.calls[0][0]).toBe(
      "/api/discovery-sessions/discovery_1/checkpoints/source_of_truth_freeze_confirmation/confirm"
    );
    expect(fetchMock.mock.calls[1][0]).toBe("/api/loop-contracts/contract_1/confirm");
    expect(new Headers(fetchMock.mock.calls[0][1].headers).get("X-Workbench-Token")).toBe(
      "session-token"
    );
    expect(JSON.parse(fetchMock.mock.calls[0][1].body)).toEqual({
      subject_type: "source_of_truth_draft",
      subject_id: "demand_1",
      subject_hash: "displayed-hash"
    });
  });

  it("loads Source of Truth and task contracts through typed read routes", async () => {
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => []
    });

    await getSourceOfTruth("demand_1", fetchMock);
    await listLoopContracts("demand_1", fetchMock);

    expect(fetchMock.mock.calls[0]).toEqual([
      "/api/demands/demand_1/source-of-truth",
      { method: "GET" }
    ]);
    expect(fetchMock.mock.calls[1]).toEqual([
      "/api/demands/demand_1/loop-contracts",
      { method: "GET" }
    ]);
  });

  it("serializes runtime, acceptance, and feedback commands", async () => {
    window.sessionStorage.setItem(WORKBENCH_TOKEN_STORAGE_KEY, "session-token");
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({ id: "response_1" })
    });
    const acceptancePolicy = {
      policy_id: "system.acceptance",
      version: "1.0.0",
      content_hash: "acceptance-hash"
    };
    const acceptancePresentation = {
      policy_id: "system.acceptance",
      policy_version: "1.0.0",
      policy_hash: "acceptance-hash",
      locale: "zh-CN",
      presentation_version: "1.0.0",
      presentation_hash: "presentation-hash"
    } as const;

    await startTaskRun("task_1", fetchMock);
    await cancelRun("run_1", fetchMock);
    await acknowledgePolicy("project_1", acceptancePolicy, fetchMock);
    await acknowledgePolicyPresentation("project_1", acceptancePresentation, fetchMock);
    await recordAcceptance("run_1", "accepted", undefined, fetchMock);
    await recordAcceptance("run_2", "change_requested", "Tighten the edge case", fetchMock);
    await recordKnowledgeFeedback("knowledge_1", 1, "Useful", fetchMock);

    expect(fetchMock.mock.calls.map(([uri]) => uri)).toEqual([
      "/api/tasks/task_1/runs",
      "/api/runs/run_1/cancel",
      "/api/projects/project_1/policy-acknowledgements",
      "/api/projects/project_1/policy-presentation-acknowledgements",
      "/api/runs/run_1/acceptance",
      "/api/runs/run_2/acceptance",
      "/api/knowledge-candidates/knowledge_1/feedback"
    ]);
    expect(fetchMock.mock.calls.map(([, init]) => JSON.parse(init.body))).toEqual([
      {},
      {},
      acceptancePolicy,
      acceptancePresentation,
      { decision: "accepted" },
      { decision: "change_requested", reason: "Tighten the edge case" },
      { value: 1, note: "Useful" }
    ]);
    for (const [, init] of fetchMock.mock.calls) {
      expect(new Headers(init.headers).get("X-Workbench-Token")).toBe("session-token");
    }
  });

  it("loads runtime and evidence reads without attaching the write token", async () => {
    window.sessionStorage.setItem(WORKBENCH_TOKEN_STORAGE_KEY, "session-token");
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({})
    });
    const acceptancePolicy = {
      policy_id: "system.acceptance",
      version: "1.0.0",
      content_hash: "acceptance-hash"
    };

    await getRun("run_1", fetchMock);
    await getTaskEvidence("task_1", fetchMock);
    await getAcceptancePolicy(fetchMock);
    await getPolicyAcknowledgementStatus("project_1", acceptancePolicy, fetchMock);

    expect(fetchMock.mock.calls.map(([uri]) => uri)).toEqual([
      "/api/runs/run_1",
      "/api/tasks/task_1/evidence",
      "/api/system-loop-policies/system.acceptance/versions/1.0.0?locale=zh-CN",
      "/api/projects/project_1/policy-acknowledgements?locale=zh-CN&policy_id=system.acceptance&version=1.0.0"
    ]);
    for (const [, init] of fetchMock.mock.calls) {
      expect(new Headers(init.headers).has("X-Workbench-Token")).toBe(false);
    }
  });

  it("authenticates SSE GET without putting the token in the stream URL", async () => {
    window.sessionStorage.setItem(WORKBENCH_TOKEN_STORAGE_KEY, "session-token");
    const fetchMock = vi.fn().mockResolvedValue({ ok: true, body: new ReadableStream() });

    await fetchRunEventStream("run_1", 17, undefined, fetchMock);

    const [uri, init] = fetchMock.mock.calls[0];
    expect(uri).toBe("/api/runs/run_1/events/stream?after_seq=17");
    expect(uri).not.toContain("session-token");
    expect(new Headers(init.headers).get("X-Workbench-Token")).toBe("session-token");
  });

  it("surfaces SSE authentication failures when no token is available", async () => {
    const fetchMock = vi.fn().mockResolvedValue({
      ok: false,
      status: 401,
      json: async () => ({ error: "browser command authentication required" })
    });

    await expect(fetchRunEventStream("run_1", 0, undefined, fetchMock)).rejects.toMatchObject({
      status: 401,
      message: "写入授权已失效，请从本地工作台入口重新打开页面",
      diagnostic: "browser command authentication required"
    });
    const [uri, init] = fetchMock.mock.calls[0];
    expect(uri).toBe("/api/runs/run_1/events/stream?after_seq=0");
    expect(new Headers(init.headers).has("X-Workbench-Token")).toBe(false);
  });

  it("always uses the authenticated helper for explicit browser commands", async () => {
    window.sessionStorage.setItem(WORKBENCH_TOKEN_STORAGE_KEY, "session-token");
    const fetchMock = vi.fn().mockResolvedValue({ ok: true });

    await authenticatedWorkbenchFetch("/api/runs/run_1/events/stream", {}, fetchMock);

    expect(new Headers(fetchMock.mock.calls[0][1].headers).get("X-Workbench-Token")).toBe(
      "session-token"
    );
  });

  it("loads the Chinese Change Intake policy with dual acknowledgement fields", async () => {
    const policy = {
      policy_id: "system.change-intake",
      version: "1.0.0",
      content_hash: "policy-hash",
      contract_path: "docs/contracts/CHANGE_INTAKE_LOOP_CONTRACT_V1.json",
      allow_project_execution: false,
      presentation: {
        reference: {
          policy_id: "system.change-intake",
          policy_version: "1.0.0",
          policy_hash: "policy-hash",
          locale: "zh-CN",
          presentation_version: "1.0.0",
          presentation_hash: "presentation-hash"
        },
        sections: {
          title: "变更受理循环",
          goal: "确认变更路线",
          authority: [],
          confirmations: [],
          forbidden_operations: []
        }
      }
    };
    const acknowledgement = {
      acknowledged: true,
      policy: {
        policy_id: "system.change-intake",
        version: "1.0.0",
        content_hash: "policy-hash"
      },
      acknowledgement: { id: "ack_1" },
      presentation: policy.presentation.reference,
      presentation_acknowledged: true,
      presentation_acknowledgement: { id: "presentation_ack_1" }
    };
    const fetchMock = vi.fn()
      .mockResolvedValueOnce({ ok: true, json: async () => policy })
      .mockResolvedValueOnce({ ok: true, json: async () => acknowledgement });

    await expect(getChangeIntakePolicy(fetchMock)).resolves.toEqual(policy);
    await expect(getPolicyAcknowledgementStatus(
      "project_1",
      policy,
      fetchMock
    )).resolves.toEqual(acknowledgement);

    expect(fetchMock.mock.calls[0][0]).toBe(
      "/api/system-loop-policies/system.change-intake/versions/1.0.0?locale=zh-CN"
    );
    expect(fetchMock.mock.calls[1][0]).toBe(
      "/api/projects/project_1/policy-acknowledgements?locale=zh-CN&policy_id=system.change-intake&version=1.0.0"
    );
  });

  it("covers every Change Intake endpoint with typed authenticated commands", async () => {
    window.sessionStorage.setItem(WORKBENCH_TOKEN_STORAGE_KEY, "session-token");
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({ session: { id: "intake_1" } })
    });
    const manualProposal = {
      context_hash: "context-hash",
      summary: "建议修正实现",
      recommended_route: "implementation_correction" as const,
      rationale: "需求与边界不变",
      impact: {
        requirements: { classification: "preserved" as const, reason: "需求不变" },
        architecture: { classification: "preserved" as const, reason: "架构不变" },
        ui: { classification: "preserved" as const, reason: "界面目标不变" },
        testing: { classification: "implementation_gap" as const, reason: "补齐验证" },
        permissions: { classification: "preserved" as const, reason: "权限不变" },
        decision_boundary: { classification: "preserved" as const, reason: "边界不变" }
      },
      preserved_items: ["需求"],
      changed_items: ["实现"],
      route_blueprints: {
        implementation_correction: {
          available: true,
          unavailable_reason: null,
          blueprint: {
            replacement_story: {
              title: "修正实现",
              body: "恢复行为",
              acceptance_criteria: ["原验收通过"]
            },
            replacement_task: {
              title: "修正偏差",
              body: "只改实现",
              goal: "恢复行为",
              verification_commands: ["cargo test"]
            },
            contract_scope: {
              allowed_actions: ["修改实现和测试"],
              forbidden_actions: ["改变需求"],
              human_decision_points: ["产品决定变化时停止"]
            }
          }
        },
        current_demand_change: {
          available: false,
          unavailable_reason: "需求不变",
          domain_plan: null
        },
        backlog: {
          available: false,
          unavailable_reason: "不是待办",
          draft_demand: null,
          requires_correction_blueprint: null
        },
        new_demand: {
          available: false,
          unavailable_reason: "不是新需求",
          draft_demand: null,
          requires_correction_blueprint: null
        }
      },
      missing_questions: []
    };

    await startChangeIntake("acceptance_1", fetchMock);
    await getChangeIntakeForAcceptance("acceptance_1", fetchMock);
    await getChangeIntake("intake_1", fetchMock);
    await recordChangeIntakeInteraction("intake_1", "change_reason", "实现存在偏差", fetchMock);
    await analyzeChangeIntake("intake_1", fetchMock);
    await submitManualChangeIntakeProposal("intake_1", manualProposal, fetchMock);
    await confirmChangeIntakeRoute("intake_1", {
      proposal_id: "proposal_1",
      proposal_hash: "proposal-hash",
      selected_route: "implementation_correction",
      override_reason: null,
      current_delivery_disposition: null,
      expected_revision: 7
    }, fetchMock);
    await materializeChangeIntake("intake_1", fetchMock);
    await retryChangeIntakeMaterialization("intake_1", fetchMock);
    await pauseChangeIntake("intake_1", 8, fetchMock);
    await resumeChangeIntake("intake_1", 9, fetchMock);
    await cancelChangeIntake("intake_1", 10, fetchMock);

    expect(fetchMock.mock.calls.map(([uri]) => uri)).toEqual([
      "/api/acceptance-records/acceptance_1/change-intakes",
      "/api/acceptance-records/acceptance_1/change-intakes",
      "/api/change-intakes/intake_1",
      "/api/change-intakes/intake_1/interactions",
      "/api/change-intakes/intake_1/analyze",
      "/api/change-intakes/intake_1/manual-proposals",
      "/api/change-intakes/intake_1/confirm-route",
      "/api/change-intakes/intake_1/materialize",
      "/api/change-intakes/intake_1/retry-materialization",
      "/api/change-intakes/intake_1/pause",
      "/api/change-intakes/intake_1/resume",
      "/api/change-intakes/intake_1/cancel"
    ]);
    expect(fetchMock.mock.calls.map(([, init]) => init.method)).toEqual([
      "POST", "GET", "GET", "POST", "POST", "POST", "POST", "POST", "POST", "POST", "POST", "POST"
    ]);
    for (const [uri, init] of fetchMock.mock.calls.filter(([, init]) => init.method === "POST")) {
      expect(uri).not.toContain("session-token");
      expect(new Headers(init.headers).get("X-Workbench-Token")).toBe("session-token");
    }
    expect(JSON.parse(fetchMock.mock.calls[3][1].body)).toEqual({
      field: "change_reason",
      answer: "实现存在偏差"
    });
    expect(JSON.parse(fetchMock.mock.calls[6][1].body)).toEqual({
      proposal_id: "proposal_1",
      proposal_hash: "proposal-hash",
      selected_route: "implementation_correction",
      override_reason: null,
      current_delivery_disposition: null,
      expected_revision: 7
    });
  });

  it("maps stable backend error codes to Chinese and preserves diagnostics separately", async () => {
    const fetchMock = vi.fn().mockResolvedValue({
      ok: false,
      status: 409,
      json: async () => ({
        code: "change_intake_proposal_stale",
        error: "proposal hash does not match current context",
        details: { current_revision: 9 }
      })
    });

    await expect(getChangeIntake("intake_1", fetchMock)).rejects.toMatchObject({
      status: 409,
      code: "change_intake_proposal_stale",
      message: "变更方案已过期，请重新分析后再确认",
      diagnostic: "proposal hash does not match current context",
      details: { current_revision: 9 }
    } satisfies Partial<WorkbenchApiError>);
  });

  it("maps every stable Change Intake error code to a Chinese primary message", () => {
    const codes = [
      "change_intake_acceptance_integrity_invalid",
      "change_intake_acceptance_not_change_requested",
      "change_intake_active_run",
      "change_intake_advisor_failed",
      "change_intake_advisor_invalid_output",
      "change_intake_already_active",
      "change_intake_already_completed",
      "change_intake_analysis_not_allowed",
      "change_intake_clarification_incomplete",
      "change_intake_clarification_not_allowed",
      "change_intake_confirmation_conflict",
      "change_intake_context_stale",
      "change_intake_delivery_disposition_required",
      "change_intake_internal_error",
      "change_intake_invalid_clarification",
      "change_intake_invalid_clarification_field",
      "change_intake_invalid_delivery_disposition",
      "change_intake_invalid_route",
      "change_intake_machine_policy_not_acknowledged",
      "change_intake_manual_proposal_not_allowed",
      "change_intake_materialization_conflict",
      "change_intake_materialization_failed",
      "change_intake_materializing_locked",
      "change_intake_not_found",
      "change_intake_override_reason_required",
      "change_intake_policy_violation",
      "change_intake_presentation_not_acknowledged",
      "change_intake_proposal_invalid",
      "change_intake_proposal_stale",
      "change_intake_route_unavailable",
      "change_intake_state_conflict"
    ];

    for (const code of codes) {
      expect(localizedWorkbenchError(code, 409), code).toMatch(/[\u3400-\u9fff]/);
      expect(localizedWorkbenchError(code, 409), code).not.toContain("HTTP");
    }
  });

  it("lets callers discard stale demand responses with a generation-bound selection", () => {
    const requested = { demandId: "demand_1", generation: 3 };

    expect(isCurrentDemandRequest(requested, { demandId: "demand_1", generation: 3 })).toBe(true);
    expect(isCurrentDemandRequest(requested, { demandId: "demand_2", generation: 4 })).toBe(false);
    expect(isCurrentDemandRequest(requested, { demandId: "demand_1", generation: 5 })).toBe(false);
  });
});
