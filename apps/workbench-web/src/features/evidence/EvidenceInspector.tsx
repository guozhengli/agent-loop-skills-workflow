import { AlertTriangle, Check, Circle, FileSearch, Link2, ShieldCheck, TerminalSquare } from "lucide-react";
import { useEffect, useState } from "react";

import type { TaskEvidence, TaskEvidenceArtifact } from "../../api/client";
import { EvidenceArtifactViewer, isSafeArtifactPath } from "./EvidenceArtifactViewer";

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
        <header><Link2 size={14} aria-hidden="true" /><strong>Binding integrity</strong></header>
        <div className="integrity-list">
          <IntegrityRow label="Bindings current" passed={evidence.bindings.current} />
          <IntegrityRow label="Source of Truth" passed={evidence.bindings.source_of_truth_integrity} />
          <IntegrityRow label="Execution authority" passed={evidence.bindings.execution_authority_integrity} />
          <IntegrityRow label="Contract binding" passed={evidence.bindings.contract_binding_matches} />
          <IntegrityRow label="Task context" passed={evidence.bindings.task_context_matches} />
        </div>
      </section>

      <section className="evidence-inspector-section">
        <header><TerminalSquare size={14} aria-hidden="true" /><strong>Verification evidence</strong></header>
        <div className="evidence-command-list">
          {evidence.evidence_items.map((item) => (
            <div key={item.id} className={statusClass(item.status)}>
              <StatusIcon status={item.status} />
              <span><strong>{item.title}</strong><small>{item.command ?? item.summary}</small></span>
              <em>{item.status}</em>
            </div>
          ))}
        </div>
      </section>

      {reviewer && (
        <section className="evidence-inspector-section">
          <header><ShieldCheck size={14} aria-hidden="true" /><strong>Checker matrix</strong></header>
          <Matrix title="Criteria" values={booleanRecord(reviewer.criterion_results)} />
          <Matrix title="Evidence" values={booleanRecord(reviewer.evidence_results)} />
          {findings.length > 0 && (
            <div className="reviewer-finding-list">
              {findings.map((finding, index) => {
                const value = recordValue(finding);
                return <p key={index}><AlertTriangle size={12} aria-hidden="true" />{textValue(value?.message) ?? "Reviewer finding"}</p>;
              })}
            </div>
          )}
        </section>
      )}

      {changedFiles.length > 0 && (
        <section className="evidence-inspector-section">
          <header><FileSearch size={14} aria-hidden="true" /><strong>Changed files</strong></header>
          <div className="evidence-file-list">{changedFiles.map((file) => <code key={file}>{file}</code>)}</div>
        </section>
      )}

      <section className="evidence-inspector-section artifact-section">
        <header><FileSearch size={14} aria-hidden="true" /><strong>Artifacts</strong></header>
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
  return <div className={passed ? "passed" : "failed"}><StatusIcon status={passed ? "passed" : "failed"} /><span>{label}</span><strong>{passed ? "Valid" : "Invalid"}</strong></div>;
}

function Matrix({ title, values }: { title: string; values: Record<string, boolean> }) {
  return (
    <div className="evidence-matrix">
      <strong>{title}</strong>
      {Object.entries(values).map(([label, passed]) => (
        <div key={label}><StatusIcon status={passed ? "passed" : "failed"} /><span>{label}</span><em>{passed ? "Pass" : "Fail"}</em></div>
      ))}
    </div>
  );
}

function ArtifactButton({ artifact, selected, onClick }: { artifact: TaskEvidenceArtifact; selected: boolean; onClick: () => void }) {
  const label = artifactLabel(artifact.kind);
  const status = `Artifact ${artifact.integrity.replaceAll("_", " ")}`;
  return (
    <button className={selected ? "selected" : ""} type="button" aria-label={`${label} ${status}`} onClick={onClick}>
      <StatusIcon status={artifact.integrity} />
      <span><strong>{label}</strong><small>{displayPath(artifact.path)}</small></span>
      <em>{artifact.integrity.replaceAll("_", " ")}</em>
    </button>
  );
}

function displayPath(path: string) {
  return isSafeArtifactPath(path) ? path : "Invalid artifact path";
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
  const label = kind.replaceAll("_", " ");
  return label.charAt(0).toUpperCase() + label.slice(1);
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
