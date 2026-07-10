import { AlertTriangle, LoaderCircle, LockKeyhole } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import {
  acknowledgeDiscoveryPolicy,
  createDemand,
  createDiscoverySession,
  createProject,
  getDiscoveryPolicy,
  getLatestDiscovery,
  getPolicyAcknowledgementStatus,
  listDemands,
  listProjects,
  type Demand,
  type DiscoveryWorkbenchSnapshot,
  type PolicyAcknowledgementStatus,
  type PolicyReference,
  type Project,
  type SystemLoopPolicy,
  WorkbenchApiError
} from "../api/client";
import { DemandComposer } from "../features/demands/DemandComposer";
import { DiscoveryBoard } from "../features/discovery/DiscoveryBoard";
import { PolicyGate } from "../features/policy/PolicyGate";
import { ProjectRegistration } from "../features/projects/ProjectRegistration";
import { InspectorPanel } from "./InspectorPanel";
import { ProjectSidebar } from "./ProjectSidebar";

export interface WorkbenchApi {
  listProjects: typeof listProjects;
  createProject: typeof createProject;
  getDiscoveryPolicy: typeof getDiscoveryPolicy;
  getPolicyAcknowledgementStatus: typeof getPolicyAcknowledgementStatus;
  acknowledgeDiscoveryPolicy: typeof acknowledgeDiscoveryPolicy;
  listDemands: typeof listDemands;
  createDemand: typeof createDemand;
  createDiscoverySession: typeof createDiscoverySession;
  getLatestDiscovery: typeof getLatestDiscovery;
}

const defaultApi: WorkbenchApi = {
  listProjects,
  createProject,
  getDiscoveryPolicy,
  getPolicyAcknowledgementStatus,
  acknowledgeDiscoveryPolicy,
  listDemands,
  createDemand,
  createDiscoverySession,
  getLatestDiscovery
};

export function AppShell({ api = defaultApi }: { api?: WorkbenchApi }) {
  const [projects, setProjects] = useState<Project[]>([]);
  const [selectedProjectId, setSelectedProjectId] = useState<string | null>(null);
  const [policy, setPolicy] = useState<SystemLoopPolicy | null>(null);
  const [policyStatus, setPolicyStatus] = useState<PolicyAcknowledgementStatus | null>(null);
  const [demands, setDemands] = useState<Demand[]>([]);
  const [selectedDemandId, setSelectedDemandId] = useState<string | null>(null);
  const [snapshot, setSnapshot] = useState<DiscoveryWorkbenchSnapshot | null>(null);
  const [pendingDiscoveryDemand, setPendingDiscoveryDemand] = useState<Demand | null>(null);
  const [showProjectRegistration, setShowProjectRegistration] = useState(false);
  const [booting, setBooting] = useState(true);
  const [loadingContext, setLoadingContext] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const selectedProject = useMemo(
    () => projects.find((project) => project.id === selectedProjectId) ?? null,
    [projects, selectedProjectId]
  );
  const selectedDemand = useMemo(
    () => demands.find((demand) => demand.id === selectedDemandId) ?? snapshot?.demand ?? null,
    [demands, selectedDemandId, snapshot]
  );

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
      setSnapshot(null);
      setPendingDiscoveryDemand(null);
      return;
    }

    let active = true;
    setLoadingContext(true);
    setError(null);
    setPolicyStatus(null);
    setDemands([]);
    setSelectedDemandId(null);
    setSnapshot(null);
    setPendingDiscoveryDemand(null);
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
        setPendingDiscoveryDemand(demand?.status === "draft" ? demand : null);
        if (demand) {
          const latest = await api.getLatestDiscovery(demand.id);
          if (active) setSnapshot(latest);
        } else {
          setSnapshot(null);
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
      const acknowledgement = await api.acknowledgeDiscoveryPolicy(
        selectedProject.id,
        policyReference(policy)
      );
      setPolicyStatus({
        acknowledged: true,
        policy: acknowledgement.policy,
        acknowledgement
      });
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setSubmitting(false);
    }
  }

  async function handleCreateDemand(input: { title: string; raw_text: string }) {
    if (!selectedProject || !policyStatus?.acknowledged) return;
    setSubmitting(true);
    setError(null);
    try {
      const demand = pendingDiscoveryDemand ?? await api.createDemand(selectedProject.id, input);
      if (!pendingDiscoveryDemand) {
        setPendingDiscoveryDemand(demand);
        setDemands((current) => [...current, demand]);
        setSelectedDemandId(demand.id);
      }
      await api.createDiscoverySession(demand.id, policyStatus.policy);
      const latest = await api.getLatestDiscovery(demand.id);
      setDemands((current) => current.map((item) => item.id === demand.id ? latest?.demand ?? demand : item));
      setSelectedDemandId(demand.id);
      setSnapshot(latest);
      setPendingDiscoveryDemand(null);
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setSubmitting(false);
    }
  }

  async function handleSelectDemand(demandId: string) {
    setSelectedDemandId(demandId);
    const demand = demands.find((item) => item.id === demandId) ?? null;
    setPendingDiscoveryDemand(demand?.status === "draft" ? demand : null);
    setLoadingContext(true);
    setError(null);
    setSnapshot(null);
    try {
      setSnapshot(await api.getLatestDiscovery(demandId));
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
    if (!policy || !policyStatus?.acknowledged) {
      return (
        <PolicyGate
          policy={policy}
          submitting={submitting}
          onAcknowledge={handleAcknowledgePolicy}
        />
      );
    }
    if (snapshot) return <DiscoveryBoard snapshot={snapshot} />;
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
          <strong>AI Loop Workbench</strong>
        </div>
        <div className="topbar-context">
          <span>{selectedProject?.name ?? "Local workspace"}</span>
          <span className="breadcrumb-separator">/</span>
          <strong>{snapshot?.demand.title ?? selectedDemand?.title ?? "Demand Discovery"}</strong>
        </div>
        <div className="topbar-authority">
          <LockKeyhole size={14} aria-hidden="true" />
          Planning only
        </div>
      </header>

      <div className="app-shell">
        <ProjectSidebar
          projects={projects}
          selectedProjectId={selectedProjectId}
          demands={demands}
          selectedDemandId={selectedDemandId}
          onSelectProject={(projectId) => {
            setShowProjectRegistration(false);
            setSelectedProjectId(projectId);
          }}
          onSelectDemand={handleSelectDemand}
          onCreateProject={() => setShowProjectRegistration(true)}
        />
        <main className="workspace" aria-label="Active demand workspace">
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
        />
      </div>
    </div>
  );
}

function LoadingWorkspace() {
  return (
    <div className="workspace-loading" role="status">
      <LoaderCircle size={20} className="spin" aria-hidden="true" />
      Loading workbench state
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
    if (reason.status === 401) {
      return "Write token missing. Reopen the Workbench URL printed by the backend.";
    }
    if (reason.status === 403) {
      return "This browser origin is not authorized for Workbench writes.";
    }
    return reason.message;
  }
  return reason instanceof Error ? reason.message : "The Workbench request failed.";
}
