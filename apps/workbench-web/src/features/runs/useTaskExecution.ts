import { useCallback, useEffect, useRef, useState } from "react";

import {
  cancelRun,
  getRun,
  getTaskEvidence,
  startTaskRun,
  type RunSummary,
  type TaskEvidence,
  WorkbenchApiError
} from "../../api/client";
import { localizedRequestError } from "../../localization/zh-CN";
import { TERMINAL_RUN_EVENTS, type RunStreamEvent } from "./runEventStream";
import { useRunEventStream } from "./useRunEventStream";

export interface TaskExecutionApi {
  startTaskRun: typeof startTaskRun;
  getRun: typeof getRun;
  cancelRun: typeof cancelRun;
  getTaskEvidence: typeof getTaskEvidence;
}

const defaultApi: TaskExecutionApi = {
  startTaskRun,
  getRun,
  cancelRun,
  getTaskEvidence
};

const ACTIVE_RUN_STATUSES = new Set(["queued", "preparing", "running", "verifying", "reviewing"]);
const TERMINAL_REFRESH_DELAYS_MS = [0, 50, 150];
const SNAPSHOT_READ_ATTEMPTS = 3;

interface TaskExecutionSnapshot {
  run: RunSummary | null;
  evidence: TaskEvidence;
}

class StaleTaskExecutionRequest extends Error {}

export function useTaskExecution(taskId: string | null, api: TaskExecutionApi = defaultApi) {
  const [run, setRun] = useState<RunSummary | null>(null);
  const [evidence, setEvidence] = useState<TaskEvidence | null>(null);
  const [loading, setLoading] = useState(Boolean(taskId));
  const [starting, setStarting] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const mountedRef = useRef(true);
  const taskSelectionRef = useRef({ taskId, generation: 0 });
  const refreshSequenceRef = useRef(0);
  const pendingStartRef = useRef<{
    taskId: string;
    generation: number;
    request: Promise<RunSummary>;
  } | null>(null);
  const cancellingRef = useRef(false);
  if (taskSelectionRef.current.taskId !== taskId) {
    taskSelectionRef.current = {
      taskId,
      generation: taskSelectionRef.current.generation + 1
    };
    refreshSequenceRef.current += 1;
  }

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const refresh = useCallback(async () => {
    if (!taskId) {
      setRun(null);
      setEvidence(null);
      return;
    }
    const generation = taskSelectionRef.current.generation;
    const requestSequence = ++refreshSequenceRef.current;
    let snapshot: TaskExecutionSnapshot;
    try {
      snapshot = await loadConsistentSnapshot(taskId, api);
    } catch (reason) {
      if (
        !mountedRef.current ||
        refreshSequenceRef.current !== requestSequence ||
        !isCurrentSelection(taskSelectionRef.current, taskId, generation)
      ) throw new StaleTaskExecutionRequest();
      throw reason;
    }
    if (
      !mountedRef.current ||
      refreshSequenceRef.current !== requestSequence ||
      !isCurrentSelection(taskSelectionRef.current, taskId, generation)
    ) return;
    setRun(snapshot.run);
    setEvidence(snapshot.evidence);
  }, [api, taskId]);

  useEffect(() => {
    let active = true;
    setLoading(Boolean(taskId));
    setError(null);
    setRun(null);
    setEvidence(null);
    cancellingRef.current = false;
    setStarting(pendingStartRef.current?.taskId === taskId);
    setCancelling(false);
    refresh()
      .catch((reason) => active && !isStaleRequest(reason) && setError(errorMessage(reason)))
      .finally(() => active && setLoading(false));
    return () => {
      active = false;
    };
  }, [refresh, taskId]);

  const refreshTerminalSnapshot = useCallback(async () => {
    let lastError: unknown = null;
    const generation = taskSelectionRef.current.generation;
    for (const delayMs of TERMINAL_REFRESH_DELAYS_MS) {
      if (delayMs > 0) await delay(delayMs);
      if (!mountedRef.current || !isCurrentSelection(taskSelectionRef.current, taskId, generation)) return;
      try {
        await refresh();
        return;
      } catch (reason) {
        if (isStaleRequest(reason)) return;
        lastError = reason;
      }
    }
    if (mountedRef.current && isCurrentSelection(taskSelectionRef.current, taskId, generation)) {
      setError(errorMessage(lastError));
    }
  }, [refresh, taskId]);

  const handleStreamEvent = useCallback((event: RunStreamEvent) => {
    if (TERMINAL_RUN_EVENTS.has(event.event)) void refreshTerminalSnapshot();
  }, [refreshTerminalSnapshot]);

  const stream = useRunEventStream(run?.id ?? null, {
    enabled: Boolean(run),
    onEvent: handleStreamEvent
  });

  const start = useCallback(async () => {
    if (!taskId || pendingStartRef.current) return;
    const generation = taskSelectionRef.current.generation;
    const request = api.startTaskRun(taskId);
    pendingStartRef.current = { taskId, generation, request };
    setStarting(true);
    setError(null);
    try {
      const started = await request;
      if (!mountedRef.current || taskSelectionRef.current.taskId !== taskId) return;
      refreshSequenceRef.current += 1;
      setRun(started);
      setEvidence(null);
    } catch (reason) {
      if (mountedRef.current && isCurrentSelection(taskSelectionRef.current, taskId, generation)) {
        setError(errorMessage(reason));
      }
    } finally {
      if (pendingStartRef.current?.request === request) pendingStartRef.current = null;
      if (mountedRef.current && taskSelectionRef.current.taskId === taskId) {
        setStarting(false);
      }
    }
  }, [api, taskId]);

  const cancel = useCallback(async () => {
    if (!run || !ACTIVE_RUN_STATUSES.has(run.status) || cancellingRef.current) return;
    const generation = taskSelectionRef.current.generation;
    cancellingRef.current = true;
    setCancelling(true);
    setError(null);
    try {
      const cancelled = await api.cancelRun(run.id);
      if (!mountedRef.current || !isCurrentSelection(taskSelectionRef.current, taskId, generation)) return;
      refreshSequenceRef.current += 1;
      setRun(cancelled);
      await refresh();
    } catch (reason) {
      if (mountedRef.current && isCurrentSelection(taskSelectionRef.current, taskId, generation)) {
        setError(errorMessage(reason));
      }
    } finally {
      if (mountedRef.current && isCurrentSelection(taskSelectionRef.current, taskId, generation)) {
        cancellingRef.current = false;
        setCancelling(false);
      }
    }
  }, [api, refresh, run, taskId]);

  const updateEvidence = useCallback((nextEvidence: TaskEvidence) => {
    if (!taskId || taskSelectionRef.current.taskId !== taskId || nextEvidence.task.id !== taskId) {
      return;
    }
    setEvidence(nextEvidence);
  }, [taskId]);

  return {
    run,
    evidence,
    events: stream.events,
    streamStatus: stream.status,
    loading,
    starting,
    cancelling,
    error: error ?? stream.error,
    start,
    cancel,
    refresh,
    updateEvidence
  };
}

async function loadConsistentSnapshot(
  taskId: string,
  api: TaskExecutionApi
): Promise<TaskExecutionSnapshot> {
  let snapshot: TaskExecutionSnapshot | null = null;
  for (let attempt = 0; attempt < SNAPSHOT_READ_ATTEMPTS; attempt += 1) {
    const evidence = await api.getTaskEvidence(taskId);
    const run = evidence.run ? await api.getRun(evidence.run.id) : null;
    snapshot = { run, evidence };
    if (snapshotIsConsistent(snapshot)) return snapshot;
  }
  throw new Error("运行状态与证据快照未能收敛，请稍后重试。");
}

function snapshotIsConsistent(snapshot: TaskExecutionSnapshot) {
  if (!snapshot.evidence.run) return snapshot.run === null;
  return snapshot.run?.id === snapshot.evidence.run.id &&
    snapshot.run.status === snapshot.evidence.run.status;
}

function delay(milliseconds: number) {
  return new Promise<void>((resolve) => window.setTimeout(resolve, milliseconds));
}

function isCurrentSelection(
  selection: { taskId: string | null; generation: number },
  taskId: string | null,
  generation: number
) {
  return selection.taskId === taskId && selection.generation === generation;
}

function errorMessage(reason: unknown) {
  if (reason instanceof WorkbenchApiError) return localizedRequestError(reason.status);
  return reason instanceof Error && /[\u3400-\u9fff]/.test(reason.message)
    ? reason.message
    : "任务执行请求失败";
}

function isStaleRequest(reason: unknown) {
  return reason instanceof StaleTaskExecutionRequest;
}
