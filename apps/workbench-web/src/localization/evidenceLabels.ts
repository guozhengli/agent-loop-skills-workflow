const fixedEvidenceText: Record<string, string> = {
  "Browser verification is not applicable to this backend-only change": "本次变更仅涉及后端，不需要浏览器验证",
  "Browser verification is required for UI changes but is not configured": "界面变更需要浏览器验证，但当前尚未配置",
  "Completion evidence manifest": "完成证据清单",
  "Final completion evidence manifest": "最终完成证据清单",
  "Required deterministic verification passes": "规定的确定性验证全部通过",
  "Required evidence and change summary are recorded": "所需证据与变更摘要已记录",
  "Browser and console evidence when UI is in scope": "涉及界面时的浏览器与控制台证据",
  "Changed-file summary": "变更文件摘要",
  "Independent review result": "独立审查结果",
  "Verification command results": "验证命令结果"
};

export function evidenceTextLabel(value: string) {
  const fixed = fixedEvidenceText[value];
  if (fixed) return fixed;

  let match = value.match(/^Verification iteration (\d+)$/);
  if (match) return `第 ${match[1]} 次验证`;

  match = value.match(/^Browser verification iteration (\d+)$/);
  if (match) return `第 ${match[1]} 次浏览器验证`;

  match = value.match(/^Verification command: (.+)$/);
  if (match) return `验证命令：${match[1]}`;

  match = value.match(/^(\d+) authorized verification command\(s\) passed; browser verification was not applicable$/);
  if (match) return `${match[1]} 条已授权验证命令通过；本次变更不需要浏览器验证`;

  match = value.match(/^(.+) finished with status (\w+) and exit code (.+)$/);
  if (match) return `${match[1]} 执行状态：${machineStatusLabel(match[2])}；退出码：${match[3]}`;

  return value;
}

export function evidenceArtifactLabel(kind: string) {
  const labels: Record<string, string> = {
    browser_check: "浏览器验证",
    change_summary: "变更摘要",
    evidence_manifest: "证据清单",
    file_changes: "变更文件摘要",
    reviewer: "审查结果",
    reviewer_result: "审查结果",
    test_output: "测试输出",
    verification: "验证证据",
    verification_output: "验证输出",
    acceptance_record: "验收记录",
    knowledge_candidate: "知识候选"
  };
  return labels[kind] ?? `产物（${kind}）`;
}

export function machineStatusLabel(value: string) {
  const labels: Record<string, string> = {
    authorized: "已授权",
    approved: "已批准",
    blocked: "已阻塞",
    cancelled: "已取消",
    changes_requested: "需要修改",
    failed: "已失败",
    not_applicable: "不适用",
    passed: "已通过",
    pending: "待处理"
  };
  return labels[value] ?? value;
}
