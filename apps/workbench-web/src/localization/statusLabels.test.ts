import { describe, expect, it } from "vitest";

import {
  acceptanceDecisionLabel,
  contractStatusLabel,
  demandStatusLabel,
  discoveryStatusLabel,
  integrityStatusLabel,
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
});
