import { describe, expect, it } from "vitest";

import {
  acceptanceDecisionLabel,
  changeDeliveryDispositionLabel,
  changeImpactClassificationLabel,
  changeIntakeStageLabel,
  changeIntakeStatusLabel,
  changeRouteLabel,
  contractStatusLabel,
  demandStatusLabel,
  discoveryStatusLabel,
  integrityStatusLabel,
  materializationStatusLabel,
  runStatusLabel,
  sourceModeLabel
} from "./statusLabels";

describe("中文状态映射", () => {
  it("覆盖 Workbench 主要持久化状态", () => {
    expect(demandStatusLabel("discovering")).toBe("需求澄清中");
    expect(demandStatusLabel("change_requested")).toBe("已请求变更");
    expect(discoveryStatusLabel("awaiting_freeze_confirmation")).toBe("等待冻结确认");
    expect(contractStatusLabel("confirmed")).toBe("已确认");
    expect(runStatusLabel("verifying")).toBe("验证中");
    expect(integrityStatusLabel("valid")).toBe("完整有效");
    expect(acceptanceDecisionLabel("accepted")).toBe("已接受");
    expect(sourceModeLabel("frozen")).toBe("已冻结");
  });

  it("未知状态使用中文诊断前缀并保留原始值", () => {
    expect(runStatusLabel("future_state")).toBe("未知状态（future_state）");
  });

  it("覆盖 Change Intake 的全部持久化状态、阶段、路线与处置", () => {
    const statuses = [
      "created",
      "clarifying",
      "assessing",
      "awaiting_route_confirmation",
      "materializing",
      "materialization_failed",
      "completed",
      "blocked",
      "paused",
      "cancelled",
      "policy_violation"
    ];
    const stages = [
      "load_context",
      "clarify_intent",
      "assess_impact",
      "recommend_route",
      "user_confirmation",
      "materialize",
      "finalize_record"
    ];
    const routes = [
      "implementation_correction",
      "current_demand_change",
      "backlog",
      "new_demand"
    ];

    for (const value of statuses) {
      expect(changeIntakeStatusLabel(value)).not.toContain("未知状态");
    }
    expect(changeIntakeStatusLabel("materializing")).toBe("等待生成变更结果");
    for (const value of stages) {
      expect(changeIntakeStageLabel(value)).not.toContain("未知状态");
    }
    for (const value of routes) {
      expect(changeRouteLabel(value)).not.toContain("未知状态");
    }
    expect(changeDeliveryDispositionLabel("requires_correction")).toBe("需要修正当前交付");
    expect(changeDeliveryDispositionLabel("close_unaccepted")).toBe("关闭当前未接受交付");
    expect(materializationStatusLabel("files_installed")).toBe("文件已安装");
    expect(changeImpactClassificationLabel("material_change")).toBe("实质变更");
  });
});
