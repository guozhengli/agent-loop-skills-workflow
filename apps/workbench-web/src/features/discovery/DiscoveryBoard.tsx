import { Circle, FileText, LockKeyhole, MessageSquareText } from "lucide-react";
import type { DiscoveryWorkbenchSnapshot } from "../../api/client";
import type { SourceOfTruthView } from "../../api/client";
import { FreezeBanner } from "../source-of-truth/FreezeBanner";

const domainLabels: Record<string, string> = {
  product_intent: "Product intent",
  scope: "Scope",
  user_flows: "User flows",
  functional_requirements: "Functional requirements",
  architecture: "Architecture",
  ui_ux: "UI / UX",
  testing: "Testing",
  security_permissions: "Security & permissions",
  execution_boundary: "Execution boundary",
  delivery_plan: "Delivery plan",
  risks_assumptions: "Risks & assumptions"
};

const stages = ["Discovery", "Freeze", "Plan", "Contract", "Execute"];

interface Props {
  snapshot: DiscoveryWorkbenchSnapshot;
  source: SourceOfTruthView | null;
  submitting: boolean;
  onFreeze: () => void;
}

export function DiscoveryBoard({ snapshot, source, submitting, onFreeze }: Props) {
  const firstUnresolved = snapshot.domains.find((domain) => domain.status === "unresolved");
  const currentStage = stageIndex(snapshot.session.status);

  return (
    <div className="discovery-workspace">
      <nav className="stagebar" aria-label="Demand lifecycle">
        {stages.map((stage, index) => (
          <span key={stage} className={`stage ${index < currentStage ? "done" : index === currentStage ? "current" : "pending"}`}>
            <span className="stage-number">{index + 1}</span>
            {stage}
          </span>
        ))}
      </nav>

      {snapshot.session.status === "awaiting_freeze_confirmation" && source && (
        <FreezeBanner
          fileCount={source.files.length}
          freezeConfirmed={Boolean(snapshot.confirmations.source_of_truth_freeze_confirmation)}
          submitting={submitting}
          onFreeze={onFreeze}
        />
      )}

      <div className="discovery-body">
        <aside className="domain-list" aria-label="Discovery domains">
          <div className="domain-list-head">
            <span>Fixed domains</span>
            <strong>{snapshot.domains.filter((domain) => domain.status !== "unresolved").length}/{snapshot.domains.length}</strong>
          </div>
          {snapshot.domains.map((domain, index) => (
            <div className="domain-row" key={domain.domain}>
              <span className="domain-index">{String(index + 1).padStart(2, "0")}</span>
              <span className="domain-copy">
                <strong>{domainLabels[domain.domain] ?? domain.domain}</strong>
                <small>{domain.reason ?? "Unresolved"}</small>
              </span>
              <Circle size={12} aria-hidden="true" />
            </div>
          ))}
        </aside>

        <section className="discovery-thread" aria-labelledby="active-demand-title">
          <header className="thread-header">
            <div>
              <span className="thread-kicker">Active demand</span>
              <h1 id="active-demand-title">{snapshot.demand.title}</h1>
              <p>{snapshot.demand.raw_text}</p>
            </div>
            <span className="authority-badge"><LockKeyhole size={13} aria-hidden="true" /> Planning authority</span>
          </header>

          <div className="thread-content">
            <article className="thread-message">
              <div className="message-avatar"><FileText size={13} aria-hidden="true" /></div>
              <div>
                <div className="message-meta">Demand received</div>
                <p>{snapshot.demand.raw_text}</p>
              </div>
            </article>
            <article className="thread-message system-message">
              <div className="message-avatar ai"><MessageSquareText size={13} aria-hidden="true" /></div>
              <div>
                <div className="message-meta">Discovery Session · {snapshot.session.status}</div>
                <p>The fixed contract is active. Clarification starts with <strong>{firstUnresolved ? domainLabels[firstUnresolved.domain] : "the next unresolved domain"}</strong>.</p>
                <div className="next-question">
                  <span>Current domain</span>
                  <strong>{firstUnresolved ? domainLabels[firstUnresolved.domain] : "All domains resolved"}</strong>
                  <p>No implementation authority has been granted.</p>
                </div>
              </div>
            </article>
          </div>
        </section>
      </div>
    </div>
  );
}

function stageIndex(status: string) {
  if (status === "awaiting_freeze_confirmation" || status === "frozen") return 1;
  if (status === "planning_tasks" || status === "awaiting_plan_confirmation") return 2;
  if (status === "completed") return 3;
  return 0;
}
