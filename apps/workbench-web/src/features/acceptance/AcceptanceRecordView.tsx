import { CheckCircle2, FileLock2, RotateCcw } from "lucide-react";

import type { AcceptanceRecord } from "../../api/client";

export function AcceptanceRecordView({ record }: { record: AcceptanceRecord }) {
  return (
    <section className={`acceptance-record ${record.decision}`} aria-label="Acceptance record">
      <header>
        {record.decision === "accepted" ? <CheckCircle2 size={15} /> : <RotateCcw size={15} />}
        <strong>{record.decision}</strong>
        <span><FileLock2 size={12} />Immutable</span>
      </header>
      {record.reason && <p>{record.reason}</p>}
      <div><span>Recorded</span><strong>{record.created_at}</strong><span>Path</span><code>{record.record_path}</code></div>
    </section>
  );
}
