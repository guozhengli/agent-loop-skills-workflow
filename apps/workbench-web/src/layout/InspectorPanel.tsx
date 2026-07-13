import { AlertCircle, Check, Circle, FileLock2, LockKeyhole, ShieldCheck } from "lucide-react";
import type {
  DiscoveryWorkbenchSnapshot,
  LoopContractReview,
  PolicyAcknowledgementStatus,
  Project,
  SourceOfTruthView,
  SystemLoopPolicy,
  TaskEvidence,
  KnowledgeFeedbackResult
} from "../api/client";
import { useState } from "react";
import { AcceptanceBar, type AcceptanceActions } from "../features/acceptance/AcceptanceBar";
import { EvidenceInspector } from "../features/evidence/EvidenceInspector";
import { KnowledgeCandidateCard } from "../features/knowledge/KnowledgeCandidateCard";
import { SourceOfTruthPanel } from "../features/source-of-truth/SourceOfTruthPanel";
import type { ExecutionAuthorityView } from "./ProjectSidebar";

interface Props {
  project: Project | null;
  policy: SystemLoopPolicy | null;
  policyStatus: PolicyAcknowledgementStatus | null;
  snapshot: DiscoveryWorkbenchSnapshot | null;
  sourceOfTruth: SourceOfTruthView | null;
  contracts: LoopContractReview[];
  evidence: TaskEvidence | null;
  executionAuthority: ExecutionAuthorityView;
  acceptanceActions: AcceptanceActions;
  onEvidenceChange: (evidence: TaskEvidence) => void;
  onKnowledgeFeedback: (
    candidateId: string,
    value: -1 | 1,
    note?: string
  ) => Promise<KnowledgeFeedbackResult>;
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

export function InspectorPanel({
  project,
  policy,
  policyStatus,
  snapshot,
  sourceOfTruth,
  contracts,
  evidence,
  executionAuthority,
  acceptanceActions,
  onEvidenceChange,
  onKnowledgeFeedback
}: Props) {
  const [activeTab, setActiveTab] = useState<"readiness" | "source" | "contract" | "evidence">("readiness");
  const passedGates = snapshot?.readiness_gates.filter((gate) => gate.passed).length ?? 0;
  return (
    <aside className="inspector-panel" aria-label="Source and evidence">
      <div className="inspector-tabs" aria-label="Inspector views">
        <button className={activeTab === "readiness" ? "active" : ""} type="button" onClick={() => setActiveTab("readiness")}>Readiness</button>
        <button className={activeTab === "source" ? "active" : ""} type="button" onClick={() => setActiveTab("source")}>Source</button>
        <button className={activeTab === "contract" ? "active" : ""} type="button" onClick={() => setActiveTab("contract")}>Contract</button>
        <button className={activeTab === "evidence" ? "active" : ""} type="button" onClick={() => setActiveTab("evidence")}>Evidence</button>
      </div>
      <div className="inspector-content">
        {activeTab === "evidence" && (
          evidence && project
            ? (
              <div className="evidence-inspector-stack">
                <EvidenceInspector evidence={evidence} />
                <AcceptanceBar
                  projectId={project.id}
                  evidence={evidence}
                  actions={acceptanceActions}
                  onEvidenceChange={onEvidenceChange}
                />
                {evidence.knowledge_candidate && (
                  <KnowledgeCandidateCard
                    candidate={evidence.knowledge_candidate}
                    feedback={evidence.feedback}
                    onFeedback={onKnowledgeFeedback}
                  />
                )}
              </div>
            )
            : <p className="inspector-empty">Evidence becomes available when a confirmed task is selected.</p>
        )}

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

        <div className={`execution-lock ${executionAuthority.state}`}>
          <strong><LockKeyhole size={14} aria-hidden="true" /> {executionAuthority.sidebarLabel}</strong>
          <p>{executionAuthority.detail}</p>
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
