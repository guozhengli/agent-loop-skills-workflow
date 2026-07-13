import { Check, FileText, FolderKanban, LockKeyhole, Plus } from "lucide-react";
import type { Demand, Project } from "../api/client";

interface Props {
  projects: Project[];
  selectedProjectId: string | null;
  demands: Demand[];
  selectedDemandId: string | null;
  onSelectProject: (projectId: string) => void;
  onSelectDemand: (demandId: string) => void;
  onCreateProject: () => void;
  executionAuthority: ExecutionAuthorityView;
}

export interface ExecutionAuthorityView {
  state: "locked" | "authorized" | "accepted" | "change_requested";
  topbarLabel: string;
  sidebarLabel: string;
  detail: string;
}

export function ProjectSidebar({
  projects,
  selectedProjectId,
  demands,
  selectedDemandId,
  onSelectProject,
  onSelectDemand,
  onCreateProject,
  executionAuthority
}: Props) {
  const executingDemand = demands.find((demand) => demand.status === "executing") ?? null;

  return (
    <aside className="project-sidebar" aria-label="Projects">
      <div className="sidebar-toolbar">
        <span>Projects</span>
        <button className="icon-button" type="button" aria-label="Create project" onClick={onCreateProject} title="Create project">
          <Plus size={15} aria-hidden="true" />
        </button>
      </div>
      <div className="sidebar-scroll">
        {projects.length === 0 ? (
          <div className="project-empty">No projects registered</div>
        ) : (
          projects.map((project) => (
            <button
              key={project.id}
              className={`project-row ${project.id === selectedProjectId ? "active" : ""}`}
              type="button"
              onClick={() => onSelectProject(project.id)}
            >
              <span className="project-icon"><FolderKanban size={13} aria-hidden="true" /></span>
              <span className="row-copy">
                <strong>{project.name}</strong>
                <small>{project.root_path}</small>
              </span>
            </button>
          ))
        )}

        {selectedProjectId && (
          <>
            <div className="sidebar-section-label">Demands</div>
            {demands.length === 0 ? (
              <div className="project-empty compact">No demands yet</div>
            ) : (
              demands.map((demand) => (
                <button
                  key={demand.id}
                  className={`demand-row ${demand.id === selectedDemandId ? "active" : ""}`}
                  type="button"
                  onClick={() => onSelectDemand(demand.id)}
                >
                  <FileText size={14} aria-hidden="true" />
                  <span className="row-copy">
                    <strong>{demand.title}</strong>
                    <small>{demand.status}</small>
                  </span>
                </button>
              ))
            )}
          </>
        )}
      </div>
      <div className="sidebar-footer">
        <div className="execution-slot">
          <span>Execution slot</span>
          <strong>{executingDemand?.title ?? "No executing demand"}</strong>
        </div>
        <div className={`permission-chip ${executionAuthority.state}`}>
          {executionAuthority.state === "authorized" || executionAuthority.state === "accepted"
            ? <Check size={14} aria-hidden="true" />
            : <LockKeyhole size={14} aria-hidden="true" />}
          <span>
            <strong>{executionAuthority.sidebarLabel}</strong>
            <small>{executionAuthority.detail}</small>
          </span>
        </div>
      </div>
    </aside>
  );
}
