import { AlertTriangle, Check, Circle, FileSearch, Link2, ShieldCheck, TerminalSquare } from "lucide-react";
import { useEffect, useState } from "react";

import type { TaskEvidence, TaskEvidenceArtifact } from "../../api/client";
import { EvidenceArtifactViewer, isSafeArtifactPath } from "./EvidenceArtifactViewer";
import { integrityStatusLabel, statusLabel } from "../../localization/statusLabels";

export function EvidenceInspector({ evidence }: { evidence: TaskEvidence }) {
  const [selectedPath, setSelectedPath] = useState(evidence.artifacts[0]?.path ?? null);
  useEffect(() => {
    if (!evidence.artifacts.some((artifact) => artifact.path === selectedPath)) {
      setSelectedPath(evidence.artifacts[0]?.path ?? null);
    }
  }, [evidence.artifacts, selectedPath]);
  const selected = evidence.artifacts.find((artifact) => artifact.path === selectedPath) ?? null;
  const iteration = evidence.iterations.at(-1);
  const result = recordValue(iteration?.result);
  const reviewer = recordValue(iteration?.reviewer);
  const changedFiles = stringArray(result?.changed_files);
  const findings = arrayValue(reviewer?.finding_details);
  return (
    <div className="evidence-inspector">
      <section className="evidence-inspector-section">
        <header><Link2 size={14} aria-hidden="true" /><strong>绑定完整性</strong></header>
        <div className="integrity-list">
          <IntegrityRow label="绑定关系为当前版本" passed={evidence.bindings.current} />
          <IntegrityRow label="事实源" passed={evidence.bindings.source_of_truth_integrity} />
          <IntegrityRow label="执行权限" passed={evidence.bindings.execution_authority_integrity} />
          <IntegrityRow label="合同绑定" passed={evidence.bindings.contract_binding_matches} />
          <IntegrityRow label="任务上下文" passed={evidence.bindings.task_context_matches} />
        </div>
      </section>

      <section className="evidence-inspector-section">
        <header><TerminalSquare size={14} aria-hidden="true" /><strong>验证证据</strong></header>
        <div className="evidence-command-list">
          {evidence.evidence_items.map((item) => (
            <div key={item.id} className={statusClass(item.status)}>
              <StatusIcon status={item.status} />
              <span><strong>{item.title}</strong><small>{item.command ?? item.summary}</small></span>
              <em>{statusLabel(item.status)}</em>
            </div>
          ))}
        </div>
      </section>

      {reviewer && (
        <section className="evidence-inspector-section">
          <header><ShieldCheck size={14} aria-hidden="true" /><strong>审查矩阵</strong></header>
          <Matrix title="标准" values={booleanRecord(reviewer.criterion_results)} />
          <Matrix title="证据" values={booleanRecord(reviewer.evidence_results)} />
          {findings.length > 0 && (
            <div className="reviewer-finding-list">
              {findings.map((finding, index) => {
                const value = recordValue(finding);
                return <p key={index}><AlertTriangle size={12} aria-hidden="true" />{textValue(value?.message) ?? "审查发现"}</p>;
              })}
            </div>
          )}
        </section>
      )}

      {changedFiles.length > 0 && (
        <section className="evidence-inspector-section">
          <header><FileSearch size={14} aria-hidden="true" /><strong>变更文件</strong></header>
          <div className="evidence-file-list">{changedFiles.map((file) => <code key={file}>{file}</code>)}</div>
        </section>
      )}

      <section className="evidence-inspector-section artifact-section">
        <header><FileSearch size={14} aria-hidden="true" /><strong>产物</strong></header>
        <div className="artifact-list">
          {evidence.artifacts.map((artifact) => (
            <ArtifactButton
              key={`${artifact.kind}:${artifact.path}`}
              artifact={artifact}
              selected={artifact.path === selectedPath}
              onClick={() => setSelectedPath(artifact.path)}
            />
          ))}
        </div>
        <EvidenceArtifactViewer artifact={selected} />
      </section>
    </div>
  );
}

function IntegrityRow({ label, passed }: { label: string; passed: boolean }) {
  return <div className={passed ? "passed" : "failed"}><StatusIcon status={passed ? "passed" : "failed"} /><span>{label}</span><strong>{passed ? "有效" : "无效"}</strong></div>;
}

function Matrix({ title, values }: { title: string; values: Record<string, boolean> }) {
  return (
    <div className="evidence-matrix">
      <strong>{title}</strong>
      {Object.entries(values).map(([label, passed]) => (
        <div key={label}><StatusIcon status={passed ? "passed" : "failed"} /><span>{label}</span><em>{passed ? "通过" : "失败"}</em></div>
      ))}
    </div>
  );
}

function ArtifactButton({ artifact, selected, onClick }: { artifact: TaskEvidenceArtifact; selected: boolean; onClick: () => void }) {
  const label = artifactLabel(artifact.kind);
  const status = `产物${integrityStatusLabel(artifact.integrity)}`;
  return (
    <button className={selected ? "selected" : ""} type="button" aria-label={`${label} ${status}`} onClick={onClick}>
      <StatusIcon status={artifact.integrity} />
      <span><strong>{label}</strong><small>{displayPath(artifact.path)}</small></span>
      <em>{integrityStatusLabel(artifact.integrity)}</em>
    </button>
  );
}

function displayPath(path: string) {
  return isSafeArtifactPath(path) ? path : "无效的产物路径";
}

function StatusIcon({ status }: { status: string }) {
  if (["passed", "approved", "valid"].includes(status)) return <Check size={12} aria-hidden="true" />;
  if (["failed", "missing", "hash_mismatch", "invalid_path", "invalid"].includes(status)) return <AlertTriangle size={12} aria-hidden="true" />;
  return <Circle size={11} aria-hidden="true" />;
}

function statusClass(status: string) {
  return ["passed", "approved", "valid"].includes(status) ? "passed" : ["failed", "invalid"].includes(status) ? "failed" : "neutral";
}

function artifactLabel(kind: string) {
  const labels: Record<string, string> = {
    change_summary: "变更摘要",
    evidence_manifest: "证据清单",
    verification_output: "验证输出",
    reviewer_result: "审查结果",
    acceptance_record: "验收记录",
    knowledge_candidate: "知识候选"
  };
  return labels[kind] ?? `产物（${kind}）`;
}

function recordValue(value: unknown) {
  return value && typeof value === "object" && !Array.isArray(value) ? value as Record<string, unknown> : null;
}

function booleanRecord(value: unknown) {
  const record = recordValue(value);
  if (!record) return {};
  return Object.fromEntries(Object.entries(record).filter((entry): entry is [string, boolean] => typeof entry[1] === "boolean"));
}

function stringArray(value: unknown) {
  return Array.isArray(value) ? value.filter((item): item is string => typeof item === "string") : [];
}

function arrayValue(value: unknown) {
  return Array.isArray(value) ? value : [];
}

function textValue(value: unknown) {
  return typeof value === "string" && value.trim() ? value : null;
}
