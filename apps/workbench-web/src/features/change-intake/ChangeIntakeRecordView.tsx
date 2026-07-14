import { CheckCircle2, FileLock2 } from "lucide-react";

import type { ChangeIntakeRecord } from "../../api/client";
import { changeRouteLabel } from "../../localization/statusLabels";

export function ChangeIntakeRecordView({
  record,
  current
}: {
  record: ChangeIntakeRecord;
  current: boolean;
}) {
  return (
    <section className="change-record-view" aria-label="不可变变更受理记录">
      <div className="change-section-heading">
        <div>
          <span>不可变审计记录</span>
          <h2>{changeRouteLabel(record.selected_route)}</h2>
        </div>
        <FileLock2 size={17} aria-hidden="true" />
      </div>
      <div className="change-record-status">
        <CheckCircle2 size={14} aria-hidden="true" />
        {current ? "记录完整有效" : "记录完整性异常"}
      </div>
      <dl>
        <dt>记录 ID</dt><dd>{record.id}</dd>
        <dt>方案 hash</dt><dd>{record.proposal_hash}</dd>
        <dt>上下文 hash</dt><dd>{record.context_hash}</dd>
        <dt>文件</dt><dd>{record.record_path}</dd>
        <dt>记录 hash</dt><dd>{record.record_hash}</dd>
      </dl>
      <div className="change-output-refs">
        <strong>生成对象</strong>
        {Object.entries(record.output_refs).map(([key, value]) => (
          <div key={key}><span>{key}</span><code>{String(value)}</code></div>
        ))}
      </div>
    </section>
  );
}
