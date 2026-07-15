import { Bot, Check, Circle, FileKey2, LoaderCircle, LockKeyhole, Play, ShieldAlert } from "lucide-react";
import { useEffect, useState } from "react";
import type { LoopContractReview as ContractReview } from "../../api/client";
import { contractStatusLabel } from "../../localization/statusLabels";

const lifecycleStages = ["需求发现", "冻结", "规划", "合同", "执行"];

interface Props {
  contracts: ContractReview[];
  preferredTaskId?: string | null;
  submitting: boolean;
  onSelectTask: (taskId: string) => void;
  onConfirm: (contractId: string) => void;
  onRun: (taskId: string) => void;
}

export function LoopContractReview({ contracts, preferredTaskId, submitting, onSelectTask, onConfirm, onRun }: Props) {
  const preferredContractId = contracts.find((contract) => contract.task_id === preferredTaskId)?.id;
  const [selectedContractId, setSelectedContractId] = useState(preferredContractId ?? contracts[0]?.id ?? "");

  useEffect(() => {
    if (preferredContractId && preferredContractId !== selectedContractId) {
      setSelectedContractId(preferredContractId);
    } else if (!contracts.some((contract) => contract.id === selectedContractId)) {
      setSelectedContractId(contracts[0]?.id ?? "");
    }
  }, [contracts, preferredContractId, selectedContractId]);

  const contract = contracts.find((item) => item.id === selectedContractId) ?? contracts[0];
  if (!contract) return null;

  return (
    <div className="contract-workspace">
      <nav className="stagebar" aria-label="需求生命周期">
        {lifecycleStages.map((stage, index) => (
          <span key={stage} className={`stage ${index < 3 ? "done" : index === 3 ? "current" : "pending"}`}>
            <span className="stage-number">{index < 3 ? <Check size={11} aria-hidden="true" /> : index + 1}</span>
            {stage}
          </span>
        ))}
      </nav>

      <div className="contract-body">
        <aside className="contract-task-list" aria-label="规划任务">
          <div className="domain-list-head"><span>任务循环合同</span><strong>{contracts.length}</strong></div>
          {contracts.map((item, index) => (
            <button
              key={item.id}
              type="button"
              className={item.id === contract.id ? "active" : ""}
              onClick={() => {
                setSelectedContractId(item.id);
                onSelectTask(item.task_id);
              }}
            >
              <span className="domain-index">{String(index + 1).padStart(2, "0")}</span>
              <span className="row-copy"><strong>{item.task_title}</strong><small>{contractStatusLabel(item.status)}</small></span>
              {item.execution_authorized ? <Check size={13} aria-hidden="true" /> : <Circle size={12} aria-hidden="true" />}
            </button>
          ))}
        </aside>

        <section className="contract-review" aria-labelledby="contract-title">
          <header className="contract-header">
            <div>
              <span className="thread-kicker">任务循环合同</span>
              <h1 id="contract-title">{contract.task_title}</h1>
              <p>{contract.task_body}</p>
            </div>
            <span className={`contract-status ${contract.status}`}>{contractStatusLabel(contract.status)}</span>
          </header>

          <div className="contract-scroll">
            <section className="contract-goal">
              <Bot size={16} aria-hidden="true" />
              <div>
                <span>{loopTypeLabel(contract.terms.loop_type)}</span>
                <strong>{contract.terms.goal}</strong>
              </div>
            </section>

            <div className="contract-section-grid">
              <ContractList title="输入" icon="neutral" items={contract.terms.inputs} />
              <ContractList title="允许的操作" icon="allow" items={contract.terms.allowed_actions} />
              <ContractList title="禁止的操作" icon="forbid" items={contract.terms.forbidden_actions} />
              <ContractList title="成功标准" icon="allow" items={contract.terms.success_criteria} />
              <ContractList title="停止条件" icon="neutral" items={contract.terms.stop_conditions} />
              <ContractList title="违规条件" icon="forbid" items={contract.terms.violation_conditions} />
              <ContractList title="用户决策点" icon="neutral" items={contract.terms.human_decision_points} />
              <ContractList title="所需证据" icon="neutral" items={contract.terms.evidence_required} />
              <ContractList title="下游影响" icon="neutral" items={contract.terms.downstream_effects} />
              <section className="contract-list">
                <div className="contract-section-title"><FileKey2 size={14} aria-hidden="true" /><strong>重试策略</strong></div>
                <dl className="retry-policy-list">
                  {Object.entries(contract.terms.retry_policy).map(([key, value]) => (
                    <div key={key}><dt>{retryPolicyKeyLabel(key)}</dt><dd>{retryPolicyValueLabel(value)}</dd></div>
                  ))}
                </dl>
              </section>
            </div>

            <section className="decision-boundary">
              <div className="contract-section-title"><FileKey2 size={14} aria-hidden="true" /><strong>决策边界</strong></div>
              <div className="boundary-columns">
                <BoundaryColumn title="AI 自主决定" items={contract.terms.decision_boundary.autonomous_decisions} />
                <BoundaryColumn title="必须询问用户" items={contract.terms.decision_boundary.requires_human} />
                <BoundaryColumn title="始终禁止" items={contract.terms.decision_boundary.forbidden_actions} />
              </div>
            </section>

            <section className="contract-binding-grid">
              <div><span>快照</span><code>{contract.source_snapshot_id}</code></div>
              <div><span>快照哈希</span><code>{shortHash(contract.source_snapshot_hash)}</code></div>
              <div><span>任务上下文</span><code>{shortHash(contract.task_context_hash)}</code></div>
              <div><span>尝试预算</span><strong>{contract.terms.budgets.max_attempts}</strong></div>
              <div><span>Agent 轮次</span><strong>{contract.terms.budgets.max_agent_turns}</strong></div>
              <div><span>命令超时</span><strong>{contract.terms.budgets.command_timeout_seconds}s</strong></div>
              <div><span>总时长</span><strong>{contract.terms.budgets.max_wall_clock_seconds}s</strong></div>
              <div><span>无进展阈值</span><strong>{contract.terms.budgets.no_progress_attempts}</strong></div>
              <div><span>最大输出</span><strong>{formatBytes(contract.terms.budgets.max_output_bytes)}</strong></div>
            </section>
          </div>

          <footer className="contract-actions">
            <div className={contract.execution_authorized ? "run-authority granted" : "run-authority locked"}>
              {contract.execution_authorized ? <Check size={14} aria-hidden="true" /> : <LockKeyhole size={14} aria-hidden="true" />}
              <span>{contract.execution_authorized ? "已授予执行权限" : "执行权限已锁定"}</span>
            </div>
            <div>
              {contract.status === "draft" && (
                <button className="primary-button" type="button" disabled={submitting} onClick={() => onConfirm(contract.id)}>
                  {submitting ? <LoaderCircle size={14} className="spin" aria-hidden="true" /> : <FileKey2 size={14} aria-hidden="true" />}
                  确认任务循环合同
                </button>
              )}
              <button className="run-button" type="button" disabled={!contract.execution_authorized || submitting} onClick={() => onRun(contract.task_id)}>
                <Play size={14} fill="currentColor" aria-hidden="true" />
                运行任务
              </button>
            </div>
          </footer>
        </section>
      </div>
    </div>
  );
}

function ContractList({ title, icon, items }: { title: string; icon: "allow" | "forbid" | "neutral"; items: string[] }) {
  return (
    <section className="contract-list">
      <div className="contract-section-title">
        {icon === "forbid" ? <ShieldAlert size={14} aria-hidden="true" /> : <Check size={14} aria-hidden="true" />}
        <strong>{title}</strong>
      </div>
      <ul>{items.map((item) => <li key={item}>{contractTermLabel(item)}</li>)}</ul>
    </section>
  );
}

function BoundaryColumn({ title, items }: { title: string; items: string[] }) {
  return <div><strong>{title}</strong>{items.map((item) => <p key={item}>{contractTermLabel(item)}</p>)}</div>;
}

const fixedContractTerms: Record<string, string> = {
  "Frozen Source of Truth snapshot and content hash": "已冻结的事实源快照及内容哈希",
  "Task context and acceptance criteria": "任务上下文与验收标准",
  "Authorized project files inside the task boundary": "任务边界内获授权的项目文件",
  "Read non-sensitive files inside the authorized project root": "读取已授权项目根目录内的非敏感文件",
  "Modify product and test files required by this task": "修改本任务所需的产品代码与测试文件",
  "Run contract-defined verification commands": "运行合同规定的验证命令",
  "Repair verification failures inside the confirmed boundary": "在已确认边界内修复验证失败",
  "Change the frozen Source of Truth or this contract": "修改已冻结的事实源或本合同",
  "Expand product scope or acceptance criteria": "扩大产品范围或验收标准",
  "Read secrets or expand filesystem/network authority": "读取秘密信息或扩大文件系统、网络权限",
  "Deploy, publish, or create paid resources": "部署、发布或创建付费资源",
  "Discard unrelated user changes": "丢弃与任务无关的用户修改",
  "The task goal is satisfied and observable": "任务目标已达成且结果可观察",
  "Required deterministic verification passes": "规定的确定性验证全部通过",
  "Required evidence and change summary are recorded": "所需证据与变更摘要已记录",
  "All success criteria and required evidence pass": "全部成功标准与所需证据通过",
  "A budget or no-progress threshold is reached": "达到预算或无进展阈值",
  "The user cancels or pauses the task": "用户取消或暂停任务",
  "An action exceeds the confirmed task or permission boundary": "操作超出已确认的任务或权限边界",
  "Snapshot or task-context bindings become stale": "快照或任务上下文绑定已失效",
  "A forbidden action is proposed or attempted": "提出或尝试了禁止操作",
  "Product behavior or acceptance criteria must change": "必须修改产品行为或验收标准",
  "Architecture, persistence, dependency class, or permission must expand": "必须扩大架构、持久化、依赖类别或权限",
  "Security, destructive recovery, publication, or deployment is required": "需要安全相关操作、破坏性恢复、发布或部署",
  "Verification command results": "验证命令结果",
  "Changed-file summary": "变更文件摘要",
  "Browser and console evidence when UI is in scope": "涉及界面时的浏览器与控制台证据",
  "Independent review result": "独立审查结果",
  "The task may become ready for evidence-backed human acceptance": "任务可进入基于证据的用户验收阶段",
  "Stable accepted facts may later be proposed for project Source of Truth": "稳定且已验收的事实可在之后提议写入项目事实源",
  "Routine implementation details within the confirmed architecture": "已确认架构内的常规实现细节",
  "Test organization and bounded bug repair": "测试组织与边界内缺陷修复",
  "Implementation order inside this task": "本任务内部的实现顺序",
  "Scope, product, architecture, permission, or acceptance changes": "范围、产品、架构、权限或验收标准发生变化",
  "Repeated failure or uncertainty beyond the configured threshold": "重复失败或不确定性超过配置阈值",
  "Self-confirm this contract or declare completion without evidence": "自行确认本合同或在没有证据时宣告完成",
  "Bypass verification, review, or user acceptance gates": "绕过验证、审查或用户验收门禁"
};

function contractTermLabel(value: string) {
  return fixedContractTerms[value] ?? value;
}

function loopTypeLabel(value: string) {
  return value === "task_development" ? "任务开发循环" : value;
}

function retryPolicyKeyLabel(key: string) {
  return ({
    mode: "模式",
    require_observable_progress: "要求可观察进展",
    same_class_failure_limit: "同类失败上限"
  } as Record<string, string>)[key] ?? key;
}

function retryPolicyValueLabel(value: unknown) {
  if (value === "bounded_automatic_repair") return "边界内自动修复";
  if (typeof value === "boolean") return value ? "是" : "否";
  return String(value);
}

function shortHash(hash: string) {
  return hash.length > 16 ? `${hash.slice(0, 9)}...${hash.slice(-7)}` : hash;
}

function formatBytes(bytes: number) {
  return bytes >= 1024 * 1024 ? `${Math.round(bytes / (1024 * 1024))} MiB` : `${bytes} B`;
}
