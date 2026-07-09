import { FolderKanban, Plus } from "lucide-react";

export function ProjectSidebar() {
  return (
    <aside className="project-sidebar" aria-label="Projects">
      <div className="sidebar-title">
        <FolderKanban size={18} aria-hidden="true" />
        <span>AI Loop Workbench</span>
      </div>
      <button className="icon-button" type="button" aria-label="Create project">
        <Plus size={16} aria-hidden="true" />
      </button>
      <div className="project-empty">No projects registered</div>
    </aside>
  );
}
