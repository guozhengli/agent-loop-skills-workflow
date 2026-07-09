import { FileCheck2, ListChecks } from "lucide-react";

export function InspectorPanel() {
  return (
    <aside className="inspector-panel" aria-label="Source and evidence">
      <section>
        <div className="panel-heading">
          <FileCheck2 size={16} aria-hidden="true" />
          <h2>Source of Truth</h2>
        </div>
        <p className="panel-copy">Drafts appear here before the user freezes execution context.</p>
      </section>
      <section>
        <div className="panel-heading">
          <ListChecks size={16} aria-hidden="true" />
          <h2>Evidence</h2>
        </div>
        <p className="panel-copy">Run logs, verification output, and change summaries attach to completed tasks.</p>
      </section>
    </aside>
  );
}
