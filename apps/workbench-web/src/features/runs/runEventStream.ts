export { buildRunEventStreamUrl } from "../../api/client";

export const TERMINAL_RUN_EVENTS = new Set([
  "run_passed",
  "run_failed",
  "run_blocked",
  "run_cancelled",
  "policy_violation"
]);

export interface RunStreamEvent {
  id: number | null;
  event: string;
  data: unknown;
}

export type RunStreamMessage =
  | { kind: "event"; event: RunStreamEvent }
  | { kind: "error"; error: string };

export class RunEventStreamParser {
  readonly #decoder = new TextDecoder();
  #buffer = "";
  #cursor: number;
  #closed = false;

  constructor(initialCursor = 0) {
    this.#cursor = Math.max(0, initialCursor);
  }

  get cursor() {
    return this.#cursor;
  }

  get closed() {
    return this.#closed;
  }

  push(chunk: Uint8Array): RunStreamMessage[] {
    if (this.#closed) {
      return [];
    }
    this.#buffer += this.#decoder.decode(chunk, { stream: true });
    return this.#drain(false);
  }

  finish(): RunStreamMessage[] {
    if (this.#closed) {
      return [];
    }
    this.#buffer += this.#decoder.decode();
    return this.#drain(true);
  }

  #drain(flush: boolean): RunStreamMessage[] {
    this.#buffer = this.#buffer.replace(/\r\n/g, "\n");
    const messages: RunStreamMessage[] = [];
    let boundary = this.#buffer.indexOf("\n\n");
    while (boundary >= 0 && !this.#closed) {
      const frame = this.#buffer.slice(0, boundary);
      this.#buffer = this.#buffer.slice(boundary + 2);
      messages.push(...this.#parseFrame(frame));
      boundary = this.#buffer.indexOf("\n\n");
    }
    if (flush && this.#buffer.trim() && !this.#closed) {
      messages.push(...this.#parseFrame(this.#buffer));
      this.#buffer = "";
    }
    return messages;
  }

  #parseFrame(frame: string): RunStreamMessage[] {
    if (!frame || frame.split("\n").every((line) => !line || line.startsWith(":"))) {
      return [];
    }

    let id: number | null = null;
    let event = "message";
    const data: string[] = [];
    for (const line of frame.split("\n")) {
      if (!line || line.startsWith(":")) {
        continue;
      }
      const separator = line.indexOf(":");
      const field = separator >= 0 ? line.slice(0, separator) : line;
      const rawValue = separator >= 0 ? line.slice(separator + 1) : "";
      const value = rawValue.startsWith(" ") ? rawValue.slice(1) : rawValue;
      if (field === "id") {
        const parsed = Number.parseInt(value, 10);
        if (Number.isSafeInteger(parsed) && parsed >= 0) {
          id = parsed;
        }
      } else if (field === "event") {
        event = value;
      } else if (field === "data") {
        data.push(value);
      }
    }

    if (id !== null && id <= this.#cursor) {
      return [];
    }

    let payload: unknown;
    try {
      payload = JSON.parse(data.join("\n"));
    } catch {
      this.#closed = true;
      return [
        {
          kind: "error",
          error: `Run event ${id ?? "without id"} (${event}) returned invalid JSON`
        }
      ];
    }

    if (event === "runtime_error") {
      this.#closed = true;
      const error =
        typeof payload === "object" &&
        payload !== null &&
        "error" in payload &&
        typeof payload.error === "string"
          ? payload.error
          : "Run event stream failed";
      return [{ kind: "error", error }];
    }

    if (id !== null) {
      this.#cursor = id;
    }
    const message: RunStreamMessage = {
      kind: "event",
      event: { id, event, data: payload }
    };
    if (TERMINAL_RUN_EVENTS.has(event)) {
      this.#closed = true;
      this.#buffer = "";
    }
    return [message];
  }
}
