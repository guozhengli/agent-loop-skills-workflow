import { useEffect, useState } from "react";
import { AlertTriangle, ArrowLeft, LoaderCircle, Pause, Play, RotateCcw, Square } from "lucide-react";

import type {
  ChangeIntakeClarificationField,
  ChangeIntakeWorkbenchView,
  ChangeRoute,
  ConfirmChangeIntakeRouteRequest
} from "../../api/client";
import { changeIntakeStatusLabel } from "../../localization/statusLabels";
import { ChangeClarificationForm } from "./ChangeClarificationForm";
import { ChangeImpactMatrix } from "./ChangeImpactMatrix";
import { ChangeIntakeRecordView } from "./ChangeIntakeRecordView";
import { ChangeIntakeStageStrip } from "./ChangeIntakeStageStrip";
import { ChangeRequestContext } from "./ChangeRequestContext";
import { ChangeRouteConfirmation } from "./ChangeRouteConfirmation";
import { ChangeRouteSelector } from "./ChangeRouteSelector";

export interface ChangeIntakeWorkspaceActions {
  onAnswer: (field: ChangeIntakeClarificationField, answer: string) => void;
  onAnalyze: () => void;
  onConfirmRoute: (request: ConfirmChangeIntakeRouteRequest) => void;
  onMaterialize: () => void;
  onRetryMaterialization: () => void;
  onPause: () => void;
  onResume: () => void;
  onCancel: () => void;
  onBack: () => void;
  onContinue: (view: ChangeIntakeWorkbenchView) => void;
}

interface Props {
  view: ChangeIntakeWorkbenchView;
  actions: ChangeIntakeWorkspaceActions;
  pendingAction: string | null;
  error: string | null;
}

export function ChangeIntakeWorkspace({ view, actions, pendingAction, error }: Props) {
  const proposal = view.current_proposal;
  const materializationPending = pendingAction === "materialize" || pendingAction === "retry";
  const [selectedRoute, setSelectedRoute] = useState<ChangeRoute | null>(null);
  useEffect(() => {
    setSelectedRoute(view.session.selected_route ?? proposal?.recommended_route ?? null);
  }, [proposal?.id, proposal?.recommended_route, view.session.selected_route]);
  const mutable = !["materializing", "completed", "cancelled", "policy_violation"].includes(
    view.session.status
  );

  return (
    <div className="change-intake-workspace">
      <ChangeIntakeStageStrip current={view.session.stage} />
      <header className="change-intake-header">
        <div>
          <span>变更受理</span>
          <h1>先确定该改什么，再决定如何继续</h1>
          <p>旧验收、运行和证据保持不可变；只有用户确认的路线才能生成后续对象。</p>
        </div>
        <div className="change-intake-header-actions">
          <button type="button" className="icon-button" aria-label="返回验收" title="返回验收" onClick={actions.onBack}>
            <ArrowLeft size={14} aria-hidden="true" />
          </button>
          <strong>{changeIntakeStatusLabel(view.session.status)}</strong>
          {view.session.status === "paused" ? (
            <button type="button" className="icon-button" aria-label="继续变更受理" onClick={actions.onResume}>
              <Play size={14} aria-hidden="true" />
            </button>
          ) : mutable ? (
            <button type="button" className="icon-button" aria-label="暂停变更受理" onClick={actions.onPause}>
              <Pause size={14} aria-hidden="true" />
            </button>
          ) : null}
          {mutable && (
            <button type="button" className="icon-button" aria-label="取消变更受理" onClick={actions.onCancel}>
              <Square size={13} aria-hidden="true" />
            </button>
          )}
        </div>
      </header>

      <ChangeRequestContext session={view.session} />
      {error && <div className="change-inline-error" role="alert"><AlertTriangle size={14} />{error}</div>}
      {pendingAction && (
        <div className="change-inline-pending" role="status">
          <LoaderCircle className="spin" size={14} aria-hidden="true" /> 正在处理，请稍候
        </div>
      )}

      <div className="change-intake-content">
        {!proposal && !view.record && (
          <ChangeClarificationForm
            questions={view.questions}
            disabled={!mutable || pendingAction !== null}
            onAnswer={actions.onAnswer}
            onAnalyze={actions.onAnalyze}
          />
        )}

        {proposal && !view.confirmation && !view.record && (
          <>
            <section className="change-recommendation" aria-label="AI 变更建议">
              <div>
                <span>AI 建议</span>
                <h2>{proposal.summary}</h2>
                <p>{proposal.rationale}</p>
              </div>
            </section>
            <ChangeImpactMatrix impact={proposal.impact} />
            <ChangeRouteSelector
              proposal={proposal}
              selected={selectedRoute ?? proposal.recommended_route}
              onSelect={setSelectedRoute}
            />
            {selectedRoute && !view.confirmation && (
              <ChangeRouteConfirmation
                proposal={proposal}
                selectedRoute={selectedRoute}
                stateRevision={view.session.state_revision}
                disabled={pendingAction !== null || !mutable}
                onConfirm={actions.onConfirmRoute}
              />
            )}
          </>
        )}

        {view.confirmation && !view.record && (
          <section className="change-materialization-state">
            <div>
              <span>路线已确认</span>
              <h2>可以生成确定性的后续对象</h2>
              <p>此操作不会自动确认新合同，也不会启动任何任务运行。</p>
            </div>
            {view.session.status === "materialization_failed" ? (
              <button className="primary-action" type="button" onClick={actions.onRetryMaterialization}>
                <RotateCcw size={14} aria-hidden="true" /> 重试生成
              </button>
            ) : (
              <button
                className="primary-action"
                type="button"
                disabled={pendingAction !== null}
                onClick={actions.onMaterialize}
              >
                {materializationPending
                  ? <><LoaderCircle className="spin" size={14} /> 正在生成</>
                  : "生成变更结果"}
              </button>
            )}
            {view.materialization_intent?.failure_reason && (
              <p className="change-failure-reason">{view.materialization_intent.failure_reason}</p>
            )}
          </section>
        )}

        {view.record && (
          <>
            <ChangeIntakeRecordView record={view.record} current={view.integrity.record_current} />
            <div className="change-record-next-action">
              <button type="button" className="primary-action" onClick={() => actions.onContinue(view)}>
                {continuationLabel(view.record.selected_route)}
              </button>
            </div>
          </>
        )}
      </div>
    </div>
  );
}

function continuationLabel(route: ChangeRoute) {
  if (route === "implementation_correction") return "查看新任务合同";
  if (route === "current_demand_change") return "继续需求发现";
  return "返回需求工作区";
}
