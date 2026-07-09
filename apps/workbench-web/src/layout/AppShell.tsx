import { Activity, CheckCircle2, Circle, FileText, ShieldCheck } from "lucide-react";
import { InspectorPanel } from "./InspectorPanel";
import { ProjectSidebar } from "./ProjectSidebar";

const taskStatuses = [
  { label: "Clarify", tone: "passed" },
  { label: "Freeze", tone: "running" },
  { label: "Contract", tone: "pending" },
  { label: "Run", tone: "pending" },
  { label: "Evidence", tone: "pending" }
];

export function AppShell() {
  return (
    <div className="app-shell">
      <ProjectSidebar />
      <main className="workspace" aria-label="Active demand workspace">
        <header className="workspace-header">
          <div>
            <p className="eyebrow">Active Demand</p>
            <h1>One confirmed contract before any loop runs</h1>
          </div>
          <button className="primary-action" type="button">
            <ShieldCheck size={16} aria-hidden="true" />
            Confirm Contract
          </button>
        </header>

        <section className="demand-composer" aria-label="Demand composer">
          <FileText size={18} aria-hidden="true" />
          <div>
            <h2>No active demand yet</h2>
            <p>Enter a vague demand to begin discovery, readiness checks, and Source of Truth drafting.</p>
          </div>
        </section>

        <section className="engineering-board" aria-label="Engineering board">
          <article className="story-card">
            <div className="story-card-header">
              <div>
                <p className="eyebrow">Story 001</p>
                <h2>Minimal Codex-backed task loop</h2>
              </div>
              <span className="status-pill">Draft</span>
            </div>

            <div className="task-card">
              <div className="task-card-title">
                <Activity size={16} aria-hidden="true" />
                <span>TASK-0001</span>
              </div>
              <div className="progress-strip" aria-label="Task progress">
                {taskStatuses.map((item) => (
                  <span key={item.label} className={`progress-step ${item.tone}`}>
                    {item.tone === "passed" ? (
                      <CheckCircle2 size={14} aria-hidden="true" />
                    ) : (
                      <Circle size={14} aria-hidden="true" />
                    )}
                    {item.label}
                  </span>
                ))}
              </div>
            </div>
          </article>
        </section>
      </main>
      <InspectorPanel />
    </div>
  );
}
