import { AlertTriangle, Check, CircleDot, FileText, ShieldCheck, TerminalSquare } from "lucide-react";

import type { TaskEvidence } from "../../api/client";
import { integrityStatusLabel, statusLabel } from "../../localization/statusLabels";
import { evidenceTextLabel } from "../../localization/evidenceLabels";

export function ChangeSummaryThread({ evidence }: { evidence: TaskEvidence }) {
  return (
    <section className="change-summary-thread" aria-label="变更摘要">
      <header>
        <FileText size={15} aria-hidden="true" />
        <strong>变更摘要</strong>
        <span className={`completion-integrity-status ${evidence.completion_integrity.status}`}>
          {integrityStatusLabel(evidence.completion_integrity.status)}
        </span>
      </header>
      {evidence.iterations.map((iteration) => (
        <IterationSummary key={iteration.id} iteration={iteration} />
      ))}
      {evidence.evidence_items.length > 0 && (
        <div className="evidence-item-list">
          {evidence.evidence_items.map((item) => (
            <div key={item.id} className={`evidence-item ${item.status}`}>
              <EvidenceStatusIcon status={item.status} />
              <span>
                <strong>{evidenceTextLabel(item.title)}</strong>
                <small>{evidenceTextLabel(item.summary)}</small>
              </span>
              <span className="evidence-item-status">{statusLabel(item.status)}</span>
            </div>
          ))}
        </div>
      )}
    </section>
  );
}

function IterationSummary({ iteration }: { iteration: TaskEvidence["iterations"][number] }) {
  const result = objectValue(iteration.result);
  const verification = objectValue(iteration.verification);
  const reviewer = objectValue(iteration.reviewer);
  const changeSummary = textValue(result?.change_summary) ?? textValue(result?.summary);
  const verificationSummary = textValue(verification?.summary);
  const reviewerSummary = textValue(reviewer?.summary);
  const changedFiles = Array.isArray(result?.changed_files)
    ? result.changed_files.filter((file): file is string => typeof file === "string")
    : [];

  return (
    <article className="change-iteration">
      <header>
        <strong>第 {iteration.sequence} 次迭代</strong>
        <span>{statusLabel(iteration.disposition ?? iteration.status)}</span>
      </header>
      {changeSummary && <p className="change-summary-lead">{changeSummary}</p>}
      {changedFiles.length > 0 && (
        <div className="changed-file-list">
          {changedFiles.map((file) => <code key={file}>{file}</code>)}
        </div>
      )}
      {(verificationSummary || reviewerSummary) && (
        <div className="evidence-summary-grid">
          {verificationSummary && (
            <div>
              <TerminalSquare size={14} aria-hidden="true" />
              <span>验证</span>
              <strong>{evidenceTextLabel(verificationSummary)}</strong>
            </div>
          )}
          {reviewerSummary && (
            <div>
              <ShieldCheck size={14} aria-hidden="true" />
              <span>审查</span>
              <strong>{reviewerSummary}</strong>
            </div>
          )}
        </div>
      )}
    </article>
  );
}

function EvidenceStatusIcon({ status }: { status: string }) {
  if (status === "passed" || status === "approved" || status === "valid") {
    return <Check size={13} aria-hidden="true" />;
  }
  if (status === "failed" || status === "blocked" || status === "invalid") {
    return <AlertTriangle size={13} aria-hidden="true" />;
  }
  return <CircleDot size={13} aria-hidden="true" />;
}

function objectValue(value: unknown) {
  return value && typeof value === "object" ? value as Record<string, unknown> : null;
}

function textValue(value: unknown) {
  return typeof value === "string" && value.trim() ? value : null;
}
