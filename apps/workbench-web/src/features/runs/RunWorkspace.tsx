import { AlertTriangle, LoaderCircle, Play, RotateCcw, Square } from "lucide-react";

import type { LoopContractReview, RunSummary, TaskEvidence } from "../../api/client";
import { ChangeSummaryThread } from "../evidence/ChangeSummaryThread";
import type { RunStreamEvent } from "./runEventStream";
import { RunEventTimeline } from "./RunEventTimeline";
import { RunStageStrip } from "./RunStageStrip";
import type { RunStreamStatus } from "./useRunEventStream";
import { runStatusLabel } from "../../localization/statusLabels";

interface Props {
  contract: LoopContractReview;
  run: RunSummary | null;
  evidence: TaskEvidence | null;
  events: RunStreamEvent[];
  streamStatus: RunStreamStatus;
  starting: boolean;
  cancelling: boolean;
  error: string | null;
  onStart: () => void;
  onCancel: () => void;
}

const ACTIVE_RUN_STATUSES = new Set(["queued", "preparing", "running", "verifying", "reviewing"]);

export function RunWorkspace({
  contract,
  run,
  evidence,
  events,
  streamStatus,
  starting,
  cancelling,
  error,
  onStart,
  onCancel
}: Props) {
  const active = Boolean(run && ACTIVE_RUN_STATUSES.has(run.status));
  const passed = run?.status === "passed";
  const readyForAcceptance = Boolean(passed && evidence?.completion_integrity.status === "valid");
  const integrityIssue = Boolean(passed && evidence && !readyForAcceptance);
  const retained = Boolean(run && ["blocked", "failed", "cancelled", "policy_violation"].includes(run.status));
  return (
    <div className="run-workspace">
      <RunStageStrip run={run} evidence={evidence} events={events} />
      <header className="run-workspace-header">
        <div>
          <span className="thread-kicker">Codex 驱动的任务循环</span>
          <h1>{contract.task_title}</h1>
          <p>{contract.terms.goal}</p>
        </div>
        <div className={`run-status-badge ${integrityIssue ? "integrity-invalid" : run?.status ?? "ready"}`}>
          {integrityIssue ? "证据完整性异常" : statusLabel(run)}
        </div>
      </header>

      {error && (
        <div className="run-inline-error" role="alert">
          <AlertTriangle size={15} aria-hidden="true" />
          {error}
        </div>
      )}

      <div className="run-workspace-scroll">
        <section className="run-timeline-panel" aria-labelledby="run-timeline-title">
          <div className="run-panel-heading">
            <div>
              <span>持久化事件流</span>
              <strong id="run-timeline-title">执行时间线</strong>
            </div>
            <span className={`stream-state ${streamStatus}`}>
              {streamLabel(streamStatus, run)}
            </span>
          </div>
          <RunEventTimeline events={events} />
        </section>

        {evidence && (
          <>
            <div className={`run-outcome ${readyForAcceptance ? "passed" : integrityIssue ? "integrity-invalid" : retained ? "retained" : "available"}`}>
              <strong>{readyForAcceptance ? "可以验收" : integrityIssue ? "证据完整性异常" : retained ? "证据已保留" : "证据可查看"}</strong>
              <span>{run?.stop_reason ?? evidence.completion_integrity.reason ?? "与本次运行绑定的证据仍可检查。"}</span>
            </div>
            <ChangeSummaryThread evidence={evidence} />
          </>
        )}
      </div>

      <footer className="run-control-bar" role="region" aria-label="运行控制">
        <div>
          <strong>{run ? `第 ${run.attempt} 次尝试` : "可以运行"}</strong>
          <span>{run ? run.adapter_kind : "需要已确认的合同"}</span>
        </div>
        <div>
          {!run && (
            <button className="run-button" type="button" disabled={starting} onClick={onStart}>
              {starting ? <LoaderCircle size={14} className="spin" /> : <Play size={14} fill="currentColor" />}
              运行任务
            </button>
          )}
          {active && (
            <button className="cancel-run-button" type="button" disabled={cancelling} onClick={onCancel}>
              {cancelling ? <LoaderCircle size={14} className="spin" /> : <Square size={13} fill="currentColor" />}
              取消运行
            </button>
          )}
          {run && !active && run.status !== "passed" && (
            <button className="secondary-button" type="button" disabled>
              <RotateCcw size={14} />
              需要用户决策
            </button>
          )}
        </div>
      </footer>
    </div>
  );
}

function statusLabel(run: RunSummary | null) {
  if (!run) return "就绪";
  return runStatusLabel(run.status);
}

function streamLabel(status: RunStreamStatus, run: RunSummary | null) {
  if ((status === "connecting" || status === "reconnecting") && run && !ACTIVE_RUN_STATUSES.has(run.status)) {
    return "正在重新连接持久化事件";
  }
  const labels: Record<RunStreamStatus, string> = {
    idle: "事件流空闲",
    connecting: "连接中",
    open: "实时",
    reconnecting: "重新连接中",
    closed: "事件流已完成",
    error: "事件流异常"
  };
  return labels[status];
}
