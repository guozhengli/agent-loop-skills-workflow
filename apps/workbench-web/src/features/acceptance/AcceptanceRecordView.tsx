import { CheckCircle2, FileLock2, RotateCcw } from "lucide-react";

import type { AcceptanceRecord } from "../../api/client";
import { acceptanceDecisionLabel } from "../../localization/statusLabels";

export function AcceptanceRecordView({ record }: { record: AcceptanceRecord }) {
  return (
    <section className={`acceptance-record ${record.decision}`} aria-label="验收记录">
      <header>
        {record.decision === "accepted" ? <CheckCircle2 size={15} /> : <RotateCcw size={15} />}
        <strong>{acceptanceDecisionLabel(record.decision)}</strong>
        <span><FileLock2 size={12} />不可变</span>
      </header>
      {record.reason && <p>{record.reason}</p>}
      <div><span>记录时间</span><strong>{record.created_at}</strong><span>路径</span><code>{record.record_path}</code></div>
    </section>
  );
}
