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
        Fixed system contract
      </div>
      <h1 id="policy-title">Confirm Demand Discovery policy</h1>
      <p className="pane-copy">This acknowledgement is required before a Discovery Session can exist.</p>

      <div className="policy-contract">
        <div className="policy-contract-head">
          <div>
            <strong>{policy ? `${policy.policy_id}@${policy.version}` : "Loading policy"}</strong>
            <span>{policy?.content_hash.slice(0, 16) ?? ""}</span>
          </div>
          <span className="verified-label"><ShieldCheck size={13} aria-hidden="true" /> Packaged</span>
        </div>
        <div className="policy-boundary-grid">
          <div>
            <span className="boundary-icon allow"><Check size={13} aria-hidden="true" /></span>
            <strong>Planning reads</strong>
            <p>Non-sensitive project context</p>
          </div>
          <div>
            <span className="boundary-icon allow"><Check size={13} aria-hidden="true" /></span>
            <strong>Planning writes</strong>
            <p>Demand drafts under .ai-dev</p>
          </div>
          <div>
            <span className="boundary-icon deny"><X size={13} aria-hidden="true" /></span>
            <strong>Project execution</strong>
            <p>Commands and product writes forbidden</p>
          </div>
          <div>
            <span className="boundary-icon deny"><X size={13} aria-hidden="true" /></span>
            <strong>Implicit confirmation</strong>
            <p>User checkpoints cannot be inferred</p>
          </div>
        </div>
      </div>

      <button
        className="primary-button"
        type="button"
        disabled={submitting || !policy}
        onClick={() => void onAcknowledge()}
      >
        {submitting ? <LoaderCircle size={15} className="spin" aria-hidden="true" /> : <ShieldCheck size={15} aria-hidden="true" />}
        Acknowledge policy
      </button>
    </section>
  );
}
