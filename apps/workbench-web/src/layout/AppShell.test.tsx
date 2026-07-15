import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AcceptanceRecord,
  ChangeIntakeWorkbenchView,
  Demand,
  DiscoveryWorkbenchSnapshot,
  LoopContractReview,
  RunSummary,
  PolicyReference,
  Project,
  SourceOfTruthView,
  SystemLoopPolicy
} from "../api/client";
import { evidenceFixture } from "../features/evidence/evidenceTestFixture";
import { useRunEventStream } from "../features/runs/useRunEventStream";
import { AppShell, type WorkbenchApi } from "./AppShell";

vi.mock("../features/runs/useRunEventStream", () => ({
  useRunEventStream: vi.fn()
}));

const mockedUseRunEventStream = vi.mocked(useRunEventStream);

const policy: SystemLoopPolicy = {
  policy_id: "system.demand-discovery",
  version: "1.0.0",
  content_hash: "policy-hash",
  contract_path: "docs/contracts/DEMAND_DISCOVERY_LOOP_CONTRACT_V1.json",
  allow_project_execution: false,
  presentation: {
    reference: {
      policy_id: "system.demand-discovery",
      policy_version: "1.0.0",
      policy_hash: "policy-hash",
      locale: "zh-CN",
      presentation_version: "1.0.0",
      presentation_hash: "presentation-hash"
    },
    sections: {
      title: "需求发现循环合同",
      goal: "把模糊需求整理为经过用户确认、可验证且不可变的执行依据。",
      authority: ["仅允许规划读取和规划写入", "禁止项目执行"],
      confirmations: ["确认策略", "确认范围", "确认设计"],
      forbidden_operations: ["不得修改产品文件", "不得代替用户确认"]
    }
  }
};

const project: Project = {
  id: "project_1",
  name: "Agent Loop Workbench",
  root_path: "/workspace/agent-loop",
  ai_dev_path: "/workspace/agent-loop/.ai-dev",
  status: "active"
};

const secondProject: Project = {
  ...project,
  id: "project_2",
  name: "Second Project",
  root_path: "/workspace/second",
  ai_dev_path: "/workspace/second/.ai-dev"
};

const demand: Demand = {
  id: "demand_1",
  project_id: project.id,
  title: "Clarify the autonomous development loop",
  raw_text: "Make the loop autonomous without letting it drift.",
  status: "discovering",
  is_current: false
};

function createSnapshot(): DiscoveryWorkbenchSnapshot {
  const domains = [
    "product_intent",
    "scope",
    "user_flows",
    "functional_requirements",
    "architecture",
    "ui_ux",
    "testing",
    "security_permissions",
    "execution_boundary",
    "delivery_plan",
    "risks_assumptions"
  ].map((domain) => ({
    session_id: "discovery_1",
    domain,
    status: "unresolved",
    reason: null,
    focused_attempts: 0
  }));
  const readiness_gates = [
    "no_critical_assumptions",
    "structural_validation",
    "requirement_acceptance_mapping",
    "ui_state_coverage",
    "architecture_consistency",
    "test_evidence_mapping",
    "decision_boundary_coverage",
    "cross_file_consistency"
  ].map((gate) => ({
    session_id: "discovery_1",
    gate,
    passed: false,
    evidence_summary: null
  }));
  return {
    session: {
      id: "discovery_1",
      project_id: project.id,
      demand_id: demand.id,
      policy_id: policy.policy_id,
      policy_version: policy.version,
      policy_hash: policy.content_hash,
      acknowledgement_id: "policy_ack_1",
      presentation_locale: "zh-CN",
      presentation_version: "1.0.0",
      presentation_hash: "presentation-hash",
      presentation_acknowledgement_id: "presentation_ack_1",
      status: "created",
      resume_status: null,
      no_progress_count: 0
    },
    demand,
    domains,
    readiness_gates,
    confirmations: {
      policy_acknowledgement: true,
      scope_confirmation: false,
      design_confirmation: false,
      source_of_truth_freeze_confirmation: false,
      delivery_plan_confirmation: false
    },
    open_decision_count: 0,
    execution_allowed: false
  };
}

function createSource(): SourceOfTruthView {
  return {
    demand_id: demand.id,
    mode: "draft",
    content_hash: "draft-hash",
    snapshot: null,
    files: [
      {
        name: "PRD.md",
        path: `.ai-dev/demands/${demand.id}/source-of-truth-draft/PRD.md`,
        content: "# PRD\n\nConfirmed product scope"
      },
      {
        name: "ARCHITECTURE.md",
        path: `.ai-dev/demands/${demand.id}/source-of-truth-draft/ARCHITECTURE.md`,
        content: "# Architecture\n\nRust and React"
      }
    ]
  };
}

function createContract(): LoopContractReview {
  return {
    id: "contract_1",
    task_id: "task_1",
    task_title: "Implement vertical slice",
    task_body: "Implement only the confirmed slice.",
    status: "draft",
    source_snapshot_id: "snapshot_1",
    source_snapshot_hash: "snapshot-hash",
    task_context_hash: "task-hash",
    execution_authorized: false,
    terms: {
      loop_type: "task_development",
      goal: "Complete the first vertical slice",
      inputs: ["Frozen Source of Truth"],
      allowed_actions: ["Modify bounded files"],
      forbidden_actions: ["Expand scope"],
      success_criteria: ["Verification passes"],
      stop_conditions: ["Success criteria pass"],
      violation_conditions: ["Boundary exceeded"],
      retry_policy: { mode: "bounded_automatic_repair" },
      human_decision_points: ["Scope must change"],
      evidence_required: ["Verification results"],
      downstream_effects: ["Ready for acceptance"],
      decision_boundary: {
        allows_execution: true,
        autonomous_decisions: ["Routine implementation details"],
        requires_human: ["Architecture expansion"],
        forbidden_actions: ["Self-confirm contract"]
      },
      budgets: {
        max_attempts: 3,
        max_wall_clock_seconds: 3600,
        no_progress_attempts: 3,
        command_timeout_seconds: 300,
        max_output_bytes: 1048576,
        max_agent_turns: 20
      }
    }
  };
}

function createApi(overrides: Partial<WorkbenchApi> = {}): WorkbenchApi {
  return {
    listProjects: vi.fn().mockResolvedValue([]),
    createProject: vi.fn().mockResolvedValue(project),
    getDiscoveryPolicy: vi.fn().mockResolvedValue(policy),
    getPolicyAcknowledgementStatus: vi.fn().mockImplementation((
      _projectId: string,
      requestedPolicy?: Pick<PolicyReference, "policy_id" | "version">
    ) => Promise.resolve(requestedPolicy?.policy_id === "system.change-intake"
      ? acknowledgedChangeIntakeStatus()
      : {
          acknowledged: false,
          policy,
          acknowledgement: null,
          presentation: policy.presentation.reference,
          presentation_acknowledged: false,
          presentation_acknowledgement: null
        })),
    acknowledgeDiscoveryPolicy: vi.fn().mockResolvedValue({
      id: "policy_ack_1",
      project_id: project.id,
      policy
    }),
    acknowledgePolicyPresentation: vi.fn().mockResolvedValue({
      id: "presentation_ack_1",
      project_id: project.id,
      presentation: policy.presentation.reference
    }),
    listDemands: vi.fn().mockResolvedValue([]),
    createDemand: vi.fn().mockResolvedValue(demand),
    createDiscoverySession: vi.fn().mockResolvedValue(createSnapshot().session),
    getLatestDiscovery: vi.fn().mockResolvedValue(createSnapshot()),
    getSourceOfTruth: vi.fn().mockResolvedValue(createSource()),
    confirmDiscoveryCheckpoint: vi.fn().mockResolvedValue({
      id: "confirmation_1",
      session_id: "discovery_1",
      checkpoint: "source_of_truth_freeze_confirmation",
      subject_type: "source_of_truth_draft",
      subject_id: demand.id,
      subject_hash: "draft-hash"
    }),
    freezeSourceOfTruth: vi.fn().mockResolvedValue({
      id: "snapshot_1",
      version: 1,
      status: "current",
      content_hash: "snapshot-hash"
    }),
    listLoopContracts: vi.fn().mockResolvedValue([]),
    confirmLoopContract: vi.fn().mockResolvedValue(createContract()),
    startTaskRun: vi.fn().mockResolvedValue(runSummary("running")),
    getRun: vi.fn().mockResolvedValue(runSummary("passed")),
    cancelRun: vi.fn().mockResolvedValue(runSummary("cancelled")),
    getTaskEvidence: vi.fn().mockResolvedValue(pendingEvidence()),
    getAcceptancePolicy: vi.fn().mockResolvedValue({
      policy_id: "system.acceptance",
      version: "1.0.0",
      content_hash: "acceptance-hash",
      contract_path: "docs/contracts/ACCEPTANCE_LOOP_CONTRACT_V1.json",
      allow_project_execution: false,
      presentation: {
        reference: evidenceFixture().acceptance_policy.presentation,
        sections: {
          title: "验收循环合同",
          goal: "展示完整且经过独立检查的证据，并记录用户明确的接受或请求变更决定。",
          authority: ["仅允许规划读取和规划写入", "禁止项目执行"],
          confirmations: ["查看完整证据", "由用户明确选择接受或请求变更"],
          forbidden_operations: ["不得修改产品文件", "不得启动任务"]
        }
      }
    }),
    getChangeIntakePolicy: vi.fn().mockResolvedValue(changeIntakePolicy()),
    getChangeIntakeForAcceptance: vi.fn().mockResolvedValue(null),
    startChangeIntake: vi.fn().mockResolvedValue(changeIntakeView()),
    getChangeIntake: vi.fn().mockResolvedValue(changeIntakeView()),
    recordChangeIntakeInteraction: vi.fn().mockResolvedValue(changeIntakeView()),
    analyzeChangeIntake: vi.fn().mockResolvedValue(changeIntakeView()),
    confirmChangeIntakeRoute: vi.fn().mockResolvedValue(changeIntakeView()),
    materializeChangeIntake: vi.fn().mockResolvedValue(changeIntakeView()),
    retryChangeIntakeMaterialization: vi.fn().mockResolvedValue(changeIntakeView()),
    pauseChangeIntake: vi.fn().mockResolvedValue(changeIntakeView()),
    resumeChangeIntake: vi.fn().mockResolvedValue(changeIntakeView()),
    cancelChangeIntake: vi.fn().mockResolvedValue(changeIntakeView()),
    acknowledgePolicy: vi.fn().mockResolvedValue({
      id: "acceptance_ack_1",
      project_id: project.id,
      policy: {
        policy_id: "system.acceptance",
        version: "1.0.0",
        content_hash: "acceptance-hash"
      }
    }),
    recordAcceptance: vi.fn().mockResolvedValue(acceptanceRecord("accepted")),
    recordKnowledgeFeedback: vi.fn().mockResolvedValue({
      candidate: {
        id: "knowledge_1",
        project_id: project.id,
        demand_id: demand.id,
        task_id: "task_1",
        title: "Accepted learning",
        body: "Reusable guidance",
        status: "trusted",
        source_kind: "acceptance",
        usage_count: 0,
        metadata: {},
        created_at: "2026-07-13 10:03:00"
      },
      feedback: {
        id: "feedback_1",
        knowledge_candidate_id: "knowledge_1",
        value: 1,
        note: null,
        created_at: "2026-07-13 10:04:00"
      }
    }),
    ...overrides
  };
}

describe("AppShell", () => {
  beforeEach(() => {
    mockedUseRunEventStream.mockReturnValue({
      events: [],
      cursor: 0,
      status: "idle",
      error: null
    });
  });
  it("registers the first local project from the empty workbench", async () => {
    const api = createApi();
    render(<AppShell api={api} />);

    expect(await screen.findByRole("heading", { name: "登记本地项目" })).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("项目名称"), {
      target: { value: "Agent Loop Workbench" }
    });
    fireEvent.change(screen.getByLabelText("项目根目录"), {
      target: { value: "/workspace/agent-loop" }
    });
    fireEvent.click(screen.getByRole("button", { name: "登记项目" }));

    await waitFor(() => {
      expect(api.createProject).toHaveBeenCalledWith({
        name: "Agent Loop Workbench",
        root_path: "/workspace/agent-loop"
      });
    });
    expect(await screen.findByRole("heading", { name: "确认需求发现策略" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /run/i })).not.toBeInTheDocument();
  });

  it("requires explicit policy acknowledgement before showing the demand composer", async () => {
    const api = createApi({ listProjects: vi.fn().mockResolvedValue([project]) });
    render(<AppShell api={api} />);

    expect(await screen.findByRole("heading", { name: "确认需求发现策略" })).toBeInTheDocument();
    expect(screen.getByText(policy.presentation.sections.goal)).toBeInTheDocument();
    expect(screen.queryByLabelText("需求详情")).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "确认策略并继续" }));

    await waitFor(() => {
      expect(api.acknowledgeDiscoveryPolicy).toHaveBeenCalledWith(
        project.id,
        {
          policy_id: policy.policy_id,
          version: policy.version,
          content_hash: policy.content_hash
        } satisfies PolicyReference
      );
      expect(api.acknowledgePolicyPresentation).toHaveBeenCalledWith(
        project.id,
        policy.presentation.reference
      );
    });
    expect(await screen.findByRole("heading", { name: "描述需求" })).toBeInTheDocument();
  });

  it("creates a discovery session and renders the fixed engineering board", async () => {
    const api = createApi({
      listProjects: vi.fn().mockResolvedValue([project]),
      getPolicyAcknowledgementStatus: vi.fn().mockResolvedValue(acknowledgedDiscoveryStatus())
    });
    render(<AppShell api={api} />);

    expect(await screen.findByRole("heading", { name: "描述需求" })).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("需求标题"), {
      target: { value: demand.title }
    });
    fireEvent.change(screen.getByLabelText("需求详情"), {
      target: { value: demand.raw_text }
    });
    fireEvent.click(screen.getByRole("button", { name: "开始需求发现" }));

    expect(await screen.findByRole("heading", { name: demand.title })).toBeInTheDocument();
    const domains = within(screen.getByRole("complementary", { name: "需求发现领域" }));
    expect(domains.getByText("产品意图")).toBeInTheDocument();
    expect(domains.getByText("风险与假设")).toBeInTheDocument();
    expect(domains.getAllByText("未解决")).toHaveLength(11);
    const inspector = within(screen.getByRole("complementary", { name: "事实源与证据" }));
    expect(inspector.getByText("执行已锁定")).toBeInTheDocument();
    expect(screen.getByText("当前没有执行中的需求")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /run/i })).not.toBeInTheDocument();
  });

  it("retries session creation without duplicating a persisted draft demand", async () => {
    const draftDemand = { ...demand, status: "draft" };
    const createSession = vi
      .fn()
      .mockRejectedValueOnce(new Error("target directory is temporarily unavailable"))
      .mockResolvedValueOnce(createSnapshot().session);
    const api = createApi({
      listProjects: vi.fn().mockResolvedValue([project]),
      getPolicyAcknowledgementStatus: vi.fn().mockResolvedValue(acknowledgedDiscoveryStatus()),
      createDemand: vi.fn().mockResolvedValue(draftDemand),
      createDiscoverySession: createSession
    });
    render(<AppShell api={api} />);

    await screen.findByRole("heading", { name: "描述需求" });
    fireEvent.change(screen.getByLabelText("需求标题"), { target: { value: demand.title } });
    fireEvent.change(screen.getByLabelText("需求详情"), { target: { value: demand.raw_text } });
    fireEvent.click(screen.getByRole("button", { name: "开始需求发现" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("请求失败，请稍后重试");
    fireEvent.click(screen.getByRole("button", { name: "重试需求发现" }));

    expect(await screen.findByRole("heading", { name: demand.title })).toBeInTheDocument();
    expect(api.createDemand).toHaveBeenCalledTimes(1);
    expect(createSession).toHaveBeenCalledTimes(2);
  });

  it("clears the previous project snapshot while a new project context loads", async () => {
    let resolveSecondDemands: (demands: Demand[]) => void = () => undefined;
    const secondDemands = new Promise<Demand[]>((resolve) => {
      resolveSecondDemands = resolve;
    });
    const api = createApi({
      listProjects: vi.fn().mockResolvedValue([project, secondProject]),
      getPolicyAcknowledgementStatus: vi.fn().mockResolvedValue(acknowledgedDiscoveryStatus()),
      listDemands: vi.fn().mockImplementation((projectId: string) =>
        projectId === secondProject.id ? secondDemands : Promise.resolve([demand])
      )
    });
    render(<AppShell api={api} />);

    expect(await screen.findByRole("heading", { name: demand.title })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: new RegExp(`^${secondProject.name}`) }));

    expect(screen.getByRole("status")).toHaveTextContent("正在加载工作台状态");
    expect(screen.queryByRole("heading", { name: demand.title })).not.toBeInTheDocument();
    expect(screen.queryByText(demand.raw_text)).not.toBeInTheDocument();

    resolveSecondDemands([]);
    expect(await screen.findByRole("heading", { name: "描述需求" })).toBeInTheDocument();
  });

  it("loads the synchronized Source of Truth into the inspector", async () => {
    const api = createApi({
      listProjects: vi.fn().mockResolvedValue([project]),
      getPolicyAcknowledgementStatus: vi.fn().mockResolvedValue(acknowledgedDiscoveryStatus()),
      listDemands: vi.fn().mockResolvedValue([demand])
    });
    render(<AppShell api={api} />);

    await screen.findByRole("heading", { name: demand.title });
    fireEvent.click(screen.getByRole("button", { name: "事实源" }));

    expect(screen.getByText((_, node) => node?.tagName === "CODE" && Boolean(node.textContent?.includes("Confirmed product scope")))).toBeInTheDocument();
    expect(api.getSourceOfTruth).toHaveBeenCalledWith(demand.id);
  });

  it("requires one explicit freeze action and refreshes the guarded context", async () => {
    const awaitingFreeze = createSnapshot();
    awaitingFreeze.session.status = "awaiting_freeze_confirmation";
    const api = createApi({
      listProjects: vi.fn().mockResolvedValue([project]),
      getPolicyAcknowledgementStatus: vi.fn().mockResolvedValue(acknowledgedDiscoveryStatus()),
      listDemands: vi.fn().mockResolvedValue([demand]),
      getLatestDiscovery: vi.fn().mockResolvedValue(awaitingFreeze)
    });
    render(<AppShell api={api} />);

    fireEvent.click(await screen.findByRole("button", { name: "确认并冻结" }));

    await waitFor(() => {
      expect(api.confirmDiscoveryCheckpoint).toHaveBeenCalledWith(
        awaitingFreeze.session.id,
        "source_of_truth_freeze_confirmation",
        {
          subject_type: "source_of_truth_draft",
          subject_id: demand.id,
          subject_hash: "draft-hash"
        }
      );
      expect(api.freezeSourceOfTruth).toHaveBeenCalledWith(demand.id);
    });
  });

  it("opens Task Loop Contract review while keeping an unconfirmed run disabled", async () => {
    const completed = createSnapshot();
    completed.session.status = "completed";
    const api = createApi({
      listProjects: vi.fn().mockResolvedValue([project]),
      getPolicyAcknowledgementStatus: vi.fn().mockResolvedValue(acknowledgedDiscoveryStatus()),
      listDemands: vi.fn().mockResolvedValue([{ ...demand, status: "planned" }]),
      getLatestDiscovery: vi.fn().mockResolvedValue(completed),
      listLoopContracts: vi.fn().mockResolvedValue([createContract()])
    });
    render(<AppShell api={api} />);

    expect(await screen.findByRole("heading", { name: "Implement vertical slice" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "运行任务" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "确认任务循环合同" })).toBeEnabled();
  });

  it("keeps the sidebar authority state aligned after contract confirmation", async () => {
    const completed = createSnapshot();
    completed.session.status = "completed";
    const confirmedContract = {
      ...createContract(),
      status: "confirmed" as const,
      execution_authorized: true
    };
    const api = createApi({
      listProjects: vi.fn().mockResolvedValue([project]),
      getPolicyAcknowledgementStatus: vi.fn().mockResolvedValue(acknowledgedDiscoveryStatus()),
      listDemands: vi.fn().mockResolvedValue([{ ...demand, status: "planned" }]),
      getLatestDiscovery: vi.fn().mockResolvedValue(completed),
      listLoopContracts: vi.fn().mockResolvedValue([createContract()]),
      confirmLoopContract: vi.fn().mockResolvedValue(confirmedContract)
    });
    render(<AppShell api={api} />);

    fireEvent.click(await screen.findByRole("button", { name: "确认任务循环合同" }));

    const sidebar = within(screen.getByRole("complementary", { name: "项目与需求" }));
    expect(await sidebar.findByText("合同已确认")).toBeInTheDocument();
    expect(sidebar.getByText("下一步由协调器守门")).toBeInTheDocument();
  });

  it("ignores a stale demand response after the user selects another demand", async () => {
    const secondDemand = { ...demand, id: "demand_2", title: "Second demand" };
    let resolveSecond: (snapshot: DiscoveryWorkbenchSnapshot) => void = () => undefined;
    const delayedSecond = new Promise<DiscoveryWorkbenchSnapshot>((resolve) => {
      resolveSecond = resolve;
    });
    const api = createApi({
      listProjects: vi.fn().mockResolvedValue([project]),
      getPolicyAcknowledgementStatus: vi.fn().mockResolvedValue(acknowledgedDiscoveryStatus()),
      listDemands: vi.fn().mockResolvedValue([secondDemand, demand]),
      getLatestDiscovery: vi.fn().mockImplementation((demandId: string) => {
        if (demandId === secondDemand.id) return delayedSecond;
        return Promise.resolve(createSnapshot());
      })
    });
    render(<AppShell api={api} />);
    await screen.findByRole("heading", { name: demand.title });

    fireEvent.click(screen.getByRole("button", { name: /Second demand/ }));
    fireEvent.click(screen.getByRole("button", { name: new RegExp(demand.title) }));
    expect(await screen.findByRole("heading", { name: demand.title })).toBeInTheDocument();

    resolveSecond({
      ...createSnapshot(),
      demand: secondDemand,
      session: { ...createSnapshot().session, demand_id: secondDemand.id }
    });
    await waitFor(() => {
      expect(screen.getByRole("heading", { name: demand.title })).toBeInTheDocument();
    });
    expect(screen.queryByRole("heading", { name: secondDemand.title })).not.toBeInTheDocument();
  });

  it("starts a confirmed task through the backend and switches to the run workspace", async () => {
    const completed = completedSnapshot();
    const contract = confirmedContract();
    const api = createApi({
      listProjects: vi.fn().mockResolvedValue([project]),
      getPolicyAcknowledgementStatus: acknowledgedDiscoveryPolicy(),
      listDemands: vi.fn().mockResolvedValue([{ ...demand, status: "planned" }]),
      getLatestDiscovery: vi.fn().mockResolvedValue(completed),
      listLoopContracts: vi.fn().mockResolvedValue([contract])
    });
    render(<AppShell api={api} />);

    fireEvent.click(await screen.findByRole("button", { name: "运行任务" }));

    await waitFor(() => expect(api.startTaskRun).toHaveBeenCalledWith("task_1"));
    expect(await screen.findByText("Codex 驱动的任务循环")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "取消运行" })).toBeInTheDocument();
    expect(screen.queryByText(/coordinator is not connected/i)).not.toBeInTheDocument();
  });

  it("restores the latest passed run and exposes the Evidence inspector after reload", async () => {
    const restored = evidenceFixture();
    const api = executionShellApi({
      getTaskEvidence: vi.fn().mockResolvedValue(restored),
      getRun: vi.fn().mockResolvedValue(runSummary("passed"))
    });
    render(<AppShell api={api} />);

    expect(await screen.findByText("已通过")).toBeInTheDocument();
    const sidebar = within(screen.getByRole("complementary", { name: "项目与需求" }));
    expect(await sidebar.findByText("等待验收")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "证据" }));

    expect(screen.getByText("绑定完整性")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "接受" })).toBeInTheDocument();
    expect(mockedUseRunEventStream).toHaveBeenCalledWith("run_1", expect.any(Object));
  });

  it("restores an immutable acceptance record after reload", async () => {
    const restored = evidenceFixture();
    restored.acceptance = acceptanceRecord("accepted");
    restored.acceptance_integrity = { status: "valid", reason: null, artifact: null };
    const api = executionShellApi({ getTaskEvidence: vi.fn().mockResolvedValue(restored) });
    render(<AppShell api={api} />);

    await screen.findByText("已通过");
    fireEvent.click(screen.getByRole("button", { name: "证据" }));

    expect(screen.getByRole("region", { name: "验收记录" })).toHaveTextContent("已接受");
    expect(screen.queryByRole("button", { name: "接受" })).not.toBeInTheDocument();
  });

  it("records Request changes without starting another task run", async () => {
    const restored = evidenceFixture();
    const changed = acceptanceRecord("change_requested", "Tighten the edge case");
    const refreshed = {
      ...restored,
      task: { ...restored.task, status: "change_requested" },
      demand: { ...restored.demand, status: "change_requested" },
      acceptance: changed
    };
    const getTaskEvidence = vi
      .fn()
      .mockResolvedValueOnce(restored)
      .mockResolvedValueOnce(restored)
      .mockResolvedValueOnce(refreshed);
    const api = executionShellApi({
      getTaskEvidence,
      recordAcceptance: vi.fn().mockResolvedValue(changed)
    });
    render(<AppShell api={api} />);

    await screen.findByText("已通过");
    fireEvent.click(screen.getByRole("button", { name: "证据" }));
    fireEvent.click(screen.getByRole("button", { name: "请求变更" }));
    fireEvent.change(screen.getByLabelText("变更原因"), {
      target: { value: "Tighten the edge case" }
    });
    fireEvent.click(screen.getByRole("button", { name: "提交变更请求" }));

    await waitFor(() => expect(api.recordAcceptance).toHaveBeenCalledWith(
      "run_1",
      "change_requested",
      "Tighten the edge case"
    ));
    expect(api.startTaskRun).not.toHaveBeenCalled();
    expect(await screen.findByText("Tighten the edge case")).toBeInTheDocument();
    expect(document.querySelector(".topbar-authority")).toHaveTextContent("已请求变更");
    const sidebar = within(screen.getByRole("complementary", { name: "项目与需求" }));
    expect(sidebar.getByText("已请求变更")).toBeInTheDocument();
    expect(sidebar.getByText("执行已锁定")).toBeInTheDocument();
    expect(sidebar.getByText("需要新的已确认任务循环")).toBeInTheDocument();
  });

  it("opens Change Intake inside the original three-column shell", async () => {
    const restored = changeRequestedEvidence();
    const intake = changeIntakeView();
    const api = executionShellApi({
      getTaskEvidence: vi.fn().mockResolvedValue(restored),
      getChangeIntakeForAcceptance: vi.fn().mockResolvedValue(intake),
      getChangeIntake: vi.fn().mockResolvedValue(intake)
    });
    const { container } = render(<AppShell api={api} />);

    await screen.findByText("已通过");
    fireEvent.click(screen.getByRole("button", { name: "证据" }));
    fireEvent.click(await screen.findByRole("button", { name: "继续变更受理" }));

    expect(await screen.findByRole("heading", { name: "先确定该改什么，再决定如何继续" })).toBeInTheDocument();
    expect(container.querySelectorAll(".topbar")).toHaveLength(1);
    expect(container.querySelectorAll(".project-sidebar")).toHaveLength(1);
    expect(container.querySelectorAll(".inspector-panel")).toHaveLength(1);
    const inspector = within(screen.getByRole("complementary", { name: "事实源与证据" }));
    expect(inspector.getByRole("button", { name: "准备度" })).toBeInTheDocument();
    expect(inspector.getByRole("button", { name: "前后差异" })).toBeInTheDocument();
    expect(inspector.getByRole("button", { name: "审计" })).toBeInTheDocument();
    expect(inspector.queryByRole("button", { name: "事实源" })).not.toBeInTheDocument();
    expect(document.querySelector(".topbar-authority")).toHaveTextContent("变更受理中");
    expect(inspector.getByText("变更受理期间禁止启动任务运行")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "返回验收" }));
    expect(await screen.findByText("已通过")).toBeInTheDocument();
    expect(inspector.getByRole("button", { name: "事实源" })).toBeInTheDocument();
    expect(inspector.queryByRole("button", { name: "前后差异" })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: new RegExp(demand.title) }));
    await screen.findByText("已通过");
    fireEvent.click(screen.getByRole("button", { name: "证据" }));
    fireEvent.click(await screen.findByRole("button", { name: "继续变更受理" }));
    expect(await screen.findByRole("button", { name: "分析变更路线" })).toBeEnabled();
  });

  it("discards a pending Change Intake command after another demand is selected", async () => {
    const restored = changeRequestedEvidence();
    const intake = changeIntakeView();
    const secondDemand = { ...demand, id: "demand_2", title: "第二个需求", status: "planned" };
    const secondSnapshot = {
      ...completedSnapshot(),
      demand: secondDemand,
      session: { ...completedSnapshot().session, demand_id: secondDemand.id }
    };
    let resolveAnalysis: (view: ChangeIntakeWorkbenchView) => void = () => undefined;
    const delayedAnalysis = new Promise<ChangeIntakeWorkbenchView>((resolve) => {
      resolveAnalysis = resolve;
    });
    const api = executionShellApi({
      listDemands: vi.fn().mockResolvedValue([secondDemand, { ...demand, status: "change_requested" }]),
      getLatestDiscovery: vi.fn().mockImplementation((id: string) =>
        Promise.resolve(id === secondDemand.id ? secondSnapshot : completedSnapshot())
      ),
      listLoopContracts: vi.fn().mockImplementation((id: string) =>
        Promise.resolve(id === secondDemand.id
          ? [{ ...confirmedContract(), id: "contract_2", task_id: "task_2" }]
          : [confirmedContract()])
      ),
      getTaskEvidence: vi.fn().mockImplementation((taskId: string) =>
        Promise.resolve(taskId === "task_1" ? restored : pendingEvidence("task_2"))
      ),
      getChangeIntakeForAcceptance: vi.fn().mockResolvedValue(intake),
      getChangeIntake: vi.fn().mockResolvedValue(intake),
      analyzeChangeIntake: vi.fn().mockReturnValue(delayedAnalysis)
    });
    render(<AppShell api={api} />);

    await screen.findByText("已通过");
    fireEvent.click(screen.getByRole("button", { name: "证据" }));
    fireEvent.click(await screen.findByRole("button", { name: "继续变更受理" }));
    fireEvent.click(await screen.findByRole("button", { name: "分析变更路线" }));
    fireEvent.click(screen.getByRole("button", { name: /第二个需求/ }));
    resolveAnalysis({
      ...intake,
      session: { ...intake.session, status: "awaiting_route_confirmation", stage: "user_confirmation" }
    });

    expect(await screen.findByRole("heading", { name: "Implement vertical slice" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "先确定该改什么，再决定如何继续" })).not.toBeInTheDocument();
    const inspector = within(screen.getByRole("complementary", { name: "事实源与证据" }));
    expect(inspector.getByRole("button", { name: "事实源" })).toBeInTheDocument();
    expect(inspector.queryByRole("button", { name: "前后差异" })).not.toBeInTheDocument();
  });

  it("refreshes the demand and opens the replacement contract after materialization", async () => {
    const restored = changeRequestedEvidence();
    const completedIntake = completedChangeIntakeView();
    const oldContract = {
      ...confirmedContract(),
      status: "superseded" as const,
      execution_authorized: false
    };
    const replacement = {
      ...createContract(),
      id: "contract_replacement_1",
      task_id: "task_replacement_1",
      task_title: "修正实现偏差",
      task_body: "仅修正实现并恢复已确认行为",
      status: "draft" as const,
      execution_authorized: false
    };
    const listLoopContracts = vi.fn()
      .mockResolvedValueOnce([confirmedContract()])
      .mockResolvedValueOnce([oldContract, replacement]);
    const api = executionShellApi({
      getTaskEvidence: vi.fn().mockImplementation((taskId: string) =>
        Promise.resolve(taskId === "task_replacement_1"
          ? pendingEvidence("task_replacement_1")
          : restored)
      ),
      listLoopContracts,
      getChangeIntakeForAcceptance: vi.fn().mockResolvedValue(completedIntake),
      getChangeIntake: vi.fn().mockResolvedValue(completedIntake)
    });
    render(<AppShell api={api} />);

    await screen.findByText("已通过");
    fireEvent.click(screen.getByRole("button", { name: "证据" }));
    fireEvent.click(await screen.findByRole("button", { name: "继续变更受理" }));
    fireEvent.click(await screen.findByRole("button", { name: "查看新任务合同" }));

    expect(await screen.findByRole("heading", { name: "修正实现偏差" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "确认任务循环合同" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "运行任务" })).toBeDisabled();
    expect(listLoopContracts).toHaveBeenCalledTimes(2);
  });

  it("unbinds the active run stream when another demand is selected", async () => {
    const secondDemand = { ...demand, id: "demand_2", title: "Second demand", status: "planned" };
    const secondSnapshot = {
      ...completedSnapshot(),
      demand: secondDemand,
      session: { ...completedSnapshot().session, demand_id: secondDemand.id }
    };
    const secondContract = { ...confirmedContract(), id: "contract_2", task_id: "task_2" };
    const api = createApi({
      listProjects: vi.fn().mockResolvedValue([project]),
      getPolicyAcknowledgementStatus: acknowledgedDiscoveryPolicy(),
      listDemands: vi.fn().mockResolvedValue([secondDemand, { ...demand, status: "planned" }]),
      getLatestDiscovery: vi.fn().mockImplementation((id: string) =>
        Promise.resolve(id === secondDemand.id ? secondSnapshot : completedSnapshot())
      ),
      listLoopContracts: vi.fn().mockImplementation((id: string) =>
        Promise.resolve(id === secondDemand.id ? [secondContract] : [confirmedContract()])
      ),
      getTaskEvidence: vi.fn().mockImplementation((taskId: string) =>
        Promise.resolve(taskId === "task_1" ? evidenceFixture() : pendingEvidence("task_2"))
      )
    });
    render(<AppShell api={api} />);

    await screen.findByText("已通过");
    fireEvent.click(screen.getByRole("button", { name: /Second demand/ }));

    await waitFor(() => expect(api.getTaskEvidence).toHaveBeenCalledWith("task_2"));
    await waitFor(() => {
      const lastCall = mockedUseRunEventStream.mock.calls.at(-1);
      expect(lastCall?.[0]).toBeNull();
    });
    expect(screen.queryByText("已通过")).not.toBeInTheDocument();
  });

  it("keeps the run workspace before inspector content in mobile DOM order", async () => {
    const api = executionShellApi();
    render(<AppShell api={api} />);

    const runWorkspace = (await screen.findByText("已通过")).closest(".workspace");
    const inspector = screen.getByRole("complementary", { name: "事实源与证据" });
    expect(runWorkspace).not.toBeNull();
    expect(runWorkspace!.compareDocumentPosition(inspector) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });
});

function acknowledgedDiscoveryPolicy() {
  return vi.fn().mockImplementation((
    _projectId: string,
    requestedPolicy?: Pick<PolicyReference, "policy_id" | "version">
  ) => Promise.resolve(requestedPolicy?.policy_id === "system.change-intake"
    ? acknowledgedChangeIntakeStatus()
    : acknowledgedDiscoveryStatus()));
}

function acknowledgedDiscoveryStatus() {
  return {
    acknowledged: true,
    policy,
    acknowledgement: { id: "policy_ack_1", project_id: project.id, policy },
    presentation: policy.presentation.reference,
    presentation_acknowledged: true,
    presentation_acknowledgement: {
      id: "presentation_ack_1",
      project_id: project.id,
      presentation: policy.presentation.reference
    }
  };
}

function acknowledgedChangeIntakeStatus() {
  const changePolicy = changeIntakePolicy();
  return {
    acknowledged: true,
    policy: changePolicy,
    acknowledgement: { id: "change_ack_1", project_id: project.id, policy: changePolicy },
    presentation: changePolicy.presentation.reference,
    presentation_acknowledged: true,
    presentation_acknowledgement: {
      id: "change_presentation_ack_1",
      project_id: project.id,
      presentation: changePolicy.presentation.reference
    }
  };
}

function completedSnapshot() {
  const snapshot = createSnapshot();
  snapshot.session.status = "completed";
  return snapshot;
}

function confirmedContract() {
  return {
    ...createContract(),
    status: "confirmed" as const,
    execution_authorized: true
  };
}

function executionShellApi(overrides: Partial<WorkbenchApi> = {}) {
  return createApi({
    listProjects: vi.fn().mockResolvedValue([project]),
    getPolicyAcknowledgementStatus: acknowledgedDiscoveryPolicy(),
    listDemands: vi.fn().mockResolvedValue([{ ...demand, status: "planned" }]),
    getLatestDiscovery: vi.fn().mockResolvedValue(completedSnapshot()),
    listLoopContracts: vi.fn().mockResolvedValue([confirmedContract()]),
    getTaskEvidence: vi.fn().mockResolvedValue(evidenceFixture()),
    getRun: vi.fn().mockResolvedValue(runSummary("passed")),
    ...overrides
  });
}

function pendingEvidence(taskId = "task_1") {
  const evidence = evidenceFixture();
  evidence.task = { ...evidence.task, id: taskId, status: "ready" };
  evidence.demand.status = "planned";
  evidence.run = null;
  evidence.completion_integrity = { status: "not_available", reason: null };
  evidence.iterations = [];
  evidence.evidence_items = [];
  evidence.artifacts = [];
  return evidence;
}

function runSummary(status: RunSummary["status"]): RunSummary {
  return {
    id: "run_1",
    task_id: "task_1",
    demand_id: demand.id,
    project_id: project.id,
    loop_contract_id: "contract_1",
    source_snapshot_id: "snapshot_1",
    source_snapshot_hash: "snapshot-hash",
    task_context_hash: "task-context-hash",
    adapter_kind: "codex_cli",
    status,
    stage: status === "passed" ? "run_passed" : "execution_started",
    attempt: 1,
    cancellation_requested_at: null,
    started_at: "2026-07-13 10:00:00",
    finished_at: status === "running" ? null : "2026-07-13 10:01:00",
    stop_reason: null
  };
}

function acceptanceRecord(
  decision: AcceptanceRecord["decision"],
  reason: string | null = null
): AcceptanceRecord {
  return {
    id: "acceptance_1",
    project_id: project.id,
    demand_id: demand.id,
    task_id: "task_1",
    run_id: "run_1",
    policy: { policy_id: "system.acceptance", version: "1.0.0", content_hash: "acceptance-hash" },
    policy_acknowledgement_id: "acceptance_ack_1",
    presentation: {
      policy_id: "system.acceptance",
      policy_version: "1.0.0",
      policy_hash: "acceptance-hash",
      locale: "zh-CN",
      presentation_version: "1.0.0",
      presentation_hash: "acceptance-presentation-hash"
    },
    presentation_acknowledgement_id: "acceptance_presentation_ack_1",
    decision,
    reason,
    source_snapshot_id: "snapshot_1",
    source_snapshot_hash: "snapshot-hash",
    task_context_hash: "task-context-hash",
    loop_contract_id: "contract_1",
    loop_contract_hash: "contract-hash",
    evidence_manifest_hash: "manifest-hash",
    change_summary_hash: "change-hash",
    reviewer_result_hash: "reviewer-hash",
    knowledge_candidate_id: decision === "accepted" ? "knowledge_1" : null,
    record_path: ".ai-dev/acceptance/demand_1/acceptance_1.md",
    record_hash: "record-hash",
    created_at: "2026-07-13 10:02:00"
  };
}

function changeRequestedEvidence() {
  const evidence = evidenceFixture();
  evidence.task.status = "change_requested";
  evidence.demand.status = "change_requested";
  evidence.acceptance = acceptanceRecord("change_requested", "需要恢复已确认的三栏工作台");
  return evidence;
}

function changeIntakeView(): ChangeIntakeWorkbenchView {
  const answers = [
    ["change_reason", "为什么需要变更", "实现偏离已确认行为。"],
    ["needed_timing", "何时需要处理", "当前迭代。"],
    ["expected_scope", "变化涉及什么范围", "仅当前实现。"],
    ["expected_outcome", "期望结果是什么", "恢复已确认行为。"],
    ["success_criteria", "成功标准是什么", "原验收标准通过。"],
    ["preserved_items", "哪些内容不能改变", "需求、架构和权限边界。"]
  ] as const;
  return {
    session: {
      id: "intake_1",
      project_id: project.id,
      demand_id: demand.id,
      acceptance_id: "acceptance_1",
      run_id: "run_1",
      task_id: "task_1",
      loop_contract_id: "contract_1",
      source_snapshot_id: "snapshot_1",
      restarts_session_id: null,
      policy: { policy_id: "system.change-intake", version: "1.0.0", content_hash: "change-policy-hash" },
      policy_acknowledgement_id: "change_ack_1",
      presentation: changeIntakePolicy().presentation.reference,
      presentation_acknowledgement_id: "change_presentation_ack_1",
      status: "clarifying",
      resume_status: null,
      stage: "clarify_intent",
      context_hash: "context-hash",
      clarification: {},
      current_proposal_id: null,
      selected_route: null,
      current_delivery_disposition: null,
      blocked_reason: null,
      state_revision: 1,
      draft_path: ".ai-dev/change-intake/demand_1/intake_1/draft.md",
      created_at: "2026-07-14 09:00:00",
      updated_at: "2026-07-14 09:00:00",
      completed_at: null
    },
    questions: answers.map(([field, label, answer]) => ({ field, label, answered: true, answer })),
    interactions: [],
    current_proposal: null,
    confirmation: null,
    materialization_intent: null,
    record: null,
    integrity: { context_current: true, record_current: false },
    execution_allowed: false
  };
}

function completedChangeIntakeView(): ChangeIntakeWorkbenchView {
  const value = changeIntakeView();
  value.session.status = "completed";
  value.session.stage = "finalize_record";
  value.record = {
    id: "record_1",
    session_id: value.session.id,
    project_id: value.session.project_id,
    demand_id: value.session.demand_id,
    acceptance_id: value.session.acceptance_id,
    confirmation_id: "confirmation_1",
    selected_route: "implementation_correction",
    current_delivery_disposition: null,
    proposal_hash: "proposal-hash",
    context_hash: value.session.context_hash,
    output_refs: {
      replacement_task_id: "task_replacement_1",
      replacement_contract_id: "contract_replacement_1"
    },
    presentation: value.session.presentation,
    presentation_acknowledgement_id: value.session.presentation_acknowledgement_id,
    record_path: ".ai-dev/change-intake/demand_1/intake_1/record.md",
    record_hash: "record-hash",
    created_at: "2026-07-14 10:00:00"
  };
  value.integrity.record_current = true;
  return value;
}

function changeIntakePolicy(): SystemLoopPolicy {
  return {
    policy_id: "system.change-intake",
    version: "1.0.0",
    content_hash: "change-policy-hash",
    contract_path: "docs/contracts/CHANGE_INTAKE_LOOP_CONTRACT_V1.json",
    allow_project_execution: false,
    presentation: {
      reference: {
        policy_id: "system.change-intake",
        policy_version: "1.0.0",
        policy_hash: "change-policy-hash",
        locale: "zh-CN",
        presentation_version: "1.0.0",
        presentation_hash: "change-presentation-hash"
      },
      sections: {
        title: "变更受理循环合同",
        goal: "先澄清变更意图，再由用户确认后续路线。",
        authority: ["只允许写入受控规划对象"],
        confirmations: ["用户明确确认变更路线"],
        forbidden_operations: ["不得修改产品文件", "不得启动任务"]
      }
    }
  };
}
