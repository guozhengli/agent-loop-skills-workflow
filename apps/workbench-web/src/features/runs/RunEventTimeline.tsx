import { Bot, CheckCircle2, ChevronDown, ChevronRight, CircleDot, ShieldCheck } from "lucide-react";
import { useState } from "react";

import type { RunStreamEvent } from "./runEventStream";
import { evidenceTextLabel, machineStatusLabel } from "../../localization/evidenceLabels";

const EVENT_LABELS: Record<string, string> = {
  run_prepared: "运行已准备",
  planning_started: "开始规划",
  planning_completed: "规划完成",
  guard_authorized: "任务守卫已授权",
  guard_blocked: "任务守卫已阻止",
  execution_started: "开始执行",
  execution_completed: "执行完成",
  verification_started: "开始验证",
  verification_completed: "验证完成",
  review_started: "开始独立审查",
  review_completed: "独立审查完成",
  iteration_disposition: "已记录迭代处置",
  iteration_prepared: "本次迭代已准备",
  iteration_persisted: "迭代证据已持久化",
  run_passed: "运行已通过",
  run_failed: "运行失败",
  run_blocked: "运行已阻塞",
  run_cancelled: "运行已取消",
  policy_violation: "策略违规"
};

interface Props {
  events: RunStreamEvent[];
}

export function RunEventTimeline({ events }: Props) {
  if (events.length === 0) {
    return <p className="run-timeline-empty">持久化事件会显示在这里。</p>;
  }
  return (
    <ol className="run-event-timeline" aria-label="运行事件时间线">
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
  const sequence = event.id === null ? "实时" : String(event.id).padStart(3, "0");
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
          <strong>{role === "maker" ? "实现 Agent 事件" : role === "checker" ? "审查 Agent 事件" : label}</strong>
          {role !== "system" && <span>{role === "maker" ? "实现" : "审查"}</span>}
        </div>
        {role === "system" && <p>{eventSummary(event.data)}</p>}
        {expanded && <pre><code>{JSON.stringify(event.data, null, 2)}</code></pre>}
      </div>
      {expandable && (
        <button
          className="run-event-expand"
          type="button"
          title={`${expanded ? "收起" : "展开"}${role === "maker" ? "实现" : "审查"}事件`}
          aria-label={`${expanded ? "收起" : "展开"}${role === "maker" ? "实现" : "审查"}事件 ${event.id ?? "实时"}`}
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
  return `运行事件（${value}）`;
}

function eventSummary(data: unknown) {
  if (!data || typeof data !== "object") return "已持久化的运行事件";
  const payload = data as Record<string, unknown>;
  for (const key of ["reason", "summary"]) {
    if (typeof payload[key] === "string" && payload[key]) return evidenceTextLabel(payload[key] as string);
  }
  for (const key of ["status", "disposition"]) {
    if (typeof payload[key] === "string" && payload[key]) return machineStatusLabel(payload[key] as string);
  }
  if (typeof payload.sequence === "number") return `第 ${payload.sequence} 次迭代`;
  return "已持久化的运行事件";
}
