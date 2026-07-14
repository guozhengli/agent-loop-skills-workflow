import { Check, LoaderCircle, RotateCcw, ShieldAlert, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";

import {
  acknowledgePolicy,
  acknowledgePolicyPresentation,
  getAcceptancePolicy,
  getTaskEvidence,
  recordAcceptance,
  type SystemLoopPolicy,
  type TaskEvidence,
  WorkbenchApiError
} from "../../api/client";
import { localizedRequestError } from "../../localization/zh-CN";
import { AcceptancePolicyGate } from "./AcceptancePolicyGate";
import { AcceptanceRecordView } from "./AcceptanceRecordView";

export interface AcceptanceActions {
  getTaskEvidence: typeof getTaskEvidence;
  getAcceptancePolicy: typeof getAcceptancePolicy;
  acknowledgePolicy: typeof acknowledgePolicy;
  acknowledgePolicyPresentation: typeof acknowledgePolicyPresentation;
  recordAcceptance: typeof recordAcceptance;
}

const defaultActions: AcceptanceActions = {
  getTaskEvidence,
  getAcceptancePolicy,
  acknowledgePolicy,
  acknowledgePolicyPresentation,
  recordAcceptance
};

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
  const [acceptancePolicy, setAcceptancePolicy] = useState<SystemLoopPolicy | null>(null);
  const [policyLoading, setPolicyLoading] = useState(false);
  const [policyError, setPolicyError] = useState<string | null>(null);
  const viewKey = `${projectId}:${evidence.task.id}`;
  const gateRequired = !evidence.acceptance_policy.acknowledged ||
    !evidence.acceptance_policy.presentation_acknowledged;
  const policyBindingKey = acceptancePolicyBindingKey(evidence.acceptance_policy);
  const displayedAcceptancePolicy = acceptancePolicy &&
    acceptancePolicyMatches(acceptancePolicy, evidence.acceptance_policy)
    ? acceptancePolicy
    : null;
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
  useEffect(() => {
    let active = true;
    setAcceptancePolicy(null);
    setPolicyError(null);
    if (!gateRequired) {
      setPolicyLoading(false);
      return () => { active = false; };
    }

    setPolicyLoading(true);
    actions.getAcceptancePolicy()
      .then((loadedPolicy) => {
        if (!acceptancePolicyMatches(loadedPolicy, evidence.acceptance_policy)) {
          throw new Error("验收策略展示版本与当前证据绑定不一致，已锁定确认。");
        }
        if (active) setAcceptancePolicy(loadedPolicy);
      })
      .catch((cause) => {
        if (active) setPolicyError(errorMessage(cause));
      })
      .finally(() => {
        if (active) setPolicyLoading(false);
      });

    return () => { active = false; };
  }, [actions, gateRequired, policyBindingKey, viewKey]);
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
        <strong>验收记录完整性异常</strong>
        <span>{evidence.acceptance_integrity.reason ?? "无法验证不可变验收投影。"}</span>
      </section>
    );
  }
  if (evidence.acceptance) return <AcceptanceRecordView record={evidence.acceptance} />;
  if (gateRequired) {
    return (
      <AcceptancePolicyGate
        policy={evidence.acceptance_policy}
        presentation={displayedAcceptancePolicy?.presentation ?? null}
        loading={policyLoading}
        error={policyError}
        submitting={submitting}
        onAcknowledge={() => void acknowledge()}
      />
    );
  }
  if (!complete || !run) {
    return <section className="acceptance-locked"><ShieldAlert size={15} /><strong>验收已锁定</strong><span>{evidence.completion_integrity.reason ?? "需要当前且完整有效的证据。"}</span></section>;
  }

  return (
    <section className="acceptance-bar" aria-label="验收操作">
      {error && <p role="alert">{error}</p>}
      {!composerOpen ? (
        <div>
          <button type="button" disabled={submitting} onClick={() => void submit("accepted")}><Check size={14} />接受</button>
          <button type="button" disabled={submitting} onClick={() => setComposerOpen(true)}><RotateCcw size={14} />请求变更</button>
        </div>
      ) : (
        <div className="change-request-composer">
          <label htmlFor="change-request-reason">变更原因</label>
          <textarea id="change-request-reason" value={reason} onChange={(event) => setReason(event.target.value)} />
          <div>
            <button type="button" title="取消变更请求" aria-label="取消变更请求" onClick={() => { setComposerOpen(false); setReason(""); }}><X size={14} /></button>
            <button type="button" disabled={submitting || !reason.trim()} onClick={() => void submit("change_requested")}>
              {submitting ? <LoaderCircle size={14} className="spin" /> : <RotateCcw size={14} />}提交变更请求
            </button>
          </div>
        </div>
      )}
    </section>
  );

  async function acknowledge() {
    if (requestRef.current || !displayedAcceptancePolicy) return;
    const operation = Symbol("acceptance-acknowledgement");
    const selection = { ...viewRef.current };
    requestRef.current = operation;
    setSubmitting(true);
    setError(null);
    try {
      const acknowledgement = evidence.acceptance_policy.acknowledged
        ? null
        : await actions.acknowledgePolicy(projectId, {
            policy_id: evidence.acceptance_policy.policy_id,
            version: evidence.acceptance_policy.version,
            content_hash: evidence.acceptance_policy.content_hash
          });
      const presentationAcknowledgement = evidence.acceptance_policy.presentation_acknowledged
        ? null
        : await actions.acknowledgePolicyPresentation(
            projectId,
            evidence.acceptance_policy.presentation
          );
      if (!isCurrentView(viewRef.current, selection)) return;
      onEvidenceChange({
        ...evidence,
        acceptance_policy: {
          ...evidence.acceptance_policy,
          acknowledged: true,
          acknowledgement_id: acknowledgement?.id ?? evidence.acceptance_policy.acknowledgement_id,
          presentation_acknowledged: true,
          presentation_acknowledgement_id: presentationAcknowledgement?.id ?? evidence.acceptance_policy.presentation_acknowledgement_id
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
      if (!acceptanceReady(refreshed)) throw new Error("证据状态已经变化，验收已锁定。");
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
    evidence.acceptance_policy.acknowledged &&
    evidence.acceptance_policy.presentation_acknowledged
  );
}

function errorMessage(cause: unknown) {
  if (cause instanceof WorkbenchApiError) return localizedRequestError(cause.status);
  return cause instanceof Error && containsChinese(cause.message)
    ? cause.message
    : "验收请求失败";
}

function containsChinese(value: string) {
  return /[\u3400-\u9fff]/.test(value);
}

function acceptancePolicyBindingKey(policy: TaskEvidence["acceptance_policy"]) {
  const presentation = policy.presentation;
  return [
    policy.policy_id,
    policy.version,
    policy.content_hash,
    presentation.policy_id,
    presentation.policy_version,
    presentation.policy_hash,
    presentation.locale,
    presentation.presentation_version,
    presentation.presentation_hash
  ].join(":");
}

function acceptancePolicyMatches(
  loaded: SystemLoopPolicy,
  expected: TaskEvidence["acceptance_policy"]
) {
  const presentation = loaded.presentation.reference;
  const expectedPresentation = expected.presentation;
  return loaded.policy_id === expected.policy_id &&
    loaded.version === expected.version &&
    loaded.content_hash === expected.content_hash &&
    presentation.policy_id === expectedPresentation.policy_id &&
    presentation.policy_version === expectedPresentation.policy_version &&
    presentation.policy_hash === expectedPresentation.policy_hash &&
    presentation.locale === expectedPresentation.locale &&
    presentation.presentation_version === expectedPresentation.presentation_version &&
    presentation.presentation_hash === expectedPresentation.presentation_hash;
}
