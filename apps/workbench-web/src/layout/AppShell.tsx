import { AlertTriangle, Check, LoaderCircle, LockKeyhole } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import {
  acknowledgeDiscoveryPolicy,
  acknowledgePolicy,
  acknowledgePolicyPresentation,
  analyzeChangeIntake,
  cancelChangeIntake,
  cancelRun,
  confirmChangeIntakeRoute,
  confirmDiscoveryCheckpoint,
  confirmLoopContract,
  createDemand,
  createDiscoverySession,
  createProject,
  freezeSourceOfTruth,
  getAcceptancePolicy,
  getChangeIntake,
  getChangeIntakeForAcceptance,
  getChangeIntakePolicy,
  getDiscoveryPolicy,
  getLatestDiscovery,
  getPolicyAcknowledgementStatus,
  getRun,
  getSourceOfTruth,
  getTaskEvidence,
  listDemands,
  listLoopContracts,
  listProjects,
  materializeChangeIntake,
  pauseChangeIntake,
  recordChangeIntakeInteraction,
  recordAcceptance,
  recordKnowledgeFeedback,
  resumeChangeIntake,
  retryChangeIntakeMaterialization,
  startChangeIntake,
  startTaskRun,
  type Demand,
  type DiscoveryWorkbenchSnapshot,
  type LoopContractReview,
  type PolicyAcknowledgementStatus,
  type PolicyReference,
  type Project,
  type SourceOfTruthView,
  type SystemLoopPolicy,
  type TaskEvidence,
  WorkbenchApiError
} from "../api/client";
import { type AcceptanceActions } from "../features/acceptance/AcceptanceBar";
import { ChangeIntakeWorkspace } from "../features/change-intake/ChangeIntakeWorkspace";
import { type ChangeIntakeApi, useChangeIntake } from "../features/change-intake/useChangeIntake";
import { DemandComposer } from "../features/demands/DemandComposer";
import { LoopContractReview as LoopContractReviewPage } from "../features/contracts/LoopContractReview";
import { DiscoveryBoard } from "../features/discovery/DiscoveryBoard";
import { PolicyGate } from "../features/policy/PolicyGate";
import { ProjectRegistration } from "../features/projects/ProjectRegistration";
import { RunWorkspace } from "../features/runs/RunWorkspace";
import { useTaskExecution, type TaskExecutionApi } from "../features/runs/useTaskExecution";
import { localizedRequestError, zhCN } from "../localization/zh-CN";
import { InspectorPanel } from "./InspectorPanel";
import { ProjectSidebar, type ExecutionAuthorityView } from "./ProjectSidebar";

export interface WorkbenchApi extends TaskExecutionApi, AcceptanceActions, ChangeIntakeApi {
  listProjects: typeof listProjects;
  createProject: typeof createProject;
  getDiscoveryPolicy: typeof getDiscoveryPolicy;
  getPolicyAcknowledgementStatus: typeof getPolicyAcknowledgementStatus;
  acknowledgeDiscoveryPolicy: typeof acknowledgeDiscoveryPolicy;
  acknowledgePolicyPresentation: typeof acknowledgePolicyPresentation;
  listDemands: typeof listDemands;
  createDemand: typeof createDemand;
  createDiscoverySession: typeof createDiscoverySession;
  getLatestDiscovery: typeof getLatestDiscovery;
  getSourceOfTruth: typeof getSourceOfTruth;
  confirmDiscoveryCheckpoint: typeof confirmDiscoveryCheckpoint;
  freezeSourceOfTruth: typeof freezeSourceOfTruth;
  listLoopContracts: typeof listLoopContracts;
  confirmLoopContract: typeof confirmLoopContract;
  recordKnowledgeFeedback: typeof recordKnowledgeFeedback;
}

const defaultApi: WorkbenchApi = {
  listProjects,
  createProject,
  getDiscoveryPolicy,
  getPolicyAcknowledgementStatus,
  acknowledgeDiscoveryPolicy,
  acknowledgePolicyPresentation,
  listDemands,
  createDemand,
  createDiscoverySession,
  getLatestDiscovery,
  getSourceOfTruth,
  confirmDiscoveryCheckpoint,
  freezeSourceOfTruth,
  listLoopContracts,
  confirmLoopContract,
  startTaskRun,
  getRun,
  cancelRun,
  getTaskEvidence,
  getAcceptancePolicy,
  getChangeIntakePolicy,
  getChangeIntakeForAcceptance,
  startChangeIntake,
  getChangeIntake,
  recordChangeIntakeInteraction,
  analyzeChangeIntake,
  confirmChangeIntakeRoute,
  materializeChangeIntake,
  retryChangeIntakeMaterialization,
  pauseChangeIntake,
  resumeChangeIntake,
  cancelChangeIntake,
  acknowledgePolicy,
  recordAcceptance,
  recordKnowledgeFeedback
};

type WorkspaceMode =
  | { kind: "demand" }
  | { kind: "run"; taskId: string }
  | { kind: "change_intake"; intakeId: string };

export function AppShell({ api = defaultApi }: { api?: WorkbenchApi }) {
  const [projects, setProjects] = useState<Project[]>([]);
  const [selectedProjectId, setSelectedProjectId] = useState<string | null>(null);
  const [policy, setPolicy] = useState<SystemLoopPolicy | null>(null);
  const [policyStatus, setPolicyStatus] = useState<PolicyAcknowledgementStatus | null>(null);
  const [demands, setDemands] = useState<Demand[]>([]);
  const [selectedDemandId, setSelectedDemandId] = useState<string | null>(null);
  const [snapshot, setSnapshot] = useState<DiscoveryWorkbenchSnapshot | null>(null);
  const [sourceOfTruth, setSourceOfTruth] = useState<SourceOfTruthView | null>(null);
  const [contracts, setContracts] = useState<LoopContractReview[]>([]);
  const [selectedTaskId, setSelectedTaskId] = useState<string | null>(null);
  const [pendingRunTaskId, setPendingRunTaskId] = useState<string | null>(null);
  const [workspaceMode, setWorkspaceMode] = useState<WorkspaceMode>({ kind: "demand" });
  const [pendingDiscoveryDemand, setPendingDiscoveryDemand] = useState<Demand | null>(null);
  const [showProjectRegistration, setShowProjectRegistration] = useState(false);
  const [booting, setBooting] = useState(true);
  const [loadingContext, setLoadingContext] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const selectedDemandRef = useRef<string | null>(null);

  const selectedProject = useMemo(
    () => projects.find((project) => project.id === selectedProjectId) ?? null,
    [projects, selectedProjectId]
  );
  const selectedDemand = useMemo(
    () => demands.find((demand) => demand.id === selectedDemandId) ?? snapshot?.demand ?? null,
    [demands, selectedDemandId, snapshot]
  );
  const authorizedTaskId = useMemo(
    () => contracts.find((contract) => contract.execution_authorized)?.task_id ?? null,
    [contracts]
  );
  const activeTaskId = selectedTaskId && contracts.some((contract) => contract.task_id === selectedTaskId)
    ? selectedTaskId
    : authorizedTaskId;
  const activeContract = contracts.find((contract) => contract.task_id === activeTaskId) ?? null;
  const execution = useTaskExecution(activeTaskId, api);
  const changeIntake = useChangeIntake(
    selectedDemandId,
    workspaceMode.kind === "change_intake" ? workspaceMode.intakeId : null,
    api
  );
  const executionAuthority = authorityView(
    contracts,
    execution.evidence,
    workspaceMode.kind === "change_intake"
  );

  useEffect(() => {
    const evidence = execution.evidence;
    if (!evidence) return;
    setDemands((current) => {
      let changed = false;
      const next = current.map((demand) => {
        if (
          demand.id !== evidence.demand.id ||
          demand.status === evidence.demand.status
        ) return demand;
        changed = true;
        return { ...demand, status: evidence.demand.status };
      });
      return changed ? next : current;
    });
  }, [execution.evidence]);

  useEffect(() => {
    let active = true;
    Promise.all([api.listProjects(), api.getDiscoveryPolicy()])
      .then(([loadedProjects, loadedPolicy]) => {
        if (!active) return;
        setProjects(loadedProjects);
        setPolicy(loadedPolicy);
        setSelectedProjectId(loadedProjects[0]?.id ?? null);
        setShowProjectRegistration(loadedProjects.length === 0);
      })
      .catch((reason) => active && setError(errorMessage(reason)))
      .finally(() => active && setBooting(false));
    return () => {
      active = false;
    };
  }, [api]);

  useEffect(() => {
    if (!selectedProjectId) {
      setPolicyStatus(null);
      setDemands([]);
      setSelectedDemandId(null);
      selectedDemandRef.current = null;
      setSnapshot(null);
      setSourceOfTruth(null);
      setContracts([]);
      setSelectedTaskId(null);
      setPendingRunTaskId(null);
      setPendingDiscoveryDemand(null);
      setWorkspaceMode({ kind: "demand" });
      return;
    }

    let active = true;
    setLoadingContext(true);
    setError(null);
    setPolicyStatus(null);
    setDemands([]);
    setSelectedDemandId(null);
    setSnapshot(null);
    setSourceOfTruth(null);
    setContracts([]);
    setSelectedTaskId(null);
    setPendingRunTaskId(null);
    setPendingDiscoveryDemand(null);
    setWorkspaceMode({ kind: "demand" });
    Promise.all([
      api.getPolicyAcknowledgementStatus(selectedProjectId),
      api.listDemands(selectedProjectId)
    ])
      .then(async ([status, loadedDemands]) => {
        if (!active) return;
        setPolicyStatus(status);
        setDemands(loadedDemands);
        const demand = loadedDemands.at(-1) ?? null;
        setSelectedDemandId(demand?.id ?? null);
        selectedDemandRef.current = demand?.id ?? null;
        setPendingDiscoveryDemand(demand?.status === "draft" ? demand : null);
        if (demand) {
          const latest = await api.getLatestDiscovery(demand.id);
          if (active) setSnapshot(latest);
          if (latest) {
            const [source, loadedContracts] = await Promise.all([
              api.getSourceOfTruth(demand.id),
              api.listLoopContracts(demand.id)
            ]);
            if (active) {
              setSourceOfTruth(source);
              setContracts(loadedContracts);
            }
          }
        } else {
          setSnapshot(null);
          setSourceOfTruth(null);
          setContracts([]);
        }
      })
      .catch((reason) => active && setError(errorMessage(reason)))
      .finally(() => active && setLoadingContext(false));
    return () => {
      active = false;
    };
  }, [api, selectedProjectId]);

  async function handleRegisterProject(input: { name: string; root_path: string }) {
    setSubmitting(true);
    setError(null);
    try {
      const project = await api.createProject(input);
      setProjects((current) => [...current, project]);
      setShowProjectRegistration(false);
      setSelectedProjectId(project.id);
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setSubmitting(false);
    }
  }

  async function handleAcknowledgePolicy() {
    if (!selectedProject || !policy) return;
    setSubmitting(true);
    setError(null);
    try {
      const acknowledgement = policyStatus?.acknowledgement ?? await api.acknowledgeDiscoveryPolicy(
        selectedProject.id,
        policyReference(policy)
      );
      const presentationAcknowledgement = policyStatus?.presentation_acknowledgement ?? await api.acknowledgePolicyPresentation(
        selectedProject.id,
        policy.presentation.reference
      );
      setPolicyStatus({
        acknowledged: true,
        policy: acknowledgement.policy,
        acknowledgement,
        presentation: presentationAcknowledgement.presentation,
        presentation_acknowledged: true,
        presentation_acknowledgement: presentationAcknowledgement
      });
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setSubmitting(false);
    }
  }

  async function handleCreateDemand(input: { title: string; raw_text: string }) {
    if (!selectedProject || !policyStatus?.acknowledged || !policyStatus.presentation_acknowledged) return;
    setSubmitting(true);
    setError(null);
    try {
      const demand = pendingDiscoveryDemand ?? await api.createDemand(selectedProject.id, input);
      if (!pendingDiscoveryDemand) {
        setPendingDiscoveryDemand(demand);
        setDemands((current) => [...current, demand]);
        setSelectedDemandId(demand.id);
        selectedDemandRef.current = demand.id;
      }
      await api.createDiscoverySession(demand.id, policyStatus.policy);
      const latest = await api.getLatestDiscovery(demand.id);
      const [source, loadedContracts] = latest
        ? await Promise.all([api.getSourceOfTruth(demand.id), api.listLoopContracts(demand.id)])
        : [null, [] as LoopContractReview[]];
      setDemands((current) => current.map((item) => item.id === demand.id ? latest?.demand ?? demand : item));
      setSelectedDemandId(demand.id);
      setSnapshot(latest);
      setSourceOfTruth(source);
      setContracts(loadedContracts);
      setPendingDiscoveryDemand(null);
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setSubmitting(false);
    }
  }

  async function handleSelectDemand(demandId: string) {
    setWorkspaceMode({ kind: "demand" });
    setSelectedDemandId(demandId);
    selectedDemandRef.current = demandId;
    const demand = demands.find((item) => item.id === demandId) ?? null;
    setPendingDiscoveryDemand(demand?.status === "draft" ? demand : null);
    setLoadingContext(true);
    setError(null);
    setSnapshot(null);
    setSourceOfTruth(null);
    setContracts([]);
    setSelectedTaskId(null);
    setPendingRunTaskId(null);
    try {
      await refreshDemandContext(demandId);
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setLoadingContext(false);
    }
  }

  async function refreshDemandContext(demandId: string) {
    const latest = await api.getLatestDiscovery(demandId);
    if (selectedDemandRef.current !== demandId) return;
    setSnapshot(latest);
    if (!latest) {
      setSourceOfTruth(null);
      setContracts([]);
      return;
    }
    const [source, loadedContracts] = await Promise.all([
      api.getSourceOfTruth(demandId),
      api.listLoopContracts(demandId)
    ]);
    if (selectedDemandRef.current !== demandId) return;
    setSourceOfTruth(source);
    setContracts(loadedContracts);
    setDemands((current) => current.map((item) => item.id === demandId ? latest.demand : item));
  }

  async function handleFreezeSourceOfTruth() {
    if (!snapshot || !selectedDemand) return;
    setSubmitting(true);
    setError(null);
    try {
      if (!snapshot.confirmations.source_of_truth_freeze_confirmation) {
        if (!sourceOfTruth || sourceOfTruth.mode !== "draft") {
          throw new Error("当前没有可供确认的事实源草稿。");
        }
        await api.confirmDiscoveryCheckpoint(
          snapshot.session.id,
          "source_of_truth_freeze_confirmation",
          {
            subject_type: "source_of_truth_draft",
            subject_id: selectedDemand.id,
            subject_hash: sourceOfTruth.content_hash
          }
        );
      }
      await api.freezeSourceOfTruth(selectedDemand.id);
      await refreshDemandContext(selectedDemand.id);
    } catch (reason) {
      setError(errorMessage(reason));
      await refreshDemandContext(selectedDemand.id).catch(() => undefined);
    } finally {
      setSubmitting(false);
    }
  }

  async function handleConfirmContract(contractId: string) {
    setSubmitting(true);
    setError(null);
    try {
      const confirmed = await api.confirmLoopContract(contractId);
      setContracts((current) => current.map((contract) => contract.id === contractId ? confirmed : contract));
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setSubmitting(false);
    }
  }

  function handleRunTask(taskId: string) {
    setError(null);
    setWorkspaceMode({ kind: "run", taskId });
    setSelectedTaskId(taskId);
    if (activeTaskId === taskId && !execution.loading) {
      void execution.start();
    } else {
      setPendingRunTaskId(taskId);
    }
  }

  useEffect(() => {
    if (!pendingRunTaskId || activeTaskId !== pendingRunTaskId || execution.loading) return;
    setPendingRunTaskId(null);
    void execution.start();
  }, [activeTaskId, execution.loading, execution.start, pendingRunTaskId]);

  useEffect(() => {
    if (!activeContract || !execution.run) return;
    setWorkspaceMode((current) => current.kind === "demand"
      ? { kind: "run", taskId: activeContract.task_id }
      : current);
  }, [activeContract, execution.run]);

  async function handleKnowledgeFeedback(candidateId: string, value: -1 | 1, note?: string) {
    const result = await api.recordKnowledgeFeedback(candidateId, value, note);
    if (execution.evidence?.knowledge_candidate?.id === candidateId) {
      execution.updateEvidence({
        ...execution.evidence,
        knowledge_candidate: result.candidate,
        feedback: result.feedback
      });
    }
    return result;
  }

  function handleEvidenceChange(nextEvidence: TaskEvidence) {
    execution.updateEvidence(nextEvidence);
  }

  async function handleContinueAfterChangeIntake(
    view: import("../api/client").ChangeIntakeWorkbenchView
  ) {
    if (!selectedDemandId || !view.record) return;
    setLoadingContext(true);
    setError(null);
    try {
      await refreshDemandContext(selectedDemandId);
      if (view.record.selected_route === "implementation_correction") {
        const replacementTaskId = view.record.output_refs.replacement_task_id;
        if (typeof replacementTaskId !== "string" || !replacementTaskId) {
          throw new Error("变更记录缺少新任务引用，无法继续合同确认。");
        }
        setSelectedTaskId(replacementTaskId);
      } else {
        setSelectedTaskId(null);
      }
      setWorkspaceMode({ kind: "demand" });
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setLoadingContext(false);
    }
  }

  const workspaceContent = (() => {
    if (booting || loadingContext) return <LoadingWorkspace />;
    if (showProjectRegistration || !selectedProject) {
      return <ProjectRegistration submitting={submitting} onSubmit={handleRegisterProject} />;
    }
    if (!policy || !policyStatus?.acknowledged || !policyStatus.presentation_acknowledged) {
      return (
        <PolicyGate
          policy={policy}
          submitting={submitting}
          onAcknowledge={handleAcknowledgePolicy}
        />
      );
    }
    if (workspaceMode.kind === "change_intake") {
      if (changeIntake.view) {
        return (
          <ChangeIntakeWorkspace
            view={changeIntake.view}
            actions={{
              ...changeIntake.actions,
              onBack: () => setWorkspaceMode(activeTaskId
                ? { kind: "run", taskId: activeTaskId }
                : { kind: "demand" }),
              onContinue: (view) => void handleContinueAfterChangeIntake(view)
            }}
            pendingAction={changeIntake.pendingAction}
            error={changeIntake.error}
          />
        );
      }
      return changeIntake.error
        ? (
          <section className="change-intake-load-error" role="alert">
            <AlertTriangle size={18} aria-hidden="true" />
            <strong>无法恢复变更受理</strong>
            <p>{changeIntake.error}</p>
            <button type="button" onClick={() => setWorkspaceMode(activeTaskId
              ? { kind: "run", taskId: activeTaskId }
              : { kind: "demand" })}>返回验收</button>
          </section>
        )
        : <LoadingWorkspace />;
    }
    if (workspaceMode.kind === "run" && activeContract && execution.run) {
      return (
        <RunWorkspace
          contract={activeContract}
          run={execution.run}
          evidence={execution.evidence}
          events={execution.events}
          streamStatus={execution.streamStatus}
          starting={execution.starting}
          cancelling={execution.cancelling}
          error={execution.error}
          onStart={() => void execution.start()}
          onCancel={() => void execution.cancel()}
        />
      );
    }
    if (snapshot?.session.status === "completed" && contracts.length > 0) {
      return (
        <LoopContractReviewPage
          contracts={contracts}
          preferredTaskId={activeTaskId}
          submitting={submitting}
          onSelectTask={setSelectedTaskId}
          onConfirm={handleConfirmContract}
          onRun={handleRunTask}
        />
      );
    }
    if (snapshot) {
      return (
        <DiscoveryBoard
          snapshot={snapshot}
          source={sourceOfTruth}
          submitting={submitting}
          onFreeze={handleFreezeSourceOfTruth}
        />
      );
    }
    if (selectedDemand) {
      return (
        <DemandComposer
          key={pendingDiscoveryDemand?.id ?? "new-demand"}
          project={selectedProject}
          pendingDemand={pendingDiscoveryDemand}
          submitting={submitting}
          onSubmit={handleCreateDemand}
        />
      );
    }
    return (
      <DemandComposer
        key={pendingDiscoveryDemand?.id ?? "new-demand"}
        project={selectedProject}
        pendingDemand={pendingDiscoveryDemand}
        submitting={submitting}
        onSubmit={handleCreateDemand}
      />
    );
  })();

  return (
    <div className="workbench-frame">
      <header className="topbar">
        <div className="topbar-brand">
          <span className="brand-mark">AL</span>
          <strong>{zhCN.appName}</strong>
        </div>
        <div className="topbar-context">
          <span>{selectedProject?.name ?? zhCN.localWorkspace}</span>
          <span className="breadcrumb-separator">/</span>
          <strong>{snapshot?.demand.title ?? selectedDemand?.title ?? zhCN.demandDiscovery}</strong>
        </div>
        <div className={`topbar-authority ${executionAuthority.state}`}>
          {executionAuthority.state === "accepted"
            ? <Check size={14} aria-hidden="true" />
            : <LockKeyhole size={14} aria-hidden="true" />}
          {executionAuthority.topbarLabel}
        </div>
      </header>

      <div className="app-shell">
        <ProjectSidebar
          projects={projects}
          selectedProjectId={selectedProjectId}
          demands={demands}
          selectedDemandId={selectedDemandId}
          onSelectProject={(projectId) => {
            setWorkspaceMode({ kind: "demand" });
            setShowProjectRegistration(false);
            setSelectedProjectId(projectId);
          }}
          onSelectDemand={handleSelectDemand}
          onCreateProject={() => setShowProjectRegistration(true)}
          executionAuthority={executionAuthority}
          activeChangeIntakeStatus={workspaceMode.kind === "change_intake"
            ? changeIntake.view?.session.status ?? null
            : null}
        />
        <main className="workspace" aria-label="当前需求工作区">
          {error && (
            <div className="error-banner" role="alert">
              <AlertTriangle size={16} aria-hidden="true" />
              <span>{error}</span>
            </div>
          )}
          {workspaceContent}
        </main>
        <InspectorPanel
          project={selectedProject}
          policy={policy}
          policyStatus={policyStatus}
          snapshot={snapshot}
          sourceOfTruth={sourceOfTruth}
          contracts={contracts}
          evidence={execution.evidence}
          executionAuthority={executionAuthority}
          acceptanceActions={api}
          changeIntakeActive={workspaceMode.kind === "change_intake"}
          changeIntakeView={changeIntake.view}
          onOpenChangeIntake={(view) => setWorkspaceMode({
            kind: "change_intake",
            intakeId: view.session.id
          })}
          onEvidenceChange={handleEvidenceChange}
          onKnowledgeFeedback={handleKnowledgeFeedback}
        />
      </div>
    </div>
  );
}

function authorityView(
  contracts: LoopContractReview[],
  evidence: TaskEvidence | null,
  changeIntakeActive: boolean
): ExecutionAuthorityView {
  if (changeIntakeActive) {
    return {
      state: "change_intake",
      topbarLabel: "变更受理中",
      sidebarLabel: "执行已锁定",
      detail: "变更受理期间禁止启动任务运行"
    };
  }
  if (
    evidence?.acceptance?.decision === "change_requested" ||
    evidence?.task.status === "change_requested" ||
    evidence?.demand.status === "change_requested"
  ) {
    return {
      state: "change_requested",
      topbarLabel: "已请求变更",
      sidebarLabel: "执行已锁定",
      detail: "需要新的已确认任务循环"
    };
  }
  if (
    evidence?.acceptance?.decision === "accepted" ||
    evidence?.demand.status === "accepted"
  ) {
    return {
      state: "accepted",
      topbarLabel: "任务已接受",
      sidebarLabel: "任务已接受",
      detail: "任务循环已闭环"
    };
  }
  if (contracts.some((contract) => contract.execution_authorized)) {
    return {
      state: "authorized",
      topbarLabel: "合同已确认",
      sidebarLabel: "合同已确认",
      detail: "下一步由协调器守门"
    };
  }
  return {
    state: "locked",
    topbarLabel: "仅限规划",
    sidebarLabel: "执行已锁定",
    detail: "需要已确认的任务循环合同"
  };
}

function LoadingWorkspace() {
  return (
    <div className="workspace-loading" role="status">
      <LoaderCircle size={20} className="spin" aria-hidden="true" />
      正在加载工作台状态
    </div>
  );
}

function policyReference(policy: SystemLoopPolicy): PolicyReference {
  return {
    policy_id: policy.policy_id,
    version: policy.version,
    content_hash: policy.content_hash
  };
}

function errorMessage(reason: unknown) {
  if (reason instanceof WorkbenchApiError) {
    return localizedRequestError(reason.status);
  }
  return reason instanceof Error && /[\u3400-\u9fff]/.test(reason.message)
    ? reason.message
    : zhCN.requestFailed();
}
