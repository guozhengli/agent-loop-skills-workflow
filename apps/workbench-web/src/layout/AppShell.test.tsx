import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AcceptanceRecord,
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
  allow_project_execution: false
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
    getPolicyAcknowledgementStatus: vi.fn().mockResolvedValue({
      acknowledged: false,
      policy,
      acknowledgement: null
    }),
    acknowledgeDiscoveryPolicy: vi.fn().mockResolvedValue({
      id: "policy_ack_1",
      project_id: project.id,
      policy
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

    expect(await screen.findByRole("heading", { name: "Register local project" })).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("Project name"), {
      target: { value: "Agent Loop Workbench" }
    });
    fireEvent.change(screen.getByLabelText("Project root"), {
      target: { value: "/workspace/agent-loop" }
    });
    fireEvent.click(screen.getByRole("button", { name: "Register project" }));

    await waitFor(() => {
      expect(api.createProject).toHaveBeenCalledWith({
        name: "Agent Loop Workbench",
        root_path: "/workspace/agent-loop"
      });
    });
    expect(await screen.findByRole("heading", { name: "Confirm Demand Discovery policy" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /run/i })).not.toBeInTheDocument();
  });

  it("requires explicit policy acknowledgement before showing the demand composer", async () => {
    const api = createApi({ listProjects: vi.fn().mockResolvedValue([project]) });
    render(<AppShell api={api} />);

    expect(await screen.findByRole("heading", { name: "Confirm Demand Discovery policy" })).toBeInTheDocument();
    expect(screen.queryByLabelText("Demand details")).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Acknowledge policy" }));

    await waitFor(() => {
      expect(api.acknowledgeDiscoveryPolicy).toHaveBeenCalledWith(
        project.id,
        {
          policy_id: policy.policy_id,
          version: policy.version,
          content_hash: policy.content_hash
        } satisfies PolicyReference
      );
    });
    expect(await screen.findByRole("heading", { name: "Describe the demand" })).toBeInTheDocument();
  });

  it("creates a discovery session and renders the fixed engineering board", async () => {
    const api = createApi({
      listProjects: vi.fn().mockResolvedValue([project]),
      getPolicyAcknowledgementStatus: vi.fn().mockResolvedValue({
        acknowledged: true,
        policy,
        acknowledgement: {
          id: "policy_ack_1",
          project_id: project.id,
          policy
        }
      })
    });
    render(<AppShell api={api} />);

    expect(await screen.findByRole("heading", { name: "Describe the demand" })).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("Demand title"), {
      target: { value: demand.title }
    });
    fireEvent.change(screen.getByLabelText("Demand details"), {
      target: { value: demand.raw_text }
    });
    fireEvent.click(screen.getByRole("button", { name: "Start discovery" }));

    expect(await screen.findByRole("heading", { name: demand.title })).toBeInTheDocument();
    const domains = within(screen.getByRole("complementary", { name: "Discovery domains" }));
    expect(domains.getByText("Product intent")).toBeInTheDocument();
    expect(domains.getByText("Risks & assumptions")).toBeInTheDocument();
    expect(domains.getAllByText("Unresolved")).toHaveLength(11);
    const inspector = within(screen.getByRole("complementary", { name: "Source and evidence" }));
    expect(inspector.getByText("Execution locked")).toBeInTheDocument();
    expect(screen.getByText("No executing demand")).toBeInTheDocument();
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
      getPolicyAcknowledgementStatus: vi.fn().mockResolvedValue({
        acknowledged: true,
        policy,
        acknowledgement: { id: "policy_ack_1", project_id: project.id, policy }
      }),
      createDemand: vi.fn().mockResolvedValue(draftDemand),
      createDiscoverySession: createSession
    });
    render(<AppShell api={api} />);

    await screen.findByRole("heading", { name: "Describe the demand" });
    fireEvent.change(screen.getByLabelText("Demand title"), { target: { value: demand.title } });
    fireEvent.change(screen.getByLabelText("Demand details"), { target: { value: demand.raw_text } });
    fireEvent.click(screen.getByRole("button", { name: "Start discovery" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("temporarily unavailable");
    fireEvent.click(screen.getByRole("button", { name: "Retry discovery" }));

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
      getPolicyAcknowledgementStatus: vi.fn().mockResolvedValue({
        acknowledged: true,
        policy,
        acknowledgement: { id: "policy_ack_1", project_id: project.id, policy }
      }),
      listDemands: vi.fn().mockImplementation((projectId: string) =>
        projectId === secondProject.id ? secondDemands : Promise.resolve([demand])
      )
    });
    render(<AppShell api={api} />);

    expect(await screen.findByRole("heading", { name: demand.title })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: new RegExp(`^${secondProject.name}`) }));

    expect(screen.getByRole("status")).toHaveTextContent("Loading workbench state");
    expect(screen.queryByRole("heading", { name: demand.title })).not.toBeInTheDocument();
    expect(screen.queryByText(demand.raw_text)).not.toBeInTheDocument();

    resolveSecondDemands([]);
    expect(await screen.findByRole("heading", { name: "Describe the demand" })).toBeInTheDocument();
  });

  it("loads the synchronized Source of Truth into the inspector", async () => {
    const api = createApi({
      listProjects: vi.fn().mockResolvedValue([project]),
      getPolicyAcknowledgementStatus: vi.fn().mockResolvedValue({
        acknowledged: true,
        policy,
        acknowledgement: { id: "policy_ack_1", project_id: project.id, policy }
      }),
      listDemands: vi.fn().mockResolvedValue([demand])
    });
    render(<AppShell api={api} />);

    await screen.findByRole("heading", { name: demand.title });
    fireEvent.click(screen.getByRole("button", { name: "Source" }));

    expect(screen.getByText((_, node) => node?.tagName === "CODE" && Boolean(node.textContent?.includes("Confirmed product scope")))).toBeInTheDocument();
    expect(api.getSourceOfTruth).toHaveBeenCalledWith(demand.id);
  });

  it("requires one explicit freeze action and refreshes the guarded context", async () => {
    const awaitingFreeze = createSnapshot();
    awaitingFreeze.session.status = "awaiting_freeze_confirmation";
    const api = createApi({
      listProjects: vi.fn().mockResolvedValue([project]),
      getPolicyAcknowledgementStatus: vi.fn().mockResolvedValue({
        acknowledged: true,
        policy,
        acknowledgement: { id: "policy_ack_1", project_id: project.id, policy }
      }),
      listDemands: vi.fn().mockResolvedValue([demand]),
      getLatestDiscovery: vi.fn().mockResolvedValue(awaitingFreeze)
    });
    render(<AppShell api={api} />);

    fireEvent.click(await screen.findByRole("button", { name: "Confirm and freeze" }));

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
      getPolicyAcknowledgementStatus: vi.fn().mockResolvedValue({
        acknowledged: true,
        policy,
        acknowledgement: { id: "policy_ack_1", project_id: project.id, policy }
      }),
      listDemands: vi.fn().mockResolvedValue([{ ...demand, status: "planned" }]),
      getLatestDiscovery: vi.fn().mockResolvedValue(completed),
      listLoopContracts: vi.fn().mockResolvedValue([createContract()])
    });
    render(<AppShell api={api} />);

    expect(await screen.findByRole("heading", { name: "Implement vertical slice" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Run task" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Confirm task contract" })).toBeEnabled();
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
      getPolicyAcknowledgementStatus: vi.fn().mockResolvedValue({
        acknowledged: true,
        policy,
        acknowledgement: { id: "policy_ack_1", project_id: project.id, policy }
      }),
      listDemands: vi.fn().mockResolvedValue([{ ...demand, status: "planned" }]),
      getLatestDiscovery: vi.fn().mockResolvedValue(completed),
      listLoopContracts: vi.fn().mockResolvedValue([createContract()]),
      confirmLoopContract: vi.fn().mockResolvedValue(confirmedContract)
    });
    render(<AppShell api={api} />);

    fireEvent.click(await screen.findByRole("button", { name: "Confirm task contract" }));

    const sidebar = within(screen.getByRole("complementary", { name: "Projects" }));
    expect(await sidebar.findByText("Contract confirmed")).toBeInTheDocument();
    expect(sidebar.getByText("Coordinator is next gate")).toBeInTheDocument();
  });

  it("ignores a stale demand response after the user selects another demand", async () => {
    const secondDemand = { ...demand, id: "demand_2", title: "Second demand" };
    let resolveSecond: (snapshot: DiscoveryWorkbenchSnapshot) => void = () => undefined;
    const delayedSecond = new Promise<DiscoveryWorkbenchSnapshot>((resolve) => {
      resolveSecond = resolve;
    });
    const api = createApi({
      listProjects: vi.fn().mockResolvedValue([project]),
      getPolicyAcknowledgementStatus: vi.fn().mockResolvedValue({
        acknowledged: true,
        policy,
        acknowledgement: { id: "policy_ack_1", project_id: project.id, policy }
      }),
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

    fireEvent.click(await screen.findByRole("button", { name: "Run task" }));

    await waitFor(() => expect(api.startTaskRun).toHaveBeenCalledWith("task_1"));
    expect(await screen.findByText("Codex-backed task loop")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Cancel run" })).toBeInTheDocument();
    expect(screen.queryByText(/coordinator is not connected/i)).not.toBeInTheDocument();
  });

  it("restores the latest passed run and exposes the Evidence inspector after reload", async () => {
    const restored = evidenceFixture();
    const api = executionShellApi({
      getTaskEvidence: vi.fn().mockResolvedValue(restored),
      getRun: vi.fn().mockResolvedValue(runSummary("passed"))
    });
    render(<AppShell api={api} />);

    expect(await screen.findByText("Run passed")).toBeInTheDocument();
    const sidebar = within(screen.getByRole("complementary", { name: "Projects" }));
    expect(await sidebar.findByText("awaiting_acceptance")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Evidence" }));

    expect(screen.getByText("Binding integrity")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Accept" })).toBeInTheDocument();
    expect(mockedUseRunEventStream).toHaveBeenCalledWith("run_1", expect.any(Object));
  });

  it("restores an immutable acceptance record after reload", async () => {
    const restored = evidenceFixture();
    restored.acceptance = acceptanceRecord("accepted");
    restored.acceptance_integrity = { status: "valid", reason: null, artifact: null };
    const api = executionShellApi({ getTaskEvidence: vi.fn().mockResolvedValue(restored) });
    render(<AppShell api={api} />);

    await screen.findByText("Run passed");
    fireEvent.click(screen.getByRole("button", { name: "Evidence" }));

    expect(screen.getByRole("region", { name: "Acceptance record" })).toHaveTextContent("accepted");
    expect(screen.queryByRole("button", { name: "Accept" })).not.toBeInTheDocument();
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

    await screen.findByText("Run passed");
    fireEvent.click(screen.getByRole("button", { name: "Evidence" }));
    fireEvent.click(screen.getByRole("button", { name: "Request changes" }));
    fireEvent.change(screen.getByLabelText("Change request reason"), {
      target: { value: "Tighten the edge case" }
    });
    fireEvent.click(screen.getByRole("button", { name: "Submit change request" }));

    await waitFor(() => expect(api.recordAcceptance).toHaveBeenCalledWith(
      "run_1",
      "change_requested",
      "Tighten the edge case"
    ));
    expect(api.startTaskRun).not.toHaveBeenCalled();
    expect(await screen.findByText("Tighten the edge case")).toBeInTheDocument();
    expect(document.querySelector(".topbar-authority")).toHaveTextContent("Change requested");
    const sidebar = within(screen.getByRole("complementary", { name: "Projects" }));
    expect(sidebar.getByText("change_requested")).toBeInTheDocument();
    expect(sidebar.getByText("Execution locked")).toBeInTheDocument();
    expect(sidebar.getByText("New confirmed task loop required")).toBeInTheDocument();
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

    await screen.findByText("Run passed");
    fireEvent.click(screen.getByRole("button", { name: /Second demand/ }));

    await waitFor(() => expect(api.getTaskEvidence).toHaveBeenCalledWith("task_2"));
    await waitFor(() => {
      const lastCall = mockedUseRunEventStream.mock.calls.at(-1);
      expect(lastCall?.[0]).toBeNull();
    });
    expect(screen.queryByText("Run passed")).not.toBeInTheDocument();
  });

  it("keeps the run workspace before inspector content in mobile DOM order", async () => {
    const api = executionShellApi();
    render(<AppShell api={api} />);

    const runWorkspace = (await screen.findByText("Run passed")).closest(".workspace");
    const inspector = screen.getByRole("complementary", { name: "Source and evidence" });
    expect(runWorkspace).not.toBeNull();
    expect(runWorkspace!.compareDocumentPosition(inspector) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });
});

function acknowledgedDiscoveryPolicy() {
  return vi.fn().mockResolvedValue({
    acknowledged: true,
    policy,
    acknowledgement: { id: "policy_ack_1", project_id: project.id, policy }
  });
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
