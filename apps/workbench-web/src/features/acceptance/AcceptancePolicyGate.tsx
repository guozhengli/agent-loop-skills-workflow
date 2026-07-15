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
  const authority = presentation?.sections.authority ?? [];
  const confirmations = presentation?.sections.confirmations ?? [];
  const forbiddenOperations = presentation?.sections.forbidden_operations ?? [];
  const routes = stringSection(presentation?.sections.routes);
  const stages = stringSection(presentation?.sections.stages);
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
          {authority.map((item) => (
            <p key={item}><Check size={12} aria-hidden="true" /><span><strong>授权边界</strong>{item}</span></p>
          ))}
          {routes.length > 0 && (
            <p><Check size={12} aria-hidden="true" /><span><strong>可选路线</strong>{routes.join("、")}</span></p>
          )}
          {stages.length > 0 && (
            <p><FileKey2 size={12} aria-hidden="true" /><span><strong>固定阶段</strong>{stages.join("、")}</span></p>
          )}
          {forbiddenOperations.map((item) => (
            <p key={item}><X size={12} aria-hidden="true" /><span><strong>禁止事项</strong>{item}</span></p>
          ))}
          {confirmations.length > 0 && (
            <p><FileKey2 size={12} aria-hidden="true" /><span><strong>必须由用户确认</strong>{confirmations.join("、")}</span></p>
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

function stringSection(value: unknown) {
  return Array.isArray(value) && value.every((item) => typeof item === "string")
    ? value
    : [];
}
