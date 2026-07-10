import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type {
  Demand,
  DiscoveryWorkbenchSnapshot,
  PolicyReference,
  Project,
  SystemLoopPolicy
} from "../api/client";
import { AppShell, type WorkbenchApi } from "./AppShell";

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
    ...overrides
  };
}

describe("AppShell", () => {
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
});
