import { Bot, CheckCircle2, ChevronDown, ChevronRight, CircleDot, ShieldCheck } from "lucide-react";
import { useState } from "react";

import type { RunStreamEvent } from "./runEventStream";

const EVENT_LABELS: Record<string, string> = {
  run_prepared: "Run prepared",
  planning_started: "Planning started",
  planning_completed: "Planning completed",
  guard_authorized: "Task Guard authorized",
  guard_blocked: "Task Guard blocked",
  execution_started: "Execution started",
  execution_completed: "Execution completed",
  verification_started: "Verification started",
  verification_completed: "Verification completed",
  review_started: "Independent review started",
  review_completed: "Independent review completed",
  iteration_disposition: "Iteration disposition recorded",
  iteration_persisted: "Iteration evidence persisted",
  run_passed: "Run passed",
  run_failed: "Run failed",
  run_blocked: "Run blocked",
  run_cancelled: "Run cancelled",
  policy_violation: "Policy violation"
};

interface Props {
  events: RunStreamEvent[];
}

export function RunEventTimeline({ events }: Props) {
  if (events.length === 0) {
    return <p className="run-timeline-empty">Persisted events will appear here.</p>;
  }
  return (
    <ol className="run-event-timeline" aria-label="Run event timeline">
      {events.map((event, index) => (
        <RunEventRow key={event.id ?? `${event.event}-${index}`} event={event} />
      ))}
    </ol>
  );
}

function RunEventRow({ event }: { event: RunStreamEvent }) {
  const [expanded, setExpanded] = useState(false);
  const role = eventRole(event.event);
  const expandable = role !== "system";
  const label = EVENT_LABELS[event.event] ?? humanize(event.event);
  const sequence = event.id === null ? "live" : String(event.id).padStart(3, "0");
  return (
    <li className={`run-event-row ${role}`}>
      <span className="run-event-sequence">{sequence}</span>
      <span className="run-event-marker" aria-hidden="true">
        {role === "maker" ? (
          <Bot size={13} />
        ) : role === "checker" ? (
          <ShieldCheck size={13} />
        ) : terminalEvent(event.event) ? (
          <CheckCircle2 size={13} />
        ) : (
          <CircleDot size={12} />
        )}
      </span>
      <div className="run-event-content">
        <div className="run-event-heading">
          <strong>{role === "maker" ? "Maker event" : role === "checker" ? "Checker event" : label}</strong>
          {role !== "system" && <span>{role}</span>}
        </div>
        {role === "system" && <p>{eventSummary(event.data)}</p>}
        {expanded && <pre><code>{JSON.stringify(event.data, null, 2)}</code></pre>}
      </div>
      {expandable && (
        <button
          className="run-event-expand"
          type="button"
          title={`${expanded ? "Collapse" : "Expand"} ${role} event`}
          aria-label={`${expanded ? "Collapse" : "Expand"} ${role === "maker" ? "Maker" : "Checker"} event ${event.id ?? "live"}`}
          aria-expanded={expanded}
          onClick={() => setExpanded((current) => !current)}
        >
          {expanded ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
        </button>
      )}
    </li>
  );
}

function eventRole(event: string) {
  if (event === "codex_jsonl" || event === "codex_stderr") return "maker";
  if (event === "checker_jsonl" || event === "checker_stderr") return "checker";
  return "system";
}

function terminalEvent(event: string) {
  return ["run_passed", "run_failed", "run_blocked", "run_cancelled", "policy_violation"].includes(event);
}

function humanize(value: string) {
  const label = value.replaceAll("_", " ");
  return label.charAt(0).toUpperCase() + label.slice(1);
}

function eventSummary(data: unknown) {
  if (!data || typeof data !== "object") return "Persisted runtime event";
  const payload = data as Record<string, unknown>;
  for (const key of ["reason", "summary", "status", "disposition"]) {
    if (typeof payload[key] === "string" && payload[key]) return payload[key] as string;
  }
  if (typeof payload.sequence === "number") return `Iteration ${payload.sequence}`;
  return "Persisted runtime event";
}
