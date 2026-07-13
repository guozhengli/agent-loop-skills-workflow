import { renderHook, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import {
  buildRunEventStreamUrl,
  RunEventStreamParser,
  type RunStreamMessage
} from "./runEventStream";
import { useRunEventStream } from "./useRunEventStream";

const encoder = new TextEncoder();

function events(messages: RunStreamMessage[]) {
  return messages.filter((message) => message.kind === "event");
}

function streamResponse(body: string) {
  return {
    ok: true,
    body: new ReadableStream<Uint8Array>({
      start(controller) {
        controller.enqueue(encoder.encode(body));
        controller.close();
      }
    })
  };
}

describe("RunEventStreamParser", () => {
  it("decodes partial UTF-8 chunks and multiple events per chunk", () => {
    const parser = new RunEventStreamParser();
    const bytes = encoder.encode(
      'id: 1\nevent: planning_started\ndata: {"summary":"开始"}\n\n' +
        'id: 2\nevent: execution_completed\ndata: {"changed":true}\n\n'
    );
    const split = bytes.findIndex((byte, index) => index > 30 && byte >= 0x80) + 1;

    expect(parser.push(bytes.slice(0, split))).toEqual([]);
    const parsed = parser.push(bytes.slice(split));

    expect(events(parsed)).toEqual([
      {
        kind: "event",
        event: { id: 1, event: "planning_started", data: { summary: "开始" } }
      },
      {
        kind: "event",
        event: { id: 2, event: "execution_completed", data: { changed: true } }
      }
    ]);
    expect(parser.cursor).toBe(2);
  });

  it("ignores heartbeat comments and duplicate sequence ids", () => {
    const parser = new RunEventStreamParser(4);

    const parsed = parser.push(
      encoder.encode(
        ': heartbeat\n\n' +
          'id: 4\nevent: planning_started\ndata: {}\n\n' +
          'id: 5\nevent: execution_started\ndata: {"sequence":1}\n\n' +
          'id: 5\nevent: execution_started\ndata: {"sequence":1}\n\n'
      )
    );

    expect(events(parsed)).toEqual([
      {
        kind: "event",
        event: { id: 5, event: "execution_started", data: { sequence: 1 } }
      }
    ]);
    expect(parser.cursor).toBe(5);
  });

  it("builds a reconnect URL from only the persisted cursor", () => {
    const url = buildRunEventStreamUrl("run /one", 23);

    expect(url).toBe("/api/runs/run%20%2Fone/events/stream?after_seq=23");
    expect(url).not.toContain("token");
  });

  it("turns invalid JSON into a visible fatal stream error", () => {
    const parser = new RunEventStreamParser();

    const parsed = parser.push(
      encoder.encode("id: 1\nevent: planning_started\ndata: not-json\n\n")
    );

    expect(parsed).toEqual([
      {
        kind: "error",
        error: "Run event 1 (planning_started) returned invalid JSON"
      }
    ]);
    expect(parser.closed).toBe(true);
  });

  it("closes after a terminal event and ignores later bytes", () => {
    const parser = new RunEventStreamParser();

    const terminal = parser.push(
      encoder.encode('id: 9\nevent: run_passed\ndata: {"status":"passed"}\n\n')
    );
    const afterTerminal = parser.push(
      encoder.encode('id: 10\nevent: planning_started\ndata: {}\n\n')
    );

    expect(events(terminal)).toEqual([
      {
        kind: "event",
        event: { id: 9, event: "run_passed", data: { status: "passed" } }
      }
    ]);
    expect(parser.closed).toBe(true);
    expect(parser.cursor).toBe(9);
    expect(afterTerminal).toEqual([]);
  });

  it("treats policy violations as terminal and runtime errors as fatal", () => {
    const policyParser = new RunEventStreamParser();
    const policyMessages = policyParser.push(
      encoder.encode('id: 6\nevent: policy_violation\ndata: {"status":"policy_violation"}\n\n')
    );
    const runtimeParser = new RunEventStreamParser();
    const runtimeMessages = runtimeParser.push(
      encoder.encode(
        'event: runtime_error\ndata: {"error":"run event stream storage failure"}\n\n'
      )
    );

    expect(events(policyMessages)).toHaveLength(1);
    expect(policyParser.closed).toBe(true);
    expect(runtimeMessages).toEqual([
      { kind: "error", error: "run event stream storage failure" }
    ]);
    expect(runtimeParser.closed).toBe(true);
  });
});

describe("useRunEventStream", () => {
  it("stops reconnecting after a persisted terminal event", async () => {
    const fetcher = vi
      .fn()
      .mockResolvedValue(
        streamResponse('id: 9\nevent: run_passed\ndata: {"status":"passed"}\n\n')
      );

    const { result } = renderHook(() =>
      useRunEventStream("run_1", { fetcher, reconnectDelayMs: 1 })
    );

    await waitFor(() => expect(result.current.status).toBe("closed"));
    expect(result.current.cursor).toBe(9);
    expect(result.current.events).toHaveLength(1);
    expect(fetcher).toHaveBeenCalledTimes(1);
  });

  it("reconnects from the latest cursor with backoff and deduplicates replayed events", async () => {
    const timeoutSpy = vi.spyOn(window, "setTimeout");
    const fetcher = vi
      .fn()
      .mockResolvedValueOnce(
        streamResponse('id: 3\nevent: planning_started\ndata: {"sequence":1}\n\n')
      )
      .mockResolvedValueOnce(
        streamResponse(
          'id: 3\nevent: planning_started\ndata: {"sequence":1}\n\n' +
            'id: 4\nevent: execution_started\ndata: {"sequence":1}\n\n'
        )
      )
      .mockResolvedValueOnce(
        streamResponse('id: 5\nevent: run_passed\ndata: {"status":"passed"}\n\n')
      );

    const { result } = renderHook(() =>
      useRunEventStream("run_1", { fetcher, reconnectDelayMs: 7 })
    );

    await waitFor(() => expect(result.current.status).toBe("closed"));
    expect(fetcher.mock.calls.map(([url]) => url)).toEqual([
      "/api/runs/run_1/events/stream?after_seq=0",
      "/api/runs/run_1/events/stream?after_seq=3",
      "/api/runs/run_1/events/stream?after_seq=4"
    ]);
    expect(result.current.events.map((event) => event.id)).toEqual([3, 4, 5]);
    expect(result.current.cursor).toBe(5);
    const reconnectDelays = timeoutSpy.mock.calls
      .map(([, delay]) => delay)
      .filter((delay) => delay === 7 || delay === 14);
    expect(reconnectDelays).toEqual([7, 14]);
    timeoutSpy.mockRestore();
  });

  it("surfaces an authentication failure without reconnecting", async () => {
    const fetcher = vi.fn().mockResolvedValue({
      ok: false,
      status: 401,
      json: async () => ({ error: "browser command authentication required" })
    });

    const { result } = renderHook(() =>
      useRunEventStream("run_1", { fetcher, reconnectDelayMs: 1 })
    );

    await waitFor(() => expect(result.current.status).toBe("error"));
    expect(result.current.error).toBe("browser command authentication required");
    expect(fetcher).toHaveBeenCalledTimes(1);
  });

  it("aborts an active stream request when the component unmounts", async () => {
    let requestSignal: AbortSignal | undefined;
    const fetcher = vi.fn((_input: RequestInfo | URL, init?: RequestInit) => {
      requestSignal = init?.signal ?? undefined;
      return new Promise<Response>((_resolve, reject) => {
        requestSignal?.addEventListener("abort", () => {
          reject(new DOMException("Aborted", "AbortError"));
        });
      });
    });
    const { unmount } = renderHook(() => useRunEventStream("run_1", { fetcher }));
    await waitFor(() => expect(fetcher).toHaveBeenCalledTimes(1));

    unmount();

    expect(requestSignal?.aborted).toBe(true);
  });

  it("ignores a late reader result after unmount even when the stream ignores abort", async () => {
    let releaseRead: ((result: ReadableStreamReadResult<Uint8Array>) => void) | undefined;
    const reader = {
      read: vi.fn(
        () =>
          new Promise<ReadableStreamReadResult<Uint8Array>>((resolve) => {
            releaseRead = resolve;
          })
      )
    };
    const fetcher = vi.fn().mockResolvedValue({
      ok: true,
      body: { getReader: () => reader }
    });
    const onEvent = vi.fn();
    const { unmount } = renderHook(() =>
      useRunEventStream("run_1", { fetcher, onEvent })
    );
    await waitFor(() => expect(reader.read).toHaveBeenCalledTimes(1));

    unmount();
    releaseRead?.({
      done: false,
      value: encoder.encode('id: 1\nevent: planning_started\ndata: {}\n\n')
    });
    await Promise.resolve();

    expect(onEvent).not.toHaveBeenCalled();
  });
});
