import { Check, FileText, FolderKanban, LockKeyhole, Plus } from "lucide-react";
import type { ChangeIntakeStatus, Demand, Project } from "../api/client";
import { changeIntakeStatusLabel, demandStatusLabel } from "../localization/statusLabels";

interface Props {
  projects: Project[];
  selectedProjectId: string | null;
  demands: Demand[];
  selectedDemandId: string | null;
  onSelectProject: (projectId: string) => void;
  onSelectDemand: (demandId: string) => void;
  onCreateProject: () => void;
  executionAuthority: ExecutionAuthorityView;
  activeChangeIntakeStatus?: ChangeIntakeStatus | null;
}

export interface ExecutionAuthorityView {
  state: "locked" | "authorized" | "accepted" | "change_requested" | "change_intake";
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
  executionAuthority,
  activeChangeIntakeStatus = null
}: Props) {
  const executingDemand = demands.find((demand) => demand.status === "executing") ?? null;

  return (
    <aside className="project-sidebar" aria-label="项目与需求">
      <div className="sidebar-toolbar">
        <span>项目</span>
        <button className="icon-button" type="button" aria-label="创建项目" onClick={onCreateProject} title="创建项目">
          <Plus size={15} aria-hidden="true" />
        </button>
      </div>
      <div className="sidebar-scroll">
        {projects.length === 0 ? (
          <div className="project-empty">尚未登记项目</div>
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
            <div className="sidebar-section-label">需求</div>
            {demands.length === 0 ? (
              <div className="project-empty compact">尚无需求</div>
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
                    <small>{demand.id === selectedDemandId && activeChangeIntakeStatus
                      ? `变更受理 · ${changeIntakeStatusLabel(activeChangeIntakeStatus)}`
                      : demandStatusLabel(demand.status)}</small>
                  </span>
                </button>
              ))
            )}
          </>
        )}
      </div>
      <div className="sidebar-footer">
        <div className="execution-slot">
          <span>执行槽位</span>
          <strong>{executingDemand?.title ?? "当前没有执行中的需求"}</strong>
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
