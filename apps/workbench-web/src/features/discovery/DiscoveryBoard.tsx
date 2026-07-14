import { Circle, FileText, LockKeyhole, MessageSquareText } from "lucide-react";
import type { DiscoveryWorkbenchSnapshot } from "../../api/client";
import type { SourceOfTruthView } from "../../api/client";
import { discoveryDomainLabel, discoveryStatusLabel, statusLabel } from "../../localization/statusLabels";
import { FreezeBanner } from "../source-of-truth/FreezeBanner";

const stages = ["需求发现", "冻结", "规划", "合同", "执行"];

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
      <nav className="stagebar" aria-label="需求生命周期">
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
        <aside className="domain-list" aria-label="需求发现领域">
          <div className="domain-list-head">
            <span>固定讨论领域</span>
            <strong>{snapshot.domains.filter((domain) => domain.status !== "unresolved").length}/{snapshot.domains.length}</strong>
          </div>
          {snapshot.domains.map((domain, index) => (
            <div className="domain-row" key={domain.domain}>
              <span className="domain-index">{String(index + 1).padStart(2, "0")}</span>
              <span className="domain-copy">
                <strong>{discoveryDomainLabel(domain.domain)}</strong>
                <small>{domain.reason ?? statusLabel(domain.status)}</small>
              </span>
              <Circle size={12} aria-hidden="true" />
            </div>
          ))}
        </aside>

        <section className="discovery-thread" aria-labelledby="active-demand-title">
          <header className="thread-header">
            <div>
              <span className="thread-kicker">当前需求</span>
              <h1 id="active-demand-title">{snapshot.demand.title}</h1>
              <p>{snapshot.demand.raw_text}</p>
            </div>
            <span className="authority-badge"><LockKeyhole size={13} aria-hidden="true" /> 仅具备规划权限</span>
          </header>

          <div className="thread-content">
            <article className="thread-message">
              <div className="message-avatar"><FileText size={13} aria-hidden="true" /></div>
              <div>
                <div className="message-meta">已收到需求</div>
                <p>{snapshot.demand.raw_text}</p>
              </div>
            </article>
            <article className="thread-message system-message">
              <div className="message-avatar ai"><MessageSquareText size={13} aria-hidden="true" /></div>
              <div>
                <div className="message-meta">需求发现会话 · {discoveryStatusLabel(snapshot.session.status)}</div>
                <p>固定合同已经生效。澄清将从 <strong>{firstUnresolved ? discoveryDomainLabel(firstUnresolved.domain) : "下一个未解决领域"}</strong> 开始。</p>
                <div className="next-question">
                  <span>当前领域</span>
                  <strong>{firstUnresolved ? discoveryDomainLabel(firstUnresolved.domain) : "所有领域均已解决"}</strong>
                  <p>当前尚未授予任何实现权限。</p>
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
