import { Check, Circle, FileLock2, ShieldCheck } from "lucide-react";

import type { ChangeIntakeWorkbenchView } from "../../api/client";
import {
  changeIntakeStatusLabel,
  changeRouteLabel,
  materializationStatusLabel
} from "../../localization/statusLabels";

export function ChangeIntakeInspector({ view, section }: {
  view: ChangeIntakeWorkbenchView;
  section: "readiness" | "diff" | "audit";
}) {
  return (
    <div className="change-intake-inspector">
      {section === "readiness" && <>
      <section className="inspector-section">
        <div className="section-heading"><ShieldCheck size={14} aria-hidden="true" /><strong>准备度</strong></div>
        <div className="key-value-list">
          <span>状态</span><strong>{changeIntakeStatusLabel(view.session.status)}</strong>
          <span>上下文</span><strong>{view.integrity.context_current ? "当前有效" : "已变化"}</strong>
          <span>机器策略</span><strong>已确认</strong>
          <span>中文说明</span><strong>已确认</strong>
        </div>
      </section>
      <div className="execution-lock change_intake">
        <strong><Check size={14} aria-hidden="true" /> 执行已锁定</strong>
        <p>变更受理期间禁止启动任务运行</p>
      </div>
      </>}
      {section === "diff" && (view.current_proposal ? (
        <section className="inspector-section">
          <div className="section-heading"><Circle size={13} aria-hidden="true" /><strong>前后差异</strong></div>
          <div className="change-inspector-list">
            {view.current_proposal.changed_items.map((item) => <span key={item}>变化：{item}</span>)}
            {view.current_proposal.preserved_items.map((item) => <span key={item}>保留：{item}</span>)}
          </div>
        </section>
      ) : <p className="inspector-empty">完成变更分析后即可查看前后差异。</p>)}
      {section === "audit" && (
      <section className="inspector-section">
        <div className="section-heading"><FileLock2 size={14} aria-hidden="true" /><strong>审计</strong></div>
        <div className="key-value-list">
          <span>路线</span><strong>{view.session.selected_route ? changeRouteLabel(view.session.selected_route) : "尚未确认"}</strong>
          <span>物化</span><strong>{view.materialization_intent ? materializationStatusLabel(view.materialization_intent.status) : "尚未开始"}</strong>
          <span>最终记录</span><strong>{view.record ? (view.integrity.record_current ? "完整有效" : "异常") : "尚未生成"}</strong>
        </div>
      </section>
      )}
    </div>
  );
}
