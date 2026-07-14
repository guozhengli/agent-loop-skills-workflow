export const zhCN = {
  appName: "AI 循环工作台",
  localWorkspace: "本地工作区",
  demandDiscovery: "需求发现",
  unknownStatus: (value: string) => `未知状态（${value}）`,
  requestFailed: (status?: number) => status
    ? `请求失败（HTTP ${status}）`
    : "请求失败，请稍后重试",
  unauthorized: "写入授权已失效，请从本地工作台入口重新打开页面",
  forbidden: "当前页面无权执行此操作",
  notFound: "请求的内容不存在或已失效",
  conflict: "当前状态已发生变化，请刷新后重试",
  serverError: "本地工作台发生内部错误"
} as const;

export function localizedRequestError(status?: number) {
  switch (status) {
    case 401:
      return zhCN.unauthorized;
    case 403:
      return zhCN.forbidden;
    case 404:
      return zhCN.notFound;
    case 409:
      return zhCN.conflict;
    case 500:
      return zhCN.serverError;
    default:
      return zhCN.requestFailed(status);
  }
}

const changeIntakeErrors: Record<string, string> = {
  change_intake_not_found: "变更受理记录不存在或已失效",
  change_intake_acceptance_not_change_requested: "只有已请求变更的验收记录才能开始变更受理",
  change_intake_acceptance_integrity_invalid: "原验收记录完整性校验失败",
  change_intake_context_stale: "当前项目状态已变化，请刷新后重新开始",
  change_intake_machine_policy_not_acknowledged: "请先确认变更受理策略",
  change_intake_presentation_not_acknowledged: "请先确认变更受理的中文说明",
  change_intake_already_active: "当前需求已有进行中的变更受理",
  change_intake_active_run: "当前需求仍有执行中的任务，暂不能开始变更受理",
  change_intake_already_completed: "这次变更受理已经完成",
  change_intake_invalid_clarification: "变更说明不能为空",
  change_intake_invalid_clarification_field: "无法识别该变更问题",
  change_intake_clarification_not_allowed: "当前阶段不能继续修改变更说明",
  change_intake_clarification_incomplete: "请先回答全部必填变更问题",
  change_intake_analysis_not_allowed: "当前阶段不能重新分析变更路线",
  change_intake_manual_proposal_not_allowed: "当前阶段不能提交人工变更方案",
  change_intake_proposal_invalid: "变更方案不完整或不符合固定边界",
  change_intake_route_unavailable: "当前变更方案不支持所选路线",
  change_intake_invalid_route: "无法识别所选变更路线",
  change_intake_override_reason_required: "选择非推荐路线时必须填写原因",
  change_intake_delivery_disposition_required: "请确认如何处理当前未接受的交付",
  change_intake_invalid_delivery_disposition: "无法识别当前交付的处理方式",
  change_intake_proposal_stale: "变更方案已过期，请重新分析后再确认",
  change_intake_confirmation_conflict: "变更路线已被不同内容确认，不能覆盖",
  change_intake_state_conflict: "变更受理状态已变化，请刷新后重试",
  change_intake_materializing_locked: "正在生成变更结果，暂不能执行此操作",
  change_intake_policy_violation: "该操作超出变更受理的固定策略边界",
  change_intake_advisor_invalid_output: "变更分析结果无效，需要人工补全或重试",
  change_intake_advisor_failed: "变更分析暂时失败，请稍后重试",
  change_intake_materialization_conflict: "变更结果与当前状态冲突，请刷新后重试",
  change_intake_materialization_failed: "变更结果完整性校验失败，请检查后重试",
  change_intake_internal_error: "变更受理服务暂时不可用，请稍后重试"
};

export function localizedWorkbenchError(code?: string, status?: number) {
  return (code && changeIntakeErrors[code]) || localizedRequestError(status);
}
