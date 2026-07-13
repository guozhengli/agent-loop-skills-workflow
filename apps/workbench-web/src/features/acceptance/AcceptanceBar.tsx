import { Check, LoaderCircle, RotateCcw, ShieldAlert, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";

import {
  acknowledgePolicy,
  getTaskEvidence,
  recordAcceptance,
  type TaskEvidence
} from "../../api/client";
import { AcceptancePolicyGate } from "./AcceptancePolicyGate";
import { AcceptanceRecordView } from "./AcceptanceRecordView";

export interface AcceptanceActions {
  getTaskEvidence: typeof getTaskEvidence;
  acknowledgePolicy: typeof acknowledgePolicy;
  recordAcceptance: typeof recordAcceptance;
}

const defaultActions: AcceptanceActions = { getTaskEvidence, acknowledgePolicy, recordAcceptance };

export function AcceptanceBar({ projectId, evidence, actions = defaultActions, onEvidenceChange }: {
  projectId: string;
  evidence: TaskEvidence;
  actions?: AcceptanceActions;
  onEvidenceChange: (evidence: TaskEvidence) => void;
}) {
  const [composerOpen, setComposerOpen] = useState(false);
  const [reason, setReason] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const viewKey = `${projectId}:${evidence.task.id}`;
  const viewRef = useRef({ key: viewKey, generation: 0 });
  const requestRef = useRef<symbol | null>(null);
  if (viewRef.current.key !== viewKey) {
    viewRef.current = { key: viewKey, generation: viewRef.current.generation + 1 };
    requestRef.current = null;
  }
  useEffect(() => {
    setComposerOpen(false);
    setReason("");
    setSubmitting(false);
    setError(null);
  }, [viewKey]);
  const run = evidence.run;
  const complete = Boolean(
    run?.status === "passed" &&
    evidence.bindings.current &&
    evidence.bindings.source_of_truth_integrity &&
    evidence.bindings.execution_authority_integrity &&
    evidence.completion_integrity.status === "valid"
  );

  if (evidence.acceptance && integrityBlocks(evidence.acceptance_integrity.status)) {
    return (
      <section className="acceptance-integrity-blocker" role="alert">
        <ShieldAlert size={15} />
        <strong>Acceptance integrity invalid</strong>
        <span>{evidence.acceptance_integrity.reason ?? "The immutable acceptance projection cannot be verified."}</span>
      </section>
    );
  }
  if (evidence.acceptance) return <AcceptanceRecordView record={evidence.acceptance} />;
  if (!evidence.acceptance_policy.acknowledged) {
    return <AcceptancePolicyGate policy={evidence.acceptance_policy} submitting={submitting} onAcknowledge={() => void acknowledge()} />;
  }
  if (!complete || !run) {
    return <section className="acceptance-locked"><ShieldAlert size={15} /><strong>Acceptance locked</strong><span>{evidence.completion_integrity.reason ?? "Current complete evidence is required."}</span></section>;
  }

  return (
    <section className="acceptance-bar" aria-label="Acceptance controls">
      {error && <p role="alert">{error}</p>}
      {!composerOpen ? (
        <div>
          <button type="button" disabled={submitting} onClick={() => void submit("accepted")}><Check size={14} />Accept</button>
          <button type="button" disabled={submitting} onClick={() => setComposerOpen(true)}><RotateCcw size={14} />Request changes</button>
        </div>
      ) : (
        <div className="change-request-composer">
          <label htmlFor="change-request-reason">Change request reason</label>
          <textarea id="change-request-reason" value={reason} onChange={(event) => setReason(event.target.value)} />
          <div>
            <button type="button" title="Cancel change request" aria-label="Cancel change request" onClick={() => { setComposerOpen(false); setReason(""); }}><X size={14} /></button>
            <button type="button" disabled={submitting || !reason.trim()} onClick={() => void submit("change_requested")}>
              {submitting ? <LoaderCircle size={14} className="spin" /> : <RotateCcw size={14} />}Submit change request
            </button>
          </div>
        </div>
      )}
    </section>
  );

  async function acknowledge() {
    if (requestRef.current) return;
    const operation = Symbol("acceptance-acknowledgement");
    const selection = { ...viewRef.current };
    requestRef.current = operation;
    setSubmitting(true);
    setError(null);
    try {
      const acknowledgement = await actions.acknowledgePolicy(projectId, evidence.acceptance_policy);
      if (!isCurrentView(viewRef.current, selection)) return;
      onEvidenceChange({
        ...evidence,
        acceptance_policy: {
          ...evidence.acceptance_policy,
          acknowledged: true,
          acknowledgement_id: acknowledgement.id
        }
      });
    } catch (cause) {
      if (isCurrentView(viewRef.current, selection)) setError(errorMessage(cause));
    } finally {
      if (requestRef.current === operation) requestRef.current = null;
      if (isCurrentView(viewRef.current, selection)) setSubmitting(false);
    }
  }

  async function submit(decision: "accepted" | "change_requested") {
    if (requestRef.current || !run) return;
    const operation = Symbol("acceptance-decision");
    const selection = { ...viewRef.current };
    requestRef.current = operation;
    setSubmitting(true);
    setError(null);
    try {
      const refreshed = await actions.getTaskEvidence(evidence.task.id);
      if (!isCurrentView(viewRef.current, selection)) return;
      if (refreshed.acceptance) {
        onEvidenceChange(refreshed);
        return;
      }
      if (!acceptanceReady(refreshed)) throw new Error("Evidence changed; acceptance is locked.");
      const trimmedReason = decision === "change_requested" ? reason.trim() : undefined;
      await actions.recordAcceptance(refreshed.run!.id, decision, trimmedReason);
      if (!isCurrentView(viewRef.current, selection)) return;
      const projected = await actions.getTaskEvidence(evidence.task.id);
      if (!isCurrentView(viewRef.current, selection)) return;
      onEvidenceChange(projected);
    } catch (cause) {
      if (isCurrentView(viewRef.current, selection)) setError(errorMessage(cause));
    } finally {
      if (requestRef.current === operation) requestRef.current = null;
      if (isCurrentView(viewRef.current, selection)) setSubmitting(false);
    }
  }
}

function isCurrentView(
  current: { key: string; generation: number },
  selection: { key: string; generation: number }
) {
  return current.key === selection.key && current.generation === selection.generation;
}

function integrityBlocks(status: string) {
  return ["invalid", "missing", "hash_mismatch", "invalid_path"].includes(status);
}

function acceptanceReady(evidence: TaskEvidence) {
  return Boolean(
    evidence.run?.status === "passed" &&
    evidence.bindings.current &&
    evidence.bindings.source_of_truth_integrity &&
    evidence.bindings.execution_authority_integrity &&
    evidence.bindings.snapshot_hash_matches &&
    evidence.bindings.contract_binding_matches &&
    evidence.bindings.run_binding_matches &&
    evidence.bindings.task_context_matches &&
    evidence.completion_integrity.status === "valid" &&
    evidence.acceptance_policy.acknowledged
  );
}

function errorMessage(cause: unknown) {
  return cause instanceof Error ? cause.message : "Acceptance request failed";
}
