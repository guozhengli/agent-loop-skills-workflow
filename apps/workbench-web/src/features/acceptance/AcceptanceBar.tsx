import { Check, LoaderCircle, RotateCcw, ShieldAlert, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";

import {
  acknowledgePolicy,
  acknowledgePolicyPresentation,
  getAcceptancePolicy,
  getChangeIntakeForAcceptance,
  getChangeIntakePolicy,
  getPolicyAcknowledgementStatus,
  getTaskEvidence,
  recordAcceptance,
  startChangeIntake,
  type ChangeIntakeWorkbenchView,
  type PolicyAcknowledgementStatus,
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
  getChangeIntakePolicy: typeof getChangeIntakePolicy;
  getPolicyAcknowledgementStatus: typeof getPolicyAcknowledgementStatus;
  getChangeIntakeForAcceptance: typeof getChangeIntakeForAcceptance;
  startChangeIntake: typeof startChangeIntake;
  acknowledgePolicy: typeof acknowledgePolicy;
  acknowledgePolicyPresentation: typeof acknowledgePolicyPresentation;
  recordAcceptance: typeof recordAcceptance;
}

const defaultActions: AcceptanceActions = {
  getTaskEvidence,
  getAcceptancePolicy,
  getChangeIntakePolicy,
  getPolicyAcknowledgementStatus,
  getChangeIntakeForAcceptance,
  startChangeIntake,
  acknowledgePolicy,
  acknowledgePolicyPresentation,
  recordAcceptance
};

export function AcceptanceBar({ projectId, evidence, actions = defaultActions, onEvidenceChange, onOpenChangeIntake }: {
  projectId: string;
  evidence: TaskEvidence;
  actions?: AcceptanceActions;
  onEvidenceChange: (evidence: TaskEvidence) => void;
  onOpenChangeIntake?: (view: ChangeIntakeWorkbenchView) => void;
}) {
  const [composerOpen, setComposerOpen] = useState(false);
  const [reason, setReason] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [acceptancePolicy, setAcceptancePolicy] = useState<SystemLoopPolicy | null>(null);
  const [policyLoading, setPolicyLoading] = useState(false);
  const [policyError, setPolicyError] = useState<string | null>(null);
  const [changeIntakePolicy, setChangeIntakePolicy] = useState<SystemLoopPolicy | null>(null);
  const [changeIntakeStatus, setChangeIntakeStatus] = useState<PolicyAcknowledgementStatus | null>(null);
  const [existingIntake, setExistingIntake] = useState<ChangeIntakeWorkbenchView | null>(null);
  const [changeIntakeLoading, setChangeIntakeLoading] = useState(false);
  const [changeIntakeSubmitting, setChangeIntakeSubmitting] = useState(false);
  const [changeIntakeError, setChangeIntakeError] = useState<string | null>(null);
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
  const changeIntakeRequestRef = useRef<symbol | null>(null);
  if (viewRef.current.key !== viewKey) {
    viewRef.current = { key: viewKey, generation: viewRef.current.generation + 1 };
    requestRef.current = null;
    changeIntakeRequestRef.current = null;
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
  useEffect(() => {
    let active = true;
    setChangeIntakePolicy(null);
    setChangeIntakeStatus(null);
    setExistingIntake(null);
    setChangeIntakeError(null);
    if (evidence.acceptance?.decision !== "change_requested") {
      setChangeIntakeLoading(false);
      return () => { active = false; };
    }

    setChangeIntakeLoading(true);
    actions.getChangeIntakePolicy()
      .then(async (loadedPolicy) => {
        const [status, intake] = await Promise.all([
          actions.getPolicyAcknowledgementStatus(projectId, loadedPolicy),
          actions.getChangeIntakeForAcceptance(evidence.acceptance!.id)
        ]);
        if (!changeIntakePolicyMatchesStatus(loadedPolicy, status)) {
          throw new Error("变更受理策略展示版本与项目确认状态不一致，已锁定入口。");
        }
        if (!active) return;
        setChangeIntakePolicy(loadedPolicy);
        setChangeIntakeStatus(status);
        setExistingIntake(intake);
      })
      .catch((cause) => active && setChangeIntakeError(changeIntakeErrorMessage(cause)))
      .finally(() => active && setChangeIntakeLoading(false));

    return () => { active = false; };
  }, [actions, evidence.acceptance?.id, evidence.acceptance?.decision, projectId, viewKey]);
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
  if (evidence.acceptance) {
    return (
      <div className="acceptance-record-stack">
        <AcceptanceRecordView record={evidence.acceptance} />
        {evidence.acceptance.decision === "change_requested" && (
          <section className="change-intake-entry" aria-label="变更受理入口">
            {changeIntakeLoading && <p role="status"><LoaderCircle size={14} className="spin" />正在检查变更受理状态</p>}
            {changeIntakeError && <p role="alert">{changeIntakeError}</p>}
            {!changeIntakeLoading && !changeIntakeError && existingIntake && (
              <button type="button" disabled={changeIntakeSubmitting} onClick={() => onOpenChangeIntake?.(existingIntake)}>
                <RotateCcw size={14} />继续变更受理
              </button>
            )}
            {!changeIntakeLoading && !changeIntakeError && !existingIntake && changeIntakePolicy && changeIntakeStatus && (
              changeIntakeStatus.acknowledged && changeIntakeStatus.presentation_acknowledged
                ? (
                  <button type="button" disabled={changeIntakeSubmitting} onClick={() => void beginChangeIntake()}>
                    {changeIntakeSubmitting ? <LoaderCircle size={14} className="spin" /> : <RotateCcw size={14} />}
                    启动变更受理
                  </button>
                )
                : (
                  <AcceptancePolicyGate
                    policy={changeIntakePolicyReference(changeIntakePolicy, changeIntakeStatus)}
                    presentation={changeIntakePolicy.presentation}
                    loading={false}
                    error={null}
                    submitting={changeIntakeSubmitting}
                    title="确认变更受理策略"
                    loadingCopy="正在加载变更受理策略内容。"
                    unavailableCopy="变更受理策略内容不可用。"
                    actionLabel="确认变更受理策略"
                    onAcknowledge={() => void acknowledgeChangeIntakePolicy()}
                  />
                )
            )}
          </section>
        )}
      </div>
    );
  }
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

  async function acknowledgeChangeIntakePolicy() {
    if (changeIntakeRequestRef.current || !changeIntakePolicy || !changeIntakeStatus) return;
    const operation = Symbol("change-intake-acknowledgement");
    const selection = { ...viewRef.current };
    changeIntakeRequestRef.current = operation;
    setChangeIntakeSubmitting(true);
    setChangeIntakeError(null);
    try {
      const acknowledgement = changeIntakeStatus.acknowledged
        ? changeIntakeStatus.acknowledgement
        : await actions.acknowledgePolicy(projectId, {
            policy_id: changeIntakePolicy.policy_id,
            version: changeIntakePolicy.version,
            content_hash: changeIntakePolicy.content_hash
          });
      const presentationAcknowledgement = changeIntakeStatus.presentation_acknowledged
        ? changeIntakeStatus.presentation_acknowledgement
        : await actions.acknowledgePolicyPresentation(projectId, changeIntakePolicy.presentation.reference);
      if (!isCurrentView(viewRef.current, selection)) return;
      setChangeIntakeStatus({
        ...changeIntakeStatus,
        acknowledged: true,
        acknowledgement,
        presentation_acknowledged: true,
        presentation_acknowledgement: presentationAcknowledgement
      });
    } catch (cause) {
      if (isCurrentView(viewRef.current, selection)) setChangeIntakeError(changeIntakeErrorMessage(cause));
    } finally {
      if (changeIntakeRequestRef.current === operation) changeIntakeRequestRef.current = null;
      if (isCurrentView(viewRef.current, selection)) setChangeIntakeSubmitting(false);
    }
  }

  async function beginChangeIntake() {
    if (changeIntakeRequestRef.current || evidence.acceptance?.decision !== "change_requested") return;
    const operation = Symbol("change-intake-start");
    const selection = { ...viewRef.current };
    changeIntakeRequestRef.current = operation;
    setChangeIntakeSubmitting(true);
    setChangeIntakeError(null);
    try {
      const intake = await actions.startChangeIntake(evidence.acceptance.id);
      if (!isCurrentView(viewRef.current, selection)) return;
      setExistingIntake(intake);
      onOpenChangeIntake?.(intake);
    } catch (cause) {
      if (isCurrentView(viewRef.current, selection)) setChangeIntakeError(changeIntakeErrorMessage(cause));
    } finally {
      if (changeIntakeRequestRef.current === operation) changeIntakeRequestRef.current = null;
      if (isCurrentView(viewRef.current, selection)) setChangeIntakeSubmitting(false);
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

function changeIntakePolicyMatchesStatus(
  loaded: SystemLoopPolicy,
  status: PolicyAcknowledgementStatus
) {
  const presentation = loaded.presentation.reference;
  return loaded.policy_id === status.policy.policy_id &&
    loaded.version === status.policy.version &&
    loaded.content_hash === status.policy.content_hash &&
    presentation.policy_id === status.presentation.policy_id &&
    presentation.policy_version === status.presentation.policy_version &&
    presentation.policy_hash === status.presentation.policy_hash &&
    presentation.locale === status.presentation.locale &&
    presentation.presentation_version === status.presentation.presentation_version &&
    presentation.presentation_hash === status.presentation.presentation_hash;
}

function changeIntakePolicyReference(
  policy: SystemLoopPolicy,
  status: PolicyAcknowledgementStatus
): TaskEvidence["acceptance_policy"] {
  return {
    policy_id: policy.policy_id,
    version: policy.version,
    content_hash: policy.content_hash,
    acknowledged: status.acknowledged,
    acknowledgement_id: status.acknowledgement?.id ?? null,
    presentation: policy.presentation.reference,
    presentation_acknowledged: status.presentation_acknowledged,
    presentation_acknowledgement_id: status.presentation_acknowledgement?.id ?? null
  };
}

function changeIntakeErrorMessage(cause: unknown) {
  if (cause instanceof WorkbenchApiError && containsChinese(cause.message)) return cause.message;
  return cause instanceof Error && containsChinese(cause.message)
    ? cause.message
    : "变更受理请求失败";
}
