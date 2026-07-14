import { Check, CircleSlash2, Sparkles } from "lucide-react";

import type { ChangeIntakeProposal, ChangeRoute } from "../../api/client";
import { changeRouteLabel } from "../../localization/statusLabels";

const routes: ChangeRoute[] = [
  "implementation_correction",
  "current_demand_change",
  "backlog",
  "new_demand"
];

interface Props {
  proposal: ChangeIntakeProposal;
  selected: ChangeRoute;
  onSelect: (route: ChangeRoute) => void;
}

export function ChangeRouteSelector({ proposal, selected, onSelect }: Props) {
  return (
    <section className="change-work-section" aria-labelledby="change-route-title">
      <div className="change-section-heading">
        <div>
          <span>AI 只负责建议</span>
          <h2 id="change-route-title">由你确认最终路线</h2>
        </div>
      </div>
      <div className="change-route-list">
        {routes.map((route) => {
          const blueprint = proposal.route_blueprints[route];
          const recommended = proposal.recommended_route === route;
          return (
            <div className="change-route-option" key={route}>
              <button
                type="button"
                className={selected === route ? "selected" : ""}
                disabled={!blueprint.available}
                onClick={() => onSelect(route)}
                aria-label={`${changeRouteLabel(route)}${recommended ? "，AI 推荐" : ""}`}
              >
                <span className="change-route-icon">
                  {!blueprint.available
                    ? <CircleSlash2 size={15} aria-hidden="true" />
                    : selected === route
                      ? <Check size={15} aria-hidden="true" />
                      : <span />}
                </span>
                <span>
                  <strong>{changeRouteLabel(route)}</strong>
                  <small>{routeDescription(route)}</small>
                </span>
                {recommended && <em><Sparkles size={12} aria-hidden="true" />AI 推荐</em>}
              </button>
              {!blueprint.available && blueprint.unavailable_reason && (
                <p>{blueprint.unavailable_reason}</p>
              )}
            </div>
          );
        })}
      </div>
    </section>
  );
}

function routeDescription(route: ChangeRoute) {
  switch (route) {
    case "implementation_correction": return "需求与边界不变，生成替代任务和新合同";
    case "current_demand_change": return "重新进入需求发现，并从当前事实源继续";
    case "backlog": return "保留当前历史，创建关联的后续待办";
    case "new_demand": return "把变化拆成独立需求，后续单独发现";
  }
}
