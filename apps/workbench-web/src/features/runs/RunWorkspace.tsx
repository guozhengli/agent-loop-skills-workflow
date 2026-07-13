import { AlertTriangle, LoaderCircle, Play, RotateCcw, Square } from "lucide-react";

import type { LoopContractReview, RunSummary, TaskEvidence } from "../../api/client";
import { ChangeSummaryThread } from "../evidence/ChangeSummaryThread";
import type { RunStreamEvent } from "./runEventStream";
import { RunEventTimeline } from "./RunEventTimeline";
import { RunStageStrip } from "./RunStageStrip";
import type { RunStreamStatus } from "./useRunEventStream";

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
          <span className="thread-kicker">Codex-backed task loop</span>
          <h1>{contract.task_title}</h1>
          <p>{contract.terms.goal}</p>
        </div>
        <div className={`run-status-badge ${integrityIssue ? "integrity-invalid" : run?.status ?? "ready"}`}>
          {integrityIssue ? "Evidence invalid" : statusLabel(run)}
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
              <span>Persisted event stream</span>
              <strong id="run-timeline-title">Execution timeline</strong>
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
              <strong>{readyForAcceptance ? "Ready for acceptance" : integrityIssue ? "Evidence integrity issue" : retained ? "Evidence retained" : "Evidence available"}</strong>
              <span>{run?.stop_reason ?? evidence.completion_integrity.reason ?? "Bound runtime evidence remains inspectable."}</span>
            </div>
            <ChangeSummaryThread evidence={evidence} />
          </>
        )}
      </div>

      <footer className="run-control-bar" role="region" aria-label="Run controls">
        <div>
          <strong>{run ? `Attempt ${run.attempt}` : "Ready to run"}</strong>
          <span>{run ? run.adapter_kind : "Confirmed contract required"}</span>
        </div>
        <div>
          {!run && (
            <button className="run-button" type="button" disabled={starting} onClick={onStart}>
              {starting ? <LoaderCircle size={14} className="spin" /> : <Play size={14} fill="currentColor" />}
              Run task
            </button>
          )}
          {active && (
            <button className="cancel-run-button" type="button" disabled={cancelling} onClick={onCancel}>
              {cancelling ? <LoaderCircle size={14} className="spin" /> : <Square size={13} fill="currentColor" />}
              Cancel run
            </button>
          )}
          {run && !active && run.status !== "passed" && (
            <button className="secondary-button" type="button" disabled>
              <RotateCcw size={14} />
              User decision required
            </button>
          )}
        </div>
      </footer>
    </div>
  );
}

function statusLabel(run: RunSummary | null) {
  if (!run) return "Ready";
  if (run.status === "passed") return "Run passed";
  return run.status.replaceAll("_", " ");
}

function streamLabel(status: RunStreamStatus, run: RunSummary | null) {
  if ((status === "connecting" || status === "reconnecting") && run && !ACTIVE_RUN_STATUSES.has(run.status)) {
    return "Reconnecting to persisted events";
  }
  const labels: Record<RunStreamStatus, string> = {
    idle: "Stream idle",
    connecting: "Connecting",
    open: "Live",
    reconnecting: "Reconnecting",
    closed: "Stream complete",
    error: "Stream error"
  };
  return labels[status];
}
