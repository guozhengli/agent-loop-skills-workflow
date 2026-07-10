import { AlertCircle, Check, Circle, FileLock2, LockKeyhole, ShieldCheck } from "lucide-react";
import type {
  DiscoveryWorkbenchSnapshot,
  LoopContractReview,
  PolicyAcknowledgementStatus,
  Project,
  SourceOfTruthView,
  SystemLoopPolicy
} from "../api/client";
import { useState } from "react";
import { SourceOfTruthPanel } from "../features/source-of-truth/SourceOfTruthPanel";

interface Props {
  project: Project | null;
  policy: SystemLoopPolicy | null;
  policyStatus: PolicyAcknowledgementStatus | null;
  snapshot: DiscoveryWorkbenchSnapshot | null;
  sourceOfTruth: SourceOfTruthView | null;
  contracts: LoopContractReview[];
}

const gateLabels: Record<string, string> = {
  no_critical_assumptions: "No critical assumptions",
  structural_validation: "Structural validation",
  requirement_acceptance_mapping: "Requirement mapping",
  ui_state_coverage: "UI state coverage",
  architecture_consistency: "Architecture consistency",
  test_evidence_mapping: "Test evidence mapping",
  decision_boundary_coverage: "Decision boundary",
  cross_file_consistency: "Cross-file consistency"
};

const confirmationLabels: Record<string, string> = {
  policy_acknowledgement: "Policy acknowledgement",
  scope_confirmation: "Scope confirmation",
  design_confirmation: "Design confirmation",
  source_of_truth_freeze_confirmation: "Freeze confirmation",
  delivery_plan_confirmation: "Delivery plan confirmation"
};

export function InspectorPanel({ project, policy, policyStatus, snapshot, sourceOfTruth, contracts }: Props) {
  const [activeTab, setActiveTab] = useState<"readiness" | "source" | "contract">("readiness");
  const passedGates = snapshot?.readiness_gates.filter((gate) => gate.passed).length ?? 0;
  return (
    <aside className="inspector-panel" aria-label="Source and evidence">
      <div className="inspector-tabs" aria-label="Inspector views">
        <button className={activeTab === "readiness" ? "active" : ""} type="button" onClick={() => setActiveTab("readiness")}>Readiness</button>
        <button className={activeTab === "source" ? "active" : ""} type="button" onClick={() => setActiveTab("source")}>Source</button>
        <button className={activeTab === "contract" ? "active" : ""} type="button" onClick={() => setActiveTab("contract")}>Contract</button>
      </div>
      <div className="inspector-content">
        {activeTab === "source" && (
          sourceOfTruth
            ? <SourceOfTruthPanel source={sourceOfTruth} />
            : <p className="inspector-empty">Source of Truth becomes available after Discovery starts.</p>
        )}

        {activeTab === "contract" && (
          <ContractInspector contracts={contracts} />
        )}

        {activeTab === "readiness" && (
          <>
        <section className="inspector-section">
          <div className="section-heading">
            <ShieldCheck size={14} aria-hidden="true" />
            <strong>System policy</strong>
          </div>
          <div className="key-value-list">
            <span>Policy</span><strong>{policy ? `${policy.policy_id}@${policy.version}` : "Loading"}</strong>
            <span>Project</span><strong>{project?.name ?? "Not registered"}</strong>
            <span>Acknowledged</span><strong className={policyStatus?.acknowledged ? "ok-text" : "waiting-text"}>{policyStatus?.acknowledged ? "Yes" : "Required"}</strong>
          </div>
        </section>

        <section className="inspector-section">
          <div className="readiness-heading">
            <div className="section-heading"><FileLock2 size={14} aria-hidden="true" /><strong>Readiness gates</strong></div>
            <span>{passedGates}/{snapshot?.readiness_gates.length ?? 8}</span>
          </div>
          <div className="readiness-bar" aria-label="Readiness progress">
            {(snapshot?.readiness_gates ?? Array.from({ length: 8 }, (_, index) => ({ gate: String(index), passed: false }))).map((gate) => (
              <span key={gate.gate} className={gate.passed ? "done" : ""} />
            ))}
          </div>
          <div className="gate-list">
            {(snapshot?.readiness_gates ?? []).map((gate) => (
              <div className="gate-row" key={gate.gate}>
                {gate.passed ? <Check size={13} aria-hidden="true" /> : <Circle size={12} aria-hidden="true" />}
                <span>{gateLabels[gate.gate] ?? gate.gate}</span>
              </div>
            ))}
            {!snapshot && <p className="inspector-empty">Readiness begins after a Discovery Session is created.</p>}
          </div>
        </section>

        {snapshot && (
          <section className="inspector-section">
            <div className="section-heading"><Check size={14} aria-hidden="true" /><strong>Confirmations</strong></div>
            <div className="confirmation-list">
              {Object.entries(snapshot.confirmations).map(([checkpoint, confirmed]) => (
                <div key={checkpoint}>
                  {confirmed ? <Check size={13} aria-hidden="true" /> : <Circle size={12} aria-hidden="true" />}
                  <span>{confirmationLabels[checkpoint] ?? checkpoint}</span>
                </div>
              ))}
            </div>
          </section>
        )}

        <section className="inspector-section">
          <div className="section-heading"><AlertCircle size={14} aria-hidden="true" /><strong>Blockers</strong></div>
          <p className="inspector-empty">
            {snapshot?.open_decision_count
              ? `${snapshot.open_decision_count} user decision${snapshot.open_decision_count === 1 ? "" : "s"} required.`
              : "No open user decisions."}
          </p>
        </section>

        <div className="execution-lock">
          <strong><LockKeyhole size={14} aria-hidden="true" /> {contracts.some((contract) => contract.execution_authorized) ? "Contract confirmed" : "Execution locked"}</strong>
          <p>{contracts.some((contract) => contract.execution_authorized) ? "A task contract is confirmed. The guarded coordinator is the next runtime gate." : "Discovery may write planning artifacts only. No task runner or project command is available here."}</p>
        </div>
          </>
        )}
      </div>
    </aside>
  );
}

function ContractInspector({ contracts }: { contracts: LoopContractReview[] }) {
  if (contracts.length === 0) {
    return <p className="inspector-empty">Task Loop Contracts are generated only after a frozen Source of Truth and confirmed delivery plan.</p>;
  }
  return (
    <div className="contract-inspector-list">
      {contracts.map((contract) => (
        <section key={contract.id} className="inspector-section">
          <div className="section-heading"><FileLock2 size={14} aria-hidden="true" /><strong>{contract.task_title}</strong></div>
          <div className="key-value-list">
            <span>Status</span><strong className={contract.execution_authorized ? "ok-text" : "waiting-text"}>{contract.status}</strong>
            <span>Snapshot</span><strong>{contract.source_snapshot_id}</strong>
            <span>Attempts</span><strong>{contract.terms.budgets.max_attempts}</strong>
            <span>Run</span><strong>{contract.execution_authorized ? "Authorized" : "Locked"}</strong>
          </div>
        </section>
      ))}
    </div>
  );
}
