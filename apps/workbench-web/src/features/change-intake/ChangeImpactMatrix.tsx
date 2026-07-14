import type { ChangeImpact } from "../../api/client";
import { changeImpactClassificationLabel } from "../../localization/statusLabels";

const labels: Record<keyof ChangeImpact, string> = {
  requirements: "需求",
  architecture: "架构",
  ui: "界面与交互",
  testing: "测试",
  permissions: "权限",
  decision_boundary: "决策边界"
};

export function ChangeImpactMatrix({ impact }: { impact: ChangeImpact }) {
  return (
    <section className="change-impact-matrix" aria-label="变更影响矩阵">
      {Object.entries(impact).map(([key, value]) => (
        <div key={key}>
          <span>{labels[key as keyof ChangeImpact]}</span>
          <strong className={`impact-${value.classification}`}>
            {changeImpactClassificationLabel(value.classification)}
          </strong>
          <p>{value.reason}</p>
        </div>
      ))}
    </section>
  );
}
