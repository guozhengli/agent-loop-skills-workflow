import { zhCN } from "./zh-CN";

function labelFrom(map: Record<string, string>, value: string) {
  return map[value] ?? zhCN.unknownStatus(value);
}

const demandStatuses: Record<string, string> = {
  draft: "草稿",
  discovering: "需求澄清中",
  planned: "已规划",
  executing: "执行中",
  awaiting_acceptance: "等待验收",
  accepted: "已接受",
  change_requested: "已请求变更",
  completed: "已完成",
  cancelled: "已取消",
  archived: "已归档"
};

const discoveryStatuses: Record<string, string> = {
  created: "已创建",
  clarifying: "澄清中",
  awaiting_scope_confirmation: "等待范围确认",
  awaiting_design_confirmation: "等待设计确认",
  awaiting_freeze_confirmation: "等待冻结确认",
  awaiting_delivery_plan_confirmation: "等待交付计划确认",
  completed: "已完成",
  blocked: "已阻塞",
  failed: "已失败"
};

const contractStatuses: Record<string, string> = {
  draft: "草稿",
  confirmed: "已确认",
  rejected: "已拒绝",
  superseded: "已替代"
};

const runStatuses: Record<string, string> = {
  queued: "排队中",
  preparing: "准备中",
  running: "执行中",
  verifying: "验证中",
  reviewing: "审查中",
  passed: "已通过",
  failed: "已失败",
  cancelled: "已取消",
  blocked: "已阻塞",
  policy_violation: "策略违规"
};

const integrityStatuses: Record<string, string> = {
  valid: "完整有效",
  invalid: "完整性异常",
  missing: "缺失",
  mismatch: "不匹配",
  hash_mismatch: "哈希不匹配",
  invalid_path: "路径无效",
  not_available: "暂不可用",
  unverified: "未验证"
};

const acceptanceDecisions: Record<string, string> = {
  accepted: "已接受",
  change_requested: "已请求变更"
};

const sourceModes: Record<string, string> = {
  draft: "草稿",
  frozen: "已冻结",
  current: "当前版本",
  superseded: "已替代"
};

const genericStatuses: Record<string, string> = {
  unresolved: "未解决",
  in_progress: "处理中",
  resolved: "已解决",
  ready: "就绪",
  pending: "待处理",
  passed: "已通过",
  failed: "已失败",
  trusted: "可信",
  candidate: "候选",
  rejected: "已拒绝",
  valid: "完整有效",
  invalid: "完整性异常",
  approved: "已批准",
  blocked: "已阻塞",
  missing: "缺失",
  hash_mismatch: "哈希不匹配",
  invalid_path: "路径无效",
  not_applicable: "不适用",
  suggested: "建议候选",
  completed: "已完成",
  repair: "自动修复中",
  changes_requested: "需要修改"
};

const discoveryDomains: Record<string, string> = {
  product_intent: "产品意图",
  scope: "范围",
  user_flows: "用户流程",
  functional_requirements: "功能需求",
  architecture: "架构",
  ui_ux: "界面与体验",
  testing: "测试",
  security_permissions: "安全与权限",
  execution_boundary: "执行边界",
  delivery_plan: "交付计划",
  risks_assumptions: "风险与假设"
};

const readinessGates: Record<string, string> = {
  no_critical_assumptions: "无关键未决假设",
  structural_validation: "结构验证",
  requirement_acceptance_mapping: "需求与验收映射",
  ui_state_coverage: "界面状态覆盖",
  architecture_consistency: "架构一致性",
  test_evidence_mapping: "测试与证据映射",
  decision_boundary_coverage: "决策边界覆盖",
  cross_file_consistency: "跨文件一致性"
};

const confirmations: Record<string, string> = {
  policy_acknowledgement: "策略确认",
  scope_confirmation: "范围确认",
  design_confirmation: "设计确认",
  source_of_truth_freeze_confirmation: "冻结确认",
  delivery_plan_confirmation: "交付计划确认"
};

const changeIntakeStatuses: Record<string, string> = {
  created: "已创建",
  clarifying: "变更澄清中",
  assessing: "影响评估中",
  awaiting_route_confirmation: "等待路线确认",
  materializing: "正在生成变更结果",
  materialization_failed: "变更结果生成失败",
  completed: "已完成",
  blocked: "已阻塞",
  paused: "已暂停",
  cancelled: "已取消",
  policy_violation: "策略违规"
};

const changeIntakeStages: Record<string, string> = {
  load_context: "加载上下文",
  clarify_intent: "澄清变更意图",
  assess_impact: "评估影响",
  recommend_route: "推荐路线",
  user_confirmation: "用户确认",
  materialize: "生成变更结果",
  finalize_record: "固化记录"
};

const changeRoutes: Record<string, string> = {
  implementation_correction: "修正当前实现",
  current_demand_change: "变更当前需求",
  backlog: "加入待办",
  new_demand: "创建新需求"
};

const changeDeliveryDispositions: Record<string, string> = {
  requires_correction: "需要修正当前交付",
  close_unaccepted: "关闭当前未接受交付"
};

const materializationStatuses: Record<string, string> = {
  prepared: "已准备",
  files_installed: "文件已安装",
  committed: "已提交",
  failed: "已失败"
};

const changeImpactClassifications: Record<string, string> = {
  preserved: "保持不变",
  implementation_gap: "实现偏差",
  material_change: "实质变更",
  not_applicable_with_reason: "有理由不适用"
};

export const demandStatusLabel = (value: string) => labelFrom(demandStatuses, value);
export const discoveryStatusLabel = (value: string) => labelFrom(discoveryStatuses, value);
export const contractStatusLabel = (value: string) => labelFrom(contractStatuses, value);
export const runStatusLabel = (value: string) => labelFrom(runStatuses, value);
export const integrityStatusLabel = (value: string) => labelFrom(integrityStatuses, value);
export const acceptanceDecisionLabel = (value: string) => labelFrom(acceptanceDecisions, value);
export const sourceModeLabel = (value: string) => labelFrom(sourceModes, value);
export const statusLabel = (value: string) => labelFrom(genericStatuses, value);
export const discoveryDomainLabel = (value: string) => labelFrom(discoveryDomains, value);
export const readinessGateLabel = (value: string) => labelFrom(readinessGates, value);
export const confirmationLabel = (value: string) => labelFrom(confirmations, value);
export const changeIntakeStatusLabel = (value: string) => labelFrom(changeIntakeStatuses, value);
export const changeIntakeStageLabel = (value: string) => labelFrom(changeIntakeStages, value);
export const changeRouteLabel = (value: string) => labelFrom(changeRoutes, value);
export const changeDeliveryDispositionLabel = (value: string) =>
  labelFrom(changeDeliveryDispositions, value);
export const materializationStatusLabel = (value: string) =>
  labelFrom(materializationStatuses, value);
export const changeImpactClassificationLabel = (value: string) =>
  labelFrom(changeImpactClassifications, value);
