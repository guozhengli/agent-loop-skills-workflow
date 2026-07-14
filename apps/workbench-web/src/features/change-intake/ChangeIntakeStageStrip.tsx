import { Check } from "lucide-react";

import type { ChangeIntakeStage } from "../../api/client";
import { changeIntakeStageLabel } from "../../localization/statusLabels";

const stages: ChangeIntakeStage[] = [
  "load_context",
  "clarify_intent",
  "assess_impact",
  "recommend_route",
  "user_confirmation",
  "materialize",
  "finalize_record"
];

export function ChangeIntakeStageStrip({ current }: { current: ChangeIntakeStage }) {
  const currentIndex = stages.indexOf(current);
  return (
    <nav className="change-intake-stage-strip" aria-label="变更受理阶段">
      <ol>
        {stages.map((stage, index) => {
          const complete = index < currentIndex;
          const active = stage === current;
          return (
            <li
              key={stage}
              className={complete ? "complete" : active ? "current" : "pending"}
              aria-current={active ? "step" : undefined}
            >
              <span className="change-stage-index">
                {complete ? <Check size={11} aria-hidden="true" /> : index + 1}
              </span>
              <span>{changeIntakeStageLabel(stage)}</span>
            </li>
          );
        })}
      </ol>
    </nav>
  );
}
