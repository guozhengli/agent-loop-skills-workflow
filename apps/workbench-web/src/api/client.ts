export interface HealthResponse {
  status: "ok";
  service: "workbench-api";
}

export interface Project {
  id: string;
  name: string;
  root_path: string;
  ai_dev_path: string;
  status: "active" | "archived";
}

export interface PolicyReference {
  policy_id: string;
  version: string;
  content_hash: string;
}

export interface SystemLoopPolicy extends PolicyReference {
  contract_path: string;
  allow_project_execution: boolean;
}

export interface PolicyAcknowledgement {
  id: string;
  project_id: string;
  policy: PolicyReference;
}

export interface PolicyAcknowledgementStatus {
  acknowledged: boolean;
  policy: PolicyReference;
  acknowledgement: PolicyAcknowledgement | null;
}

export interface Demand {
  id: string;
  project_id: string;
  title: string;
  raw_text: string;
  status: string;
  is_current: boolean;
}

export interface DiscoverySession {
  id: string;
  project_id: string;
  demand_id: string;
  policy_id: string;
  policy_version: string;
  policy_hash: string;
  acknowledgement_id: string;
  status: string;
  resume_status: string | null;
  no_progress_count: number;
}

export interface DiscoveryDomainState {
  session_id: string;
  domain: string;
  status: string;
  reason: string | null;
  focused_attempts: number;
}

export interface DiscoveryReadinessGateState {
  session_id: string;
  gate: string;
  passed: boolean;
  evidence_summary: string | null;
}

export interface DiscoveryWorkbenchSnapshot {
  session: DiscoverySession;
  demand: Demand;
  domains: DiscoveryDomainState[];
  readiness_gates: DiscoveryReadinessGateState[];
  confirmations: Record<string, boolean>;
  open_decision_count: number;
  execution_allowed: false;
}

export interface ConfirmationRecord {
  id: string;
  session_id: string;
  checkpoint: string;
  subject_type: string;
  subject_id: string;
  subject_hash: string;
}

export interface SourceOfTruthFileView {
  name: string;
  path: string;
  content: string;
}

export interface SourceOfTruthSnapshotView {
  id: string;
  version: number;
  status: "draft" | "frozen" | "current" | "superseded";
  content_hash: string;
}

export interface SourceOfTruthView {
  demand_id: string;
  mode: "draft" | "frozen";
  content_hash: string;
  snapshot: SourceOfTruthSnapshotView | null;
  files: SourceOfTruthFileView[];
}

export interface DecisionBoundary {
  allows_execution: boolean;
  autonomous_decisions: string[];
  requires_human: string[];
  forbidden_actions: string[];
}

export interface ExecutionBudgets {
  max_attempts: number;
  max_wall_clock_seconds: number;
  no_progress_attempts: number;
  command_timeout_seconds: number;
  max_output_bytes: number;
  max_agent_turns: number;
}

export interface TaskLoopContractTerms {
  loop_type: string;
  goal: string;
  inputs: string[];
  allowed_actions: string[];
  forbidden_actions: string[];
  success_criteria: string[];
  stop_conditions: string[];
  violation_conditions: string[];
  retry_policy: Record<string, unknown>;
  human_decision_points: string[];
  evidence_required: string[];
  downstream_effects: string[];
  decision_boundary: DecisionBoundary;
  budgets: ExecutionBudgets;
}

export interface LoopContractReview {
  id: string;
  task_id: string;
  task_title: string;
  task_body: string;
  status: "draft" | "confirmed" | "rejected" | "superseded";
  source_snapshot_id: string;
  source_snapshot_hash: string;
  task_context_hash: string;
  terms: TaskLoopContractTerms;
  execution_authorized: boolean;
}

type FetchLike = (input: RequestInfo | URL, init?: RequestInit) => Promise<Response>;

export class WorkbenchApiError extends Error {
  constructor(
    public readonly status: number,
    message: string
  ) {
    super(message);
  }
}

export const WORKBENCH_TOKEN_STORAGE_KEY = "workbench.write-token";

export function captureWorkbenchToken(
  location: Location = window.location,
  history: History = window.history,
  storage: Storage = window.sessionStorage
) {
  const url = new URL(location.href);
  const fragment = new URLSearchParams(url.hash.slice(1));
  const token = fragment.get("workbench_token");
  if (!token) {
    return;
  }

  storage.setItem(WORKBENCH_TOKEN_STORAGE_KEY, token);
  fragment.delete("workbench_token");
  url.hash = fragment.size > 0 ? fragment.toString() : "";
  history.replaceState(history.state, "", `${url.pathname}${url.search}${url.hash}`);
}

export function workbenchFetch(
  input: RequestInfo | URL,
  init: RequestInit = {},
  fetcher: FetchLike = fetch
) {
  const method = (init.method ?? "GET").toUpperCase();
  if (["GET", "HEAD", "OPTIONS"].includes(method)) {
    return fetcher(input, init);
  }

  const token = window.sessionStorage.getItem(WORKBENCH_TOKEN_STORAGE_KEY);
  const headers = new Headers(init.headers);
  if (token) {
    headers.set("X-Workbench-Token", token);
  }
  return fetcher(input, { ...init, headers });
}

async function jsonRequest<T>(
  input: RequestInfo | URL,
  init: RequestInit,
  fetcher: FetchLike = fetch
): Promise<T> {
  const response = await workbenchFetch(input, init, fetcher);
  if (!response.ok) {
    let message = `Workbench request failed: ${response.status}`;
    try {
      const payload = (await response.json()) as { error?: string };
      if (payload.error) {
        message = payload.error;
      }
    } catch {
      // Keep the status-based fallback for non-JSON failures.
    }
    throw new WorkbenchApiError(response.status, message);
  }
  return response.json() as Promise<T>;
}

function jsonBody(body: unknown): RequestInit {
  return {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body)
  };
}

export async function fetchHealth(fetcher: FetchLike = fetch): Promise<HealthResponse> {
  const response = await fetcher("/api/health");

  if (!response.ok) {
    throw new Error(`Health check failed: ${response.status}`);
  }

  return response.json() as Promise<HealthResponse>;
}

export function listProjects(fetcher: FetchLike = fetch) {
  return jsonRequest<Project[]>("/api/projects", { method: "GET" }, fetcher);
}

export function createProject(
  request: { name: string; root_path: string },
  fetcher: FetchLike = fetch
) {
  return jsonRequest<Project>("/api/projects", jsonBody(request), fetcher);
}

export function getDiscoveryPolicy(fetcher: FetchLike = fetch) {
  return jsonRequest<SystemLoopPolicy>(
    "/api/system-loop-policies/system.demand-discovery/versions/1.0.0",
    { method: "GET" },
    fetcher
  );
}

export function getPolicyAcknowledgementStatus(
  projectId: string,
  fetcher: FetchLike = fetch
) {
  return jsonRequest<PolicyAcknowledgementStatus>(
    `/api/projects/${projectId}/policy-acknowledgements`,
    { method: "GET" },
    fetcher
  );
}

export function acknowledgeDiscoveryPolicy(
  projectId: string,
  policy: PolicyReference,
  fetcher: FetchLike = fetch
) {
  return jsonRequest<PolicyAcknowledgement>(
    `/api/projects/${projectId}/policy-acknowledgements`,
    jsonBody(policy),
    fetcher
  );
}

export function listDemands(projectId: string, fetcher: FetchLike = fetch) {
  return jsonRequest<Demand[]>(
    `/api/projects/${projectId}/demands`,
    { method: "GET" },
    fetcher
  );
}

export function createDemand(
  projectId: string,
  request: { title: string; raw_text: string },
  fetcher: FetchLike = fetch
) {
  return jsonRequest<Demand>(
    `/api/projects/${projectId}/demands`,
    jsonBody(request),
    fetcher
  );
}

export function createDiscoverySession(
  demandId: string,
  policy: PolicyReference,
  fetcher: FetchLike = fetch
) {
  return jsonRequest<DiscoverySession>(
    `/api/demands/${demandId}/discovery-sessions`,
    jsonBody(policy),
    fetcher
  );
}

export function confirmDiscoveryCheckpoint(
  sessionId: string,
  checkpoint: string,
  subject: Pick<ConfirmationRecord, "subject_type" | "subject_id" | "subject_hash">,
  fetcher: FetchLike = fetch
) {
  return jsonRequest<ConfirmationRecord>(
    `/api/discovery-sessions/${sessionId}/checkpoints/${checkpoint}/confirm`,
    jsonBody(subject),
    fetcher
  );
}

export function getSourceOfTruth(demandId: string, fetcher: FetchLike = fetch) {
  return jsonRequest<SourceOfTruthView>(
    `/api/demands/${demandId}/source-of-truth`,
    { method: "GET" },
    fetcher
  );
}

export function freezeSourceOfTruth(demandId: string, fetcher: FetchLike = fetch) {
  return jsonRequest<SourceOfTruthSnapshotView>(
    `/api/demands/${demandId}/source-of-truth/freeze`,
    jsonBody({}),
    fetcher
  );
}

export function listLoopContracts(demandId: string, fetcher: FetchLike = fetch) {
  return jsonRequest<LoopContractReview[]>(
    `/api/demands/${demandId}/loop-contracts`,
    { method: "GET" },
    fetcher
  );
}

export function confirmLoopContract(contractId: string, fetcher: FetchLike = fetch) {
  return jsonRequest<LoopContractReview>(
    `/api/loop-contracts/${contractId}/confirm`,
    jsonBody({}),
    fetcher
  );
}

export async function getLatestDiscovery(
  demandId: string,
  fetcher: FetchLike = fetch
) {
  try {
    return await jsonRequest<DiscoveryWorkbenchSnapshot>(
      `/api/demands/${demandId}/discovery-sessions/latest`,
      { method: "GET" },
      fetcher
    );
  } catch (error) {
    if (error instanceof WorkbenchApiError && error.status === 404) {
      return null;
    }
    throw error;
  }
}
