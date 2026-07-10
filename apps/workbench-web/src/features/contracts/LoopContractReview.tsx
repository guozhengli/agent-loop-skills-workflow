import { Bot, Check, Circle, FileKey2, LoaderCircle, LockKeyhole, Play, ShieldAlert } from "lucide-react";
import { useEffect, useState } from "react";
import type { LoopContractReview as ContractReview } from "../../api/client";

interface Props {
  contracts: ContractReview[];
  submitting: boolean;
  onConfirm: (contractId: string) => void;
  onRun: (taskId: string) => void;
}

export function LoopContractReview({ contracts, submitting, onConfirm, onRun }: Props) {
  const [selectedContractId, setSelectedContractId] = useState(contracts[0]?.id ?? "");

  useEffect(() => {
    if (!contracts.some((contract) => contract.id === selectedContractId)) {
      setSelectedContractId(contracts[0]?.id ?? "");
    }
  }, [contracts, selectedContractId]);

  const contract = contracts.find((item) => item.id === selectedContractId) ?? contracts[0];
  if (!contract) return null;

  return (
    <div className="contract-workspace">
      <nav className="stagebar" aria-label="Demand lifecycle">
        {["Discovery", "Freeze", "Plan", "Contract", "Execute"].map((stage, index) => (
          <span key={stage} className={`stage ${index < 3 ? "done" : index === 3 ? "current" : "pending"}`}>
            <span className="stage-number">{index < 3 ? <Check size={11} aria-hidden="true" /> : index + 1}</span>
            {stage}
          </span>
        ))}
      </nav>

      <div className="contract-body">
        <aside className="contract-task-list" aria-label="Planned tasks">
          <div className="domain-list-head"><span>Task contracts</span><strong>{contracts.length}</strong></div>
          {contracts.map((item, index) => (
            <button
              key={item.id}
              type="button"
              className={item.id === contract.id ? "active" : ""}
              onClick={() => setSelectedContractId(item.id)}
            >
              <span className="domain-index">{String(index + 1).padStart(2, "0")}</span>
              <span className="row-copy"><strong>{item.task_title}</strong><small>{item.status}</small></span>
              {item.execution_authorized ? <Check size={13} aria-hidden="true" /> : <Circle size={12} aria-hidden="true" />}
            </button>
          ))}
        </aside>

        <section className="contract-review" aria-labelledby="contract-title">
          <header className="contract-header">
            <div>
              <span className="thread-kicker">Task Loop Contract</span>
              <h1 id="contract-title">{contract.task_title}</h1>
              <p>{contract.task_body}</p>
            </div>
            <span className={`contract-status ${contract.status}`}>{contract.status}</span>
          </header>

          <div className="contract-scroll">
            <section className="contract-goal">
              <Bot size={16} aria-hidden="true" />
              <div>
                <span>{contract.terms.loop_type}</span>
                <strong>{contract.terms.goal}</strong>
              </div>
            </section>

            <div className="contract-section-grid">
              <ContractList title="Inputs" icon="neutral" items={contract.terms.inputs} />
              <ContractList title="Allowed actions" icon="allow" items={contract.terms.allowed_actions} />
              <ContractList title="Forbidden actions" icon="forbid" items={contract.terms.forbidden_actions} />
              <ContractList title="Success criteria" icon="allow" items={contract.terms.success_criteria} />
              <ContractList title="Stop conditions" icon="neutral" items={contract.terms.stop_conditions} />
              <ContractList title="Violation conditions" icon="forbid" items={contract.terms.violation_conditions} />
              <ContractList title="Human decision points" icon="neutral" items={contract.terms.human_decision_points} />
              <ContractList title="Evidence required" icon="neutral" items={contract.terms.evidence_required} />
              <ContractList title="Downstream effects" icon="neutral" items={contract.terms.downstream_effects} />
              <section className="contract-list">
                <div className="contract-section-title"><FileKey2 size={14} aria-hidden="true" /><strong>Retry policy</strong></div>
                <pre className="contract-json"><code>{JSON.stringify(contract.terms.retry_policy, null, 2)}</code></pre>
              </section>
            </div>

            <section className="decision-boundary">
              <div className="contract-section-title"><FileKey2 size={14} aria-hidden="true" /><strong>Decision boundary</strong></div>
              <div className="boundary-columns">
                <BoundaryColumn title="AI decides" items={contract.terms.decision_boundary.autonomous_decisions} />
                <BoundaryColumn title="Ask user" items={contract.terms.decision_boundary.requires_human} />
                <BoundaryColumn title="Always forbidden" items={contract.terms.decision_boundary.forbidden_actions} />
              </div>
            </section>

            <section className="contract-binding-grid">
              <div><span>Snapshot</span><code>{contract.source_snapshot_id}</code></div>
              <div><span>Snapshot hash</span><code>{shortHash(contract.source_snapshot_hash)}</code></div>
              <div><span>Task context</span><code>{shortHash(contract.task_context_hash)}</code></div>
              <div><span>Attempt budget</span><strong>{contract.terms.budgets.max_attempts}</strong></div>
              <div><span>Agent turns</span><strong>{contract.terms.budgets.max_agent_turns}</strong></div>
              <div><span>Command timeout</span><strong>{contract.terms.budgets.command_timeout_seconds}s</strong></div>
              <div><span>Wall clock</span><strong>{contract.terms.budgets.max_wall_clock_seconds}s</strong></div>
              <div><span>No progress</span><strong>{contract.terms.budgets.no_progress_attempts}</strong></div>
              <div><span>Max output</span><strong>{formatBytes(contract.terms.budgets.max_output_bytes)}</strong></div>
            </section>
          </div>

          <footer className="contract-actions">
            <div className={contract.execution_authorized ? "run-authority granted" : "run-authority locked"}>
              {contract.execution_authorized ? <Check size={14} aria-hidden="true" /> : <LockKeyhole size={14} aria-hidden="true" />}
              <span>{contract.execution_authorized ? "Execution authority granted" : "Execution authority locked"}</span>
            </div>
            <div>
              {contract.status === "draft" && (
                <button className="primary-button" type="button" disabled={submitting} onClick={() => onConfirm(contract.id)}>
                  {submitting ? <LoaderCircle size={14} className="spin" aria-hidden="true" /> : <FileKey2 size={14} aria-hidden="true" />}
                  Confirm task contract
                </button>
              )}
              <button className="run-button" type="button" disabled={!contract.execution_authorized || submitting} onClick={() => onRun(contract.task_id)}>
                <Play size={14} fill="currentColor" aria-hidden="true" />
                Run task
              </button>
            </div>
          </footer>
        </section>
      </div>
    </div>
  );
}

function ContractList({ title, icon, items }: { title: string; icon: "allow" | "forbid" | "neutral"; items: string[] }) {
  return (
    <section className="contract-list">
      <div className="contract-section-title">
        {icon === "forbid" ? <ShieldAlert size={14} aria-hidden="true" /> : <Check size={14} aria-hidden="true" />}
        <strong>{title}</strong>
      </div>
      <ul>{items.map((item) => <li key={item}>{item}</li>)}</ul>
    </section>
  );
}

function BoundaryColumn({ title, items }: { title: string; items: string[] }) {
  return <div><strong>{title}</strong>{items.map((item) => <p key={item}>{item}</p>)}</div>;
}

function shortHash(hash: string) {
  return hash.length > 16 ? `${hash.slice(0, 9)}...${hash.slice(-7)}` : hash;
}

function formatBytes(bytes: number) {
  return bytes >= 1024 * 1024 ? `${Math.round(bytes / (1024 * 1024))} MiB` : `${bytes} B`;
}
