import { AlertCircle, Check, Circle, FileLock2, LockKeyhole, ShieldCheck } from "lucide-react";
import type {
  DiscoveryWorkbenchSnapshot,
  PolicyAcknowledgementStatus,
  Project,
  SystemLoopPolicy
} from "../api/client";

interface Props {
  project: Project | null;
  policy: SystemLoopPolicy | null;
  policyStatus: PolicyAcknowledgementStatus | null;
  snapshot: DiscoveryWorkbenchSnapshot | null;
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

export function InspectorPanel({ project, policy, policyStatus, snapshot }: Props) {
  const passedGates = snapshot?.readiness_gates.filter((gate) => gate.passed).length ?? 0;
  return (
    <aside className="inspector-panel" aria-label="Source and evidence">
      <div className="inspector-tabs" aria-label="Inspector views">
        <span className="active">Readiness</span>
        <span>Source</span>
        <span>Contract</span>
      </div>
      <div className="inspector-content">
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
          <strong><LockKeyhole size={14} aria-hidden="true" /> Execution locked</strong>
          <p>Discovery may write planning artifacts only. No task runner or project command is available here.</p>
        </div>
      </div>
    </aside>
  );
}
