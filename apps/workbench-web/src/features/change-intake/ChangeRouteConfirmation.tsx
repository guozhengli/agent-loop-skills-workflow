import { useEffect, useMemo, useState } from "react";
import { FileCheck2, LockKeyhole } from "lucide-react";

import type {
  ChangeIntakeProposal,
  ChangeRoute,
  ConfirmChangeIntakeRouteRequest,
  CurrentDeliveryDisposition
} from "../../api/client";
import {
  changeDeliveryDispositionLabel,
  changeRouteLabel
} from "../../localization/statusLabels";

interface Props {
  proposal: ChangeIntakeProposal;
  selectedRoute: ChangeRoute;
  stateRevision: number;
  disabled: boolean;
  onConfirm: (request: ConfirmChangeIntakeRouteRequest) => void;
}

export function ChangeRouteConfirmation({
  proposal,
  selectedRoute,
  stateRevision,
  disabled,
  onConfirm
}: Props) {
  const [overrideReason, setOverrideReason] = useState("");
  const [disposition, setDisposition] = useState<CurrentDeliveryDisposition | null>(null);
  const [reviewed, setReviewed] = useState(false);
  useEffect(() => {
    setOverrideReason("");
    setDisposition(null);
    setReviewed(false);
  }, [selectedRoute]);

  const overrideRequired = selectedRoute !== proposal.recommended_route;
  const dispositionRequired = selectedRoute === "backlog" || selectedRoute === "new_demand";
  const blueprint = selectedBlueprint(proposal, selectedRoute, disposition);
  const canConfirm = reviewed
    && (!overrideRequired || overrideReason.trim().length > 0)
    && (!dispositionRequired || disposition !== null)
    && !disabled;

  return (
    <section className="change-work-section change-confirmation" aria-label="精确变更方案确认">
      <div className="change-section-heading">
        <div>
          <span>用户确认门禁</span>
          <h2>{changeRouteLabel(selectedRoute)}</h2>
        </div>
        <LockKeyhole size={16} aria-hidden="true" />
      </div>

      {overrideRequired && (
        <label className="change-confirm-field">
          <span>选择非推荐路线的原因</span>
          <textarea
            rows={2}
            value={overrideReason}
            onChange={(event) => setOverrideReason(event.target.value)}
          />
        </label>
      )}

      {dispositionRequired && (
        <fieldset className="change-disposition">
          <legend>当前未接受的交付如何处理</legend>
          {(["requires_correction", "close_unaccepted"] as CurrentDeliveryDisposition[]).map((value) => (
            <label key={value}>
              <input
                type="radio"
                name="current-delivery-disposition"
                checked={disposition === value}
                onChange={() => setDisposition(value)}
              />
              <span>
                <strong>{changeDeliveryDispositionLabel(value)}</strong>
                <small>{value === "requires_correction"
                  ? "同时生成替代任务与待确认合同"
                  : "保留未接受历史，不再修正当前交付"}</small>
              </span>
            </label>
          ))}
        </fieldset>
      )}

      <BlueprintSummary blueprint={blueprint} />

      <label className="change-review-check">
        <input
          type="checkbox"
          checked={reviewed}
          onChange={(event) => setReviewed(event.target.checked)}
        />
        <span>我已核对以上精确变更方案</span>
      </label>
      <div className="change-section-actions">
        <button
          className="primary-action"
          type="button"
          disabled={!canConfirm}
          onClick={() => onConfirm({
            proposal_id: proposal.id,
            proposal_hash: proposal.proposal_hash,
            selected_route: selectedRoute,
            override_reason: overrideRequired ? overrideReason.trim() : null,
            current_delivery_disposition: dispositionRequired ? disposition : null,
            expected_revision: stateRevision
          })}
        >
          <FileCheck2 size={14} aria-hidden="true" /> 确认变更路线
        </button>
      </div>
    </section>
  );
}

function BlueprintSummary({ blueprint }: { blueprint: unknown }) {
  const rows = useMemo(() => flattenBlueprint(blueprint), [blueprint]);
  return (
    <div className="change-blueprint-summary">
      <strong>将要生成的精确方案</strong>
      {rows.map(([label, value], index) => (
        <div key={`${index}-${label}-${value}`}>
          <span>{label}</span>
          <p>{value}</p>
        </div>
      ))}
    </div>
  );
}

function selectedBlueprint(
  proposal: ChangeIntakeProposal,
  route: ChangeRoute,
  disposition: CurrentDeliveryDisposition | null
) {
  const routes = proposal.route_blueprints;
  switch (route) {
    case "implementation_correction": return routes.implementation_correction.blueprint;
    case "current_demand_change": return routes.current_demand_change.domain_plan;
    case "backlog":
    case "new_demand": {
      const deferred = routes[route];
      return {
        draft_demand: deferred.draft_demand,
        disposition,
        correction: disposition === "requires_correction"
          ? deferred.requires_correction_blueprint
          : null
      };
    }
  }
}

function flattenBlueprint(value: unknown, prefix = ""): Array<[string, string]> {
  if (value === null || value === undefined) return [[prefix || "方案", "无"]];
  if (typeof value === "string" || typeof value === "number" || typeof value === "boolean") {
    return [[humanize(prefix), String(value)]];
  }
  if (Array.isArray(value)) return [[humanize(prefix), value.join("；")]];
  return Object.entries(value as Record<string, unknown>).flatMap(([key, nested]) =>
    flattenBlueprint(nested, prefix ? `${prefix}.${key}` : key)
  );
}

function humanize(value: string) {
  const last = value.split(".").at(-1) ?? value;
  const labels: Record<string, string> = {
    title: "标题",
    body: "内容",
    goal: "目标",
    acceptance_criteria: "验收标准",
    verification_commands: "验证命令",
    allowed_actions: "允许操作",
    forbidden_actions: "禁止操作",
    human_decision_points: "用户决策点",
    mode: "处理方式",
    source_status: "原状态",
    inherit_reason: "继承原因",
    draft_delta: "重新讨论内容",
    raw_text: "需求原文",
    disposition: "当前交付处置"
  };
  return labels[last] ?? last.replaceAll("_", " ");
}
