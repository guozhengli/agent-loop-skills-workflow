import { Check, FileLock2, LoaderCircle, ShieldCheck, X } from "lucide-react";
import type { SystemLoopPolicy } from "../../api/client";

interface Props {
  policy: SystemLoopPolicy | null;
  submitting: boolean;
  onAcknowledge: () => Promise<void>;
}

export function PolicyGate({ policy, submitting, onAcknowledge }: Props) {
  return (
    <section className="onboarding-pane policy-pane" aria-labelledby="policy-title">
      <div className="pane-kicker">
        <FileLock2 size={16} aria-hidden="true" />
        固定系统合同
      </div>
      <h1 id="policy-title">确认需求发现策略</h1>
      <p className="pane-copy">{policy?.presentation.sections.goal ?? "正在加载策略内容。"}</p>

      <div className="policy-contract">
        <div className="policy-contract-head">
          <div>
            <strong>{policy ? `${policy.policy_id}@${policy.version}` : "正在加载策略"}</strong>
            <span>{policy?.content_hash.slice(0, 16) ?? ""}</span>
          </div>
          <span className="verified-label"><ShieldCheck size={13} aria-hidden="true" /> 已内置并校验</span>
        </div>
        <div className="policy-boundary-grid">
          {(policy?.presentation.sections.authority ?? []).map((item) => (
            <div key={item}>
              <span className="boundary-icon allow"><Check size={13} aria-hidden="true" /></span>
              <strong>授权边界</strong>
              <p>{item}</p>
            </div>
          ))}
          {(policy?.presentation.sections.forbidden_operations ?? []).map((item) => (
            <div key={item}>
              <span className="boundary-icon deny"><X size={13} aria-hidden="true" /></span>
              <strong>禁止事项</strong>
              <p>{item}</p>
            </div>
          ))}
        </div>
        {(policy?.presentation.sections.confirmations.length ?? 0) > 0 && (
          <div className="policy-confirmations">
            <strong>必须由用户确认</strong>
            <p>{policy?.presentation.sections.confirmations.join("、")}</p>
          </div>
        )}
      </div>

      <button
        className="primary-button"
        type="button"
        disabled={submitting || !policy}
        onClick={() => void onAcknowledge()}
      >
        {submitting ? <LoaderCircle size={15} className="spin" aria-hidden="true" /> : <ShieldCheck size={15} aria-hidden="true" />}
        确认策略并继续
      </button>
    </section>
  );
}
