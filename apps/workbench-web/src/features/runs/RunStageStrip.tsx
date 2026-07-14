import { Check, Circle, LoaderCircle } from "lucide-react";

import type { RunSummary, TaskEvidence } from "../../api/client";
import type { RunStreamEvent } from "./runEventStream";

const STAGES = [
  { label: "规划", started: "planning_started", completed: "planning_completed" },
  { label: "执行", started: "execution_started", completed: "execution_completed" },
  { label: "验证", started: "verification_started", completed: "verification_completed" },
  { label: "审查", started: "review_started", completed: "review_completed" },
  { label: "证据", started: "iteration_persisted", completed: "run_passed" }
] as const;

type StageState = "pending" | "current" | "complete";

interface Props {
  run: RunSummary | null;
  evidence: TaskEvidence | null;
  events: RunStreamEvent[];
}

export function RunStageStrip({ run, evidence, events }: Props) {
  const progress = stageProgress(run, evidence, events);
  return (
    <ol className="run-stage-strip" aria-label="运行阶段">
      {STAGES.map((stage, index) => {
        const state = stageState(index, progress);
        return (
          <li
            key={stage.label}
            className={`run-stage ${state}`}
            data-state={state}
            aria-label={`${stage.label} ${stageStateLabel(state)}`}
          >
            <span className="run-stage-icon" aria-hidden="true">
              {state === "complete" ? (
                <Check size={12} />
              ) : state === "current" ? (
                <LoaderCircle size={12} className="spin" />
              ) : (
                <Circle size={11} />
              )}
            </span>
            <span data-stage-label>{stage.label}</span>
          </li>
        );
      })}
    </ol>
  );
}

function stageStateLabel(state: StageState) {
  return state === "complete" ? "已完成" : state === "current" ? "进行中" : "待开始";
}

interface StageProgress {
  completedThrough: number;
  current: number | null;
}

function stageState(index: number, progress: StageProgress): StageState {
  if (index <= progress.completedThrough) return "complete";
  if (index === progress.current) return "current";
  return "pending";
}

function stageProgress(
  run: RunSummary | null,
  evidence: TaskEvidence | null,
  events: RunStreamEvent[]
): StageProgress {
  if (evidence?.completion_integrity.status === "valid") {
    return { completedThrough: STAGES.length - 1, current: null };
  }
  if (run?.status === "passed") {
    return { completedThrough: STAGES.length - 2, current: null };
  }

  const iterationEvents = latestIterationEvents(events);
  const eventProgress = progressFromEvents(iterationEvents);
  if (eventProgress) return terminalizeProgress(eventProgress, run);

  const persistedProgress = progressFromStage(run?.stage);
  if (run && ACTIVE_RUN_STATUSES.has(run.status) && hasKnownStage(run.stage)) {
    return persistedProgress;
  }

  if (run && !ACTIVE_RUN_STATUSES.has(run.status) && !hasKnownStage(run.stage)) {
    return { completedThrough: -1, current: null };
  }

  const evidenceProgress = progressFromEvidence(evidence);
  if (evidenceProgress) return terminalizeProgress(evidenceProgress, run);

  return terminalizeProgress(persistedProgress, run);
}

function latestIterationEvents(events: RunStreamEvent[]) {
  const sequences = events.map(eventSequence).filter((value): value is number => value !== null);
  if (sequences.length === 0) return events;
  const latestSequence = Math.max(...sequences);
  return events.filter((event) => {
    const sequence = eventSequence(event);
    return sequence === null || sequence === latestSequence;
  });
}

function eventSequence(event: RunStreamEvent) {
  if (!event.data || typeof event.data !== "object") return null;
  const sequence = (event.data as Record<string, unknown>).sequence;
  return typeof sequence === "number" ? sequence : null;
}

function progressFromEvents(events: RunStreamEvent[]): StageProgress | null {
  const eventNames = new Set(events.map((event) => event.event));
  let completedThrough = -1;
  let current: number | null = null;
  STAGES.forEach((stage, index) => {
    if (eventNames.has(stage.completed)) completedThrough = Math.max(completedThrough, index);
    if (eventNames.has(stage.started)) current = index;
  });
  if (eventNames.has("iteration_persisted")) completedThrough = STAGES.length - 1;
  if (current !== null && current <= completedThrough) current = null;
  return completedThrough >= 0 || current !== null ? { completedThrough, current } : null;
}

function progressFromEvidence(evidence: TaskEvidence | null): StageProgress | null {
  const iteration = evidence?.iterations.at(-1);
  if (!iteration) return null;
  if (iteration.disposition !== null) return { completedThrough: 4, current: null };
  if (iteration.reviewer !== null) return { completedThrough: 3, current: 4 };
  if (iteration.verification !== null) return { completedThrough: 2, current: 3 };
  if (iteration.result !== null) return { completedThrough: 1, current: 2 };
  return { completedThrough: 0, current: 1 };
}

function progressFromStage(stage: string | undefined): StageProgress {
  if (!stage) return { completedThrough: -1, current: null };
  const index = STAGES.findIndex((candidate) => candidate.started === stage || candidate.completed === stage);
  if (index < 0) return { completedThrough: -1, current: null };
  const completed = STAGES[index].completed === stage;
  return { completedThrough: completed ? index : index - 1, current: completed ? null : index };
}

function hasKnownStage(stage: string | undefined) {
  return STAGES.some((candidate) => candidate.started === stage || candidate.completed === stage);
}

function terminalizeProgress(progress: StageProgress, run: RunSummary | null): StageProgress {
  if (!run || ACTIVE_RUN_STATUSES.has(run.status)) return progress;
  return { completedThrough: progress.completedThrough, current: null };
}

const ACTIVE_RUN_STATUSES = new Set(["queued", "preparing", "running", "verifying", "reviewing"]);
