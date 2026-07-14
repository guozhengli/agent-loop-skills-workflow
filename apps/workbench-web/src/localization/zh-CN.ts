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
