import { Check, FileKey2, LoaderCircle, ShieldCheck, X } from "lucide-react";

import type { PolicyPresentation, TaskEvidence } from "../../api/client";

export function AcceptancePolicyGate({
  policy,
  presentation,
  loading,
  error,
  submitting,
  onAcknowledge,
  title = "确认验收策略",
  loadingCopy = "正在加载验收策略内容。",
  unavailableCopy = "验收策略内容不可用。",
  actionLabel = "确认验收策略"
}: {
  policy: TaskEvidence["acceptance_policy"];
  presentation: PolicyPresentation | null;
  loading: boolean;
  error: string | null;
  submitting: boolean;
  onAcknowledge: () => void;
  title?: string;
  loadingCopy?: string;
  unavailableCopy?: string;
  actionLabel?: string;
}) {
  return (
    <section className="acceptance-policy-gate">
      <header><ShieldCheck size={15} aria-hidden="true" /><strong>{title}</strong></header>
      <p className="acceptance-policy-goal">
        {presentation?.sections.goal ?? (loading ? loadingCopy : unavailableCopy)}
      </p>
      <div className="acceptance-policy-identity">
        <span>策略</span><strong>{policy.policy_id}@{policy.version}</strong>
        <span>哈希</span><code>{policy.content_hash}</code>
      </div>
      {presentation && (
        <div className="acceptance-policy-boundaries">
          {presentation.sections.authority.map((item) => (
            <p key={item}><Check size={12} aria-hidden="true" /><span><strong>授权边界</strong>{item}</span></p>
          ))}
          {presentation.sections.forbidden_operations.map((item) => (
            <p key={item}><X size={12} aria-hidden="true" /><span><strong>禁止事项</strong>{item}</span></p>
          ))}
          {presentation.sections.confirmations.length > 0 && (
            <p><FileKey2 size={12} aria-hidden="true" /><span><strong>必须由用户确认</strong>{presentation.sections.confirmations.join("、")}</span></p>
          )}
        </div>
      )}
      {error && <p className="acceptance-policy-error" role="alert">{error}</p>}
      <button type="button" disabled={submitting || loading || !presentation || Boolean(error)} onClick={onAcknowledge}>
        {submitting || loading ? <LoaderCircle size={14} className="spin" /> : <FileKey2 size={14} />}
        {actionLabel}
      </button>
    </section>
  );
}
