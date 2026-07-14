import { useEffect, useRef, useState } from "react";

import {
  fetchRunEventStream,
  WorkbenchApiError,
  type FetchLike
} from "../../api/client";
import { localizedRequestError } from "../../localization/zh-CN";
import {
  RunEventStreamParser,
  TERMINAL_RUN_EVENTS,
  type RunStreamEvent
} from "./runEventStream";

export type RunStreamStatus = "idle" | "connecting" | "open" | "reconnecting" | "closed" | "error";

export interface UseRunEventStreamOptions {
  enabled?: boolean;
  initialCursor?: number;
  reconnectDelayMs?: number;
  fetcher?: FetchLike;
  onEvent?: (event: RunStreamEvent) => void;
}

export interface RunEventStreamState {
  events: RunStreamEvent[];
  cursor: number;
  status: RunStreamStatus;
  error: string | null;
}

function abortError(error: unknown) {
  return error instanceof DOMException && error.name === "AbortError";
}

function wait(delay: number, signal: AbortSignal) {
  return new Promise<void>((resolve, reject) => {
    const timeout = window.setTimeout(resolve, delay);
    signal.addEventListener(
      "abort",
      () => {
        window.clearTimeout(timeout);
        reject(new DOMException("Aborted", "AbortError"));
      },
      { once: true }
    );
  });
}

export function useRunEventStream(
  runId: string | null,
  options: UseRunEventStreamOptions = {}
): RunEventStreamState {
  const {
    enabled = true,
    initialCursor = 0,
    reconnectDelayMs = 250,
    fetcher,
    onEvent
  } = options;
  const eventCallback = useRef(onEvent);
  eventCallback.current = onEvent;
  const [state, setState] = useState<RunEventStreamState>({
    events: [],
    cursor: Math.max(0, initialCursor),
    status: "idle",
    error: null
  });

  useEffect(() => {
    if (!runId || !enabled) {
      setState({
        events: [],
        cursor: Math.max(0, initialCursor),
        status: "idle",
        error: null
      });
      return;
    }

    const controller = new AbortController();
    let active = true;
    let cursor = Math.max(0, initialCursor);

    const connect = async () => {
      let attempt = 0;
      while (active && !controller.signal.aborted) {
        setState((current) => ({
          ...current,
          status: attempt === 0 ? "connecting" : "reconnecting",
          error: null
        }));
        try {
          const response = await fetchRunEventStream(
            runId,
            cursor,
            controller.signal,
            fetcher
          );
          if (!active || controller.signal.aborted) {
            return;
          }
          if (!response.body) {
            throw new Error("运行事件流没有可读取的响应内容");
          }
          setState((current) => ({ ...current, status: "open", error: null }));
          const reader = response.body.getReader();
          const parser = new RunEventStreamParser(cursor);
          let terminal = false;
          while (active && !controller.signal.aborted) {
            const result = await reader.read();
            if (!active || controller.signal.aborted) {
              return;
            }
            const messages = result.done ? parser.finish() : parser.push(result.value);
            for (const message of messages) {
              if (message.kind === "error") {
                setState((current) => ({
                  ...current,
                  status: "error",
                  error: message.error
                }));
                return;
              }
              const streamEvent = message.event;
              cursor = parser.cursor;
              setState((current) => {
                const duplicate =
                  streamEvent.id !== null &&
                  current.events.some((event) => event.id === streamEvent.id);
                return {
                  ...current,
                  events: duplicate ? current.events : [...current.events, streamEvent],
                  cursor
                };
              });
              eventCallback.current?.(streamEvent);
              terminal ||= TERMINAL_RUN_EVENTS.has(streamEvent.event);
            }
            if (terminal || parser.closed) {
              setState((current) => ({ ...current, status: "closed", cursor }));
              return;
            }
            if (result.done) {
              break;
            }
          }
          attempt += 1;
        } catch (error) {
          if (!active || abortError(error)) {
            return;
          }
          const message = error instanceof WorkbenchApiError
            ? localizedRequestError(error.status)
            : "运行事件流连接失败";
          if (error instanceof WorkbenchApiError && [401, 403, 404].includes(error.status)) {
            setState((current) => ({ ...current, status: "error", error: message }));
            return;
          }
          setState((current) => ({ ...current, status: "reconnecting", error: message }));
          attempt += 1;
        }

        const delay = Math.min(reconnectDelayMs * 2 ** Math.max(0, attempt - 1), 4000);
        try {
          await wait(delay, controller.signal);
        } catch (error) {
          if (!abortError(error)) {
            throw error;
          }
        }
      }
    };

    setState({
      events: [],
      cursor,
      status: "connecting",
      error: null
    });
    void connect();
    return () => {
      active = false;
      controller.abort();
    };
  }, [enabled, fetcher, initialCursor, reconnectDelayMs, runId]);

  return state;
}
