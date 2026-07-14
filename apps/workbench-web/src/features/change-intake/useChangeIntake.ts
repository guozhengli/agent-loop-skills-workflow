import { useCallback, useEffect, useRef, useState } from "react";

import type {
  ChangeIntakeClarificationField,
  ChangeIntakeWorkbenchView,
  ConfirmChangeIntakeRouteRequest,
  DemandRequestSelection,
  WorkbenchApiError
} from "../../api/client";
import { isCurrentDemandRequest } from "../../api/client";

export interface ChangeIntakeApi {
  getChangeIntake: (intakeId: string) => Promise<ChangeIntakeWorkbenchView>;
  recordChangeIntakeInteraction: (
    intakeId: string,
    field: ChangeIntakeClarificationField,
    answer: string
  ) => Promise<ChangeIntakeWorkbenchView>;
  analyzeChangeIntake: (intakeId: string) => Promise<ChangeIntakeWorkbenchView>;
  confirmChangeIntakeRoute: (
    intakeId: string,
    request: ConfirmChangeIntakeRouteRequest
  ) => Promise<ChangeIntakeWorkbenchView>;
  materializeChangeIntake: (intakeId: string) => Promise<ChangeIntakeWorkbenchView>;
  retryChangeIntakeMaterialization: (intakeId: string) => Promise<ChangeIntakeWorkbenchView>;
  pauseChangeIntake: (intakeId: string, revision: number) => Promise<ChangeIntakeWorkbenchView>;
  resumeChangeIntake: (intakeId: string, revision: number) => Promise<ChangeIntakeWorkbenchView>;
  cancelChangeIntake: (intakeId: string, revision: number) => Promise<ChangeIntakeWorkbenchView>;
}

export function useChangeIntake(
  demandId: string | null,
  intakeId: string | null,
  api: ChangeIntakeApi
) {
  const [view, setView] = useState<ChangeIntakeWorkbenchView | null>(null);
  const [pendingAction, setPendingAction] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const selection = useRef<DemandRequestSelection>({ demandId, generation: 0 });
  const selectionKey = useRef(`${demandId ?? ""}:${intakeId ?? ""}`);
  const viewRef = useRef<ChangeIntakeWorkbenchView | null>(null);
  const nextSelectionKey = `${demandId ?? ""}:${intakeId ?? ""}`;
  if (selectionKey.current !== nextSelectionKey) {
    selectionKey.current = nextSelectionKey;
    selection.current = { demandId, generation: selection.current.generation + 1 };
  }
  useEffect(() => { viewRef.current = view; }, [view]);
  useEffect(() => {
    setView(null);
    setPendingAction(null);
    setError(null);
    if (!demandId || !intakeId) return;
    const requested = { ...selection.current };
    api.getChangeIntake(intakeId)
      .then((next) => {
        if (isCurrentDemandRequest(requested, selection.current)) setView(next);
      })
      .catch((cause) => {
        if (isCurrentDemandRequest(requested, selection.current)) setError(errorMessage(cause));
      });
  }, [api, demandId, intakeId]);

  const command = useCallback(async (
    name: string,
    run: (current: ChangeIntakeWorkbenchView) => Promise<ChangeIntakeWorkbenchView>
  ) => {
    const current = viewRef.current;
    if (!current) return;
    const requested = { ...selection.current };
    setPendingAction(name);
    setError(null);
    try {
      const next = await run(current);
      if (isCurrentDemandRequest(requested, selection.current)) setView(next);
    } catch (cause) {
      if (isCurrentDemandRequest(requested, selection.current)) setError(errorMessage(cause));
    } finally {
      if (isCurrentDemandRequest(requested, selection.current)) setPendingAction(null);
    }
  }, []);

  return {
    view,
    pendingAction,
    error,
    actions: {
      onAnswer: (field: ChangeIntakeClarificationField, answer: string) => command(
        "answer",
        (current) => api.recordChangeIntakeInteraction(current.session.id, field, answer)
      ),
      onAnalyze: () => command("analyze", (current) => api.analyzeChangeIntake(current.session.id)),
      onConfirmRoute: (request: ConfirmChangeIntakeRouteRequest) => command(
        "confirm",
        (current) => api.confirmChangeIntakeRoute(current.session.id, request)
      ),
      onMaterialize: () => command(
        "materialize",
        (current) => api.materializeChangeIntake(current.session.id)
      ),
      onRetryMaterialization: () => command(
        "retry",
        (current) => api.retryChangeIntakeMaterialization(current.session.id)
      ),
      onPause: () => command(
        "pause",
        (current) => api.pauseChangeIntake(current.session.id, current.session.state_revision)
      ),
      onResume: () => command(
        "resume",
        (current) => api.resumeChangeIntake(current.session.id, current.session.state_revision)
      ),
      onCancel: () => command(
        "cancel",
        (current) => api.cancelChangeIntake(current.session.id, current.session.state_revision)
      )
    }
  };
}

function errorMessage(cause: unknown) {
  const error = cause as WorkbenchApiError;
  return error?.message && /[\u3400-\u9fff]/.test(error.message)
    ? error.message
    : "变更受理请求失败";
}
