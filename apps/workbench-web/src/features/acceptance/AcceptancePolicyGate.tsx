import { FileKey2, LoaderCircle, ShieldCheck } from "lucide-react";

import type { PolicyReference } from "../../api/client";

export function AcceptancePolicyGate({ policy, submitting, onAcknowledge }: { policy: PolicyReference; submitting: boolean; onAcknowledge: () => void }) {
  return (
    <section className="acceptance-policy-gate">
      <header><ShieldCheck size={15} aria-hidden="true" /><strong>Acceptance policy acknowledgement</strong></header>
      <div><span>Policy</span><strong>{policy.policy_id}@{policy.version}</strong><span>Hash</span><code>{policy.content_hash}</code></div>
      <button type="button" disabled={submitting} onClick={onAcknowledge}>
        {submitting ? <LoaderCircle size={14} className="spin" /> : <FileKey2 size={14} />}
        Acknowledge acceptance policy
      </button>
    </section>
  );
}
