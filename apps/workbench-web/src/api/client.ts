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

export interface PolicyPresentationReference {
  policy_id: string;
  policy_version: string;
  policy_hash: string;
  locale: "zh-CN";
  presentation_version: string;
  presentation_hash: string;
}

export interface PolicyPresentationSections {
  title: string;
  goal: string;
  authority: string[];
  confirmations: string[];
  forbidden_operations: string[];
  [key: string]: unknown;
}

export interface PolicyPresentation {
  reference: PolicyPresentationReference;
  sections: PolicyPresentationSections;
}

export interface SystemLoopPolicy extends PolicyReference {
  contract_path: string;
  allow_project_execution: boolean;
  presentation: PolicyPresentation;
}

export interface PolicyAcknowledgement {
  id: string;
  project_id: string;
  policy: PolicyReference;
}

export interface PolicyPresentationAcknowledgement {
  id: string;
  project_id: string;
  presentation: PolicyPresentationReference;
}

export interface PolicyAcknowledgementStatus {
  acknowledged: boolean;
  policy: PolicyReference;
  acknowledgement: PolicyAcknowledgement | null;
  presentation: PolicyPresentationReference;
  presentation_acknowledged: boolean;
  presentation_acknowledgement: PolicyPresentationAcknowledgement | null;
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
  presentation_locale: string;
  presentation_version: string;
  presentation_hash: string;
  presentation_acknowledgement_id: string;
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

export type RunStatus =
  | "queued"
  | "preparing"
  | "running"
  | "verifying"
  | "reviewing"
  | "passed"
  | "failed"
  | "cancelled"
  | "blocked"
  | "policy_violation";

export interface RunSummary {
  id: string;
  task_id: string;
  demand_id: string;
  project_id: string;
  loop_contract_id: string;
  source_snapshot_id: string;
  source_snapshot_hash: string;
  task_context_hash: string;
  adapter_kind: string;
  status: RunStatus;
  stage: string;
  attempt: number;
  cancellation_requested_at: string | null;
  started_at: string | null;
  finished_at: string | null;
  stop_reason: string | null;
}

export interface TaskEvidenceTask {
  id: string;
  title: string;
  body: string;
  status: string;
}

export interface TaskEvidenceDemand {
  id: string;
  title: string;
  status: string;
}

export interface TaskEvidenceRun {
  id: string;
  status: RunStatus;
  attempt: number;
  adapter_kind: string;
  loop_contract_id: string;
  source_snapshot_id: string;
  source_snapshot_hash: string;
  task_context_hash: string;
  started_at: string | null;
  finished_at: string | null;
  stop_reason: string | null;
}

export interface TaskEvidenceBindings {
  current: boolean;
  source_of_truth_integrity: boolean;
  execution_authority_integrity: boolean;
  snapshot_id: string;
  snapshot_hash: string;
  snapshot_hash_matches: boolean;
  loop_contract_id: string | null;
  loop_contract_hash: string | null;
  contract_binding_matches: boolean;
  run_binding_matches: boolean;
  task_context_hash: string;
  task_context_matches: boolean;
}

export interface IntegrityStatus {
  status: string;
  reason: string | null;
}

export interface TaskEvidenceIteration {
  id: string;
  sequence: number;
  status: string;
  observed_state_hash: string;
  result: Record<string, unknown> | null;
  verification: Record<string, unknown> | null;
  reviewer: Record<string, unknown> | null;
  disposition: string | null;
}

export interface TaskEvidenceItem {
  id: string;
  kind: string;
  title: string;
  status: string;
  command: string | null;
  artifact_path: string | null;
  summary: string;
  metadata: Record<string, unknown>;
}

export interface TaskEvidenceArtifact {
  kind: string;
  path: string;
  expected_hash: string | null;
  actual_hash: string | null;
  integrity: string;
  content: string | null;
  content_truncated: boolean;
}

export interface AcceptanceRecord {
  id: string;
  project_id: string;
  demand_id: string;
  task_id: string;
  run_id: string;
  policy: PolicyReference;
  policy_acknowledgement_id: string;
  presentation: PolicyPresentationReference | null;
  presentation_acknowledgement_id: string | null;
  decision: "accepted" | "change_requested";
  reason: string | null;
  source_snapshot_id: string;
  source_snapshot_hash: string;
  task_context_hash: string;
  loop_contract_id: string;
  loop_contract_hash: string;
  evidence_manifest_hash: string;
  change_summary_hash: string;
  reviewer_result_hash: string;
  knowledge_candidate_id: string | null;
  record_path: string;
  record_hash: string;
  created_at: string;
}

export interface KnowledgeCandidate {
  id: string;
  project_id: string;
  demand_id: string | null;
  task_id: string | null;
  title: string;
  body: string;
  status: string;
  source_kind: string;
  usage_count: number;
  metadata: Record<string, unknown>;
  created_at: string;
}

export interface KnowledgeFeedback {
  id: string;
  knowledge_candidate_id: string;
  value: -1 | 1;
  note: string | null;
  created_at: string;
}

export interface RecordIntegrity extends IntegrityStatus {
  artifact: TaskEvidenceArtifact | null;
}

export interface TaskEvidence {
  task: TaskEvidenceTask;
  demand: TaskEvidenceDemand;
  run: TaskEvidenceRun | null;
  bindings: TaskEvidenceBindings;
  completion_integrity: IntegrityStatus;
  iterations: TaskEvidenceIteration[];
  evidence_items: TaskEvidenceItem[];
  artifacts: TaskEvidenceArtifact[];
  acceptance_policy: PolicyReference & {
    acknowledged: boolean;
    acknowledgement_id: string | null;
    presentation: PolicyPresentationReference;
    presentation_acknowledged: boolean;
    presentation_acknowledgement_id: string | null;
  };
  acceptance: AcceptanceRecord | null;
  acceptance_integrity: RecordIntegrity;
  knowledge_candidate: KnowledgeCandidate | null;
  knowledge_candidate_integrity: RecordIntegrity;
  feedback: KnowledgeFeedback | null;
}

export interface KnowledgeFeedbackResult {
  candidate: KnowledgeCandidate;
  feedback: KnowledgeFeedback;
}

export type FetchLike = (input: RequestInfo | URL, init?: RequestInit) => Promise<Response>;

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

  return authenticatedWorkbenchFetch(input, init, fetcher);
}

export function authenticatedWorkbenchFetch(
  input: RequestInfo | URL,
  init: RequestInit = {},
  fetcher: FetchLike = fetch
) {
  const token = window.sessionStorage.getItem(WORKBENCH_TOKEN_STORAGE_KEY);
  const headers = new Headers(init.headers);
  if (token) {
    headers.set("X-Workbench-Token", token);
  }
  return fetcher(input, { ...init, headers });
}

async function responseError(response: Response) {
  let message = `Workbench request failed: ${response.status}`;
  try {
    const payload = (await response.json()) as { error?: string };
    if (payload.error) {
      message = payload.error;
    }
  } catch {
    // Keep the status-based fallback for non-JSON failures.
  }
  return new WorkbenchApiError(response.status, message);
}

async function jsonRequest<T>(
  input: RequestInfo | URL,
  init: RequestInit,
  fetcher: FetchLike = fetch
): Promise<T> {
  const response = await workbenchFetch(input, init, fetcher);
  if (!response.ok) {
    throw await responseError(response);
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
    "/api/system-loop-policies/system.demand-discovery/versions/1.0.0?locale=zh-CN",
    { method: "GET" },
    fetcher
  );
}

export function getPolicyAcknowledgementStatus(
  projectId: string,
  fetcher?: FetchLike
): Promise<PolicyAcknowledgementStatus>;
export function getPolicyAcknowledgementStatus(
  projectId: string,
  policy: Pick<PolicyReference, "policy_id" | "version">,
  fetcher?: FetchLike
): Promise<PolicyAcknowledgementStatus>;
export function getPolicyAcknowledgementStatus(
  projectId: string,
  policyOrFetcher?: Pick<PolicyReference, "policy_id" | "version"> | FetchLike,
  explicitFetcher: FetchLike = fetch
) {
  const policy = typeof policyOrFetcher === "function" ? undefined : policyOrFetcher;
  const fetcher = typeof policyOrFetcher === "function" ? policyOrFetcher : explicitFetcher;
  const query = `?${new URLSearchParams({
    locale: "zh-CN",
    ...(policy ? {
      policy_id: policy.policy_id,
      version: policy.version
    } : {})
  })}`;
  return jsonRequest<PolicyAcknowledgementStatus>(
    `/api/projects/${encodeURIComponent(projectId)}/policy-acknowledgements${query}`,
    { method: "GET" },
    fetcher
  );
}

export function acknowledgePolicy(
  projectId: string,
  policy: PolicyReference,
  fetcher: FetchLike = fetch
) {
  return jsonRequest<PolicyAcknowledgement>(
    `/api/projects/${encodeURIComponent(projectId)}/policy-acknowledgements`,
    jsonBody(policy),
    fetcher
  );
}

export function acknowledgeDiscoveryPolicy(
  projectId: string,
  policy: PolicyReference,
  fetcher: FetchLike = fetch
) {
  return acknowledgePolicy(projectId, policy, fetcher);
}

export function acknowledgePolicyPresentation(
  projectId: string,
  presentation: PolicyPresentationReference,
  fetcher: FetchLike = fetch
) {
  return jsonRequest<PolicyPresentationAcknowledgement>(
    `/api/projects/${encodeURIComponent(projectId)}/policy-presentation-acknowledgements`,
    jsonBody(presentation),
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

export function startTaskRun(taskId: string, fetcher: FetchLike = fetch) {
  return jsonRequest<RunSummary>(
    `/api/tasks/${encodeURIComponent(taskId)}/runs`,
    jsonBody({}),
    fetcher
  );
}

export function getRun(runId: string, fetcher: FetchLike = fetch) {
  return jsonRequest<RunSummary>(
    `/api/runs/${encodeURIComponent(runId)}`,
    { method: "GET" },
    fetcher
  );
}

export function cancelRun(runId: string, fetcher: FetchLike = fetch) {
  return jsonRequest<RunSummary>(
    `/api/runs/${encodeURIComponent(runId)}/cancel`,
    jsonBody({}),
    fetcher
  );
}

export function getTaskEvidence(taskId: string, fetcher: FetchLike = fetch) {
  return jsonRequest<TaskEvidence>(
    `/api/tasks/${encodeURIComponent(taskId)}/evidence`,
    { method: "GET" },
    fetcher
  );
}

export function getAcceptancePolicy(fetcher: FetchLike = fetch) {
  return jsonRequest<SystemLoopPolicy>(
    "/api/system-loop-policies/system.acceptance/versions/1.0.0?locale=zh-CN",
    { method: "GET" },
    fetcher
  );
}

export function recordAcceptance(
  runId: string,
  decision: "accepted" | "change_requested",
  reason?: string,
  fetcher: FetchLike = fetch
) {
  return jsonRequest<AcceptanceRecord>(
    `/api/runs/${encodeURIComponent(runId)}/acceptance`,
    jsonBody({
      decision,
      ...(reason === undefined ? {} : { reason })
    }),
    fetcher
  );
}

export function recordKnowledgeFeedback(
  candidateId: string,
  value: -1 | 1,
  note?: string,
  fetcher: FetchLike = fetch
) {
  return jsonRequest<KnowledgeFeedbackResult>(
    `/api/knowledge-candidates/${encodeURIComponent(candidateId)}/feedback`,
    jsonBody({
      value,
      ...(note === undefined ? {} : { note })
    }),
    fetcher
  );
}

export function buildRunEventStreamUrl(runId: string, afterSequence: number) {
  const query = new URLSearchParams({ after_seq: Math.max(0, afterSequence).toString() });
  return `/api/runs/${encodeURIComponent(runId)}/events/stream?${query}`;
}

export async function fetchRunEventStream(
  runId: string,
  afterSequence: number,
  signal?: AbortSignal,
  fetcher: FetchLike = fetch
) {
  const response = await authenticatedWorkbenchFetch(
    buildRunEventStreamUrl(runId, afterSequence),
    {
      method: "GET",
      headers: { Accept: "text/event-stream" },
      signal
    },
    fetcher
  );
  if (!response.ok) {
    throw await responseError(response);
  }
  return response;
}
