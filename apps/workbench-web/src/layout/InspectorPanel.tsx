import { AlertCircle, Check, Circle, FileLock2, LockKeyhole, ShieldCheck } from "lucide-react";
import type {
  DiscoveryWorkbenchSnapshot,
  LoopContractReview,
  PolicyAcknowledgementStatus,
  Project,
  SourceOfTruthView,
  SystemLoopPolicy,
  TaskEvidence,
  KnowledgeFeedbackResult,
  ChangeIntakeWorkbenchView
} from "../api/client";
import { useEffect, useState } from "react";
import { AcceptanceBar, type AcceptanceActions } from "../features/acceptance/AcceptanceBar";
import { ChangeIntakeInspector } from "../features/change-intake/ChangeIntakeInspector";
import { EvidenceInspector } from "../features/evidence/EvidenceInspector";
import { KnowledgeCandidateCard } from "../features/knowledge/KnowledgeCandidateCard";
import { SourceOfTruthPanel } from "../features/source-of-truth/SourceOfTruthPanel";
import { confirmationLabel, contractStatusLabel, readinessGateLabel } from "../localization/statusLabels";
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
  changeIntakeActive: boolean;
  changeIntakeView: ChangeIntakeWorkbenchView | null;
  onOpenChangeIntake: (view: ChangeIntakeWorkbenchView) => void;
}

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
  changeIntakeActive,
  changeIntakeView,
  onOpenChangeIntake,
  onEvidenceChange,
  onKnowledgeFeedback
}: Props) {
  const [activeTab, setActiveTab] = useState<"readiness" | "source" | "contract" | "evidence">("readiness");
  const [changeTab, setChangeTab] = useState<"readiness" | "diff" | "audit">("readiness");
  useEffect(() => {
    if (changeIntakeActive) setChangeTab("readiness");
  }, [changeIntakeActive]);
  const passedGates = snapshot?.readiness_gates.filter((gate) => gate.passed).length ?? 0;
  return (
    <aside className="inspector-panel" aria-label="事实源与证据">
      <div className="inspector-tabs" aria-label="检查器视图">
        {changeIntakeActive ? (
          <>
            <button className={changeTab === "readiness" ? "active" : ""} type="button" onClick={() => setChangeTab("readiness")}>准备度</button>
            <button className={changeTab === "diff" ? "active" : ""} type="button" onClick={() => setChangeTab("diff")}>前后差异</button>
            <button className={changeTab === "audit" ? "active" : ""} type="button" onClick={() => setChangeTab("audit")}>审计</button>
          </>
        ) : (
          <>
            <button className={activeTab === "readiness" ? "active" : ""} type="button" onClick={() => setActiveTab("readiness")}>就绪度</button>
            <button className={activeTab === "source" ? "active" : ""} type="button" onClick={() => setActiveTab("source")}>事实源</button>
            <button className={activeTab === "contract" ? "active" : ""} type="button" onClick={() => setActiveTab("contract")}>合同</button>
            <button className={activeTab === "evidence" ? "active" : ""} type="button" onClick={() => setActiveTab("evidence")}>证据</button>
          </>
        )}
      </div>
      <div className="inspector-content">
        {changeIntakeActive && changeIntakeView && (
          <ChangeIntakeInspector view={changeIntakeView} section={changeTab} />
        )}
        {!changeIntakeActive && <>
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
                  onOpenChangeIntake={onOpenChangeIntake}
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
            : <p className="inspector-empty">选择已确认任务后即可查看证据。</p>
        )}

        {activeTab === "source" && (
          sourceOfTruth
            ? <SourceOfTruthPanel source={sourceOfTruth} />
            : <p className="inspector-empty">需求发现开始后即可查看事实源。</p>
        )}

        {activeTab === "contract" && (
          <ContractInspector contracts={contracts} />
        )}

        {activeTab === "readiness" && (
          <>
        <section className="inspector-section">
          <div className="section-heading">
            <ShieldCheck size={14} aria-hidden="true" />
            <strong>系统策略</strong>
          </div>
          <div className="key-value-list">
            <span>策略</span><strong>{policy ? `${policy.policy_id}@${policy.version}` : "加载中"}</strong>
            <span>项目</span><strong>{project?.name ?? "未登记"}</strong>
            <span>机器合同</span><strong className={policyStatus?.acknowledged ? "ok-text" : "waiting-text"}>{policyStatus?.acknowledged ? "已确认" : "需要确认"}</strong>
            <span>中文展示</span><strong className={policyStatus?.presentation_acknowledged ? "ok-text" : "waiting-text"}>{policyStatus?.presentation_acknowledged ? "已确认" : "需要确认"}</strong>
          </div>
        </section>

        <section className="inspector-section">
          <div className="readiness-heading">
            <div className="section-heading"><FileLock2 size={14} aria-hidden="true" /><strong>就绪门禁</strong></div>
            <span>{passedGates}/{snapshot?.readiness_gates.length ?? 8}</span>
          </div>
          <div className="readiness-bar" aria-label="就绪进度">
            {(snapshot?.readiness_gates ?? Array.from({ length: 8 }, (_, index) => ({ gate: String(index), passed: false }))).map((gate) => (
              <span key={gate.gate} className={gate.passed ? "done" : ""} />
            ))}
          </div>
          <div className="gate-list">
            {(snapshot?.readiness_gates ?? []).map((gate) => (
              <div className="gate-row" key={gate.gate}>
                {gate.passed ? <Check size={13} aria-hidden="true" /> : <Circle size={12} aria-hidden="true" />}
                <span>{readinessGateLabel(gate.gate)}</span>
              </div>
            ))}
            {!snapshot && <p className="inspector-empty">创建需求发现会话后开始计算就绪度。</p>}
          </div>
        </section>

        {snapshot && (
          <section className="inspector-section">
            <div className="section-heading"><Check size={14} aria-hidden="true" /><strong>用户确认</strong></div>
            <div className="confirmation-list">
              {Object.entries(snapshot.confirmations).map(([checkpoint, confirmed]) => (
                <div key={checkpoint}>
                  {confirmed ? <Check size={13} aria-hidden="true" /> : <Circle size={12} aria-hidden="true" />}
                  <span>{confirmationLabel(checkpoint)}</span>
                </div>
              ))}
            </div>
          </section>
        )}

        <section className="inspector-section">
          <div className="section-heading"><AlertCircle size={14} aria-hidden="true" /><strong>阻塞项</strong></div>
          <p className="inspector-empty">
            {snapshot?.open_decision_count
              ? `仍需用户完成 ${snapshot.open_decision_count} 项决策。`
              : "当前没有待处理的用户决策。"}
          </p>
        </section>

        <div className={`execution-lock ${executionAuthority.state}`}>
          <strong><LockKeyhole size={14} aria-hidden="true" /> {executionAuthority.sidebarLabel}</strong>
          <p>{executionAuthority.detail}</p>
        </div>
          </>
        )}
        </>}
      </div>
    </aside>
  );
}

function ContractInspector({ contracts }: { contracts: LoopContractReview[] }) {
  if (contracts.length === 0) {
    return <p className="inspector-empty">只有冻结事实源并确认交付计划后，才会生成任务循环合同。</p>;
  }
  return (
    <div className="contract-inspector-list">
      {contracts.map((contract) => (
        <section key={contract.id} className="inspector-section">
          <div className="section-heading"><FileLock2 size={14} aria-hidden="true" /><strong>{contract.task_title}</strong></div>
          <div className="key-value-list">
            <span>状态</span><strong className={contract.execution_authorized ? "ok-text" : "waiting-text"}>{contractStatusLabel(contract.status)}</strong>
            <span>快照</span><strong>{contract.source_snapshot_id}</strong>
            <span>尝试次数</span><strong>{contract.terms.budgets.max_attempts}</strong>
            <span>执行</span><strong>{contract.execution_authorized ? "已授权" : "已锁定"}</strong>
          </div>
        </section>
      ))}
    </div>
  );
}
