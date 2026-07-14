import { ArrowRight, FileText, LoaderCircle } from "lucide-react";
import { type FormEvent, useState } from "react";
import type { Demand, Project } from "../../api/client";

interface Props {
  project: Project;
  pendingDemand?: Demand | null;
  submitting: boolean;
  onSubmit: (input: { title: string; raw_text: string }) => Promise<void>;
}

export function DemandComposer({ project, pendingDemand, submitting, onSubmit }: Props) {
  const [title, setTitle] = useState(pendingDemand?.title ?? "");
  const [details, setDetails] = useState(pendingDemand?.raw_text ?? "");

  function submit(event: FormEvent) {
    event.preventDefault();
    if (!title.trim() || !details.trim()) return;
    void onSubmit({ title: title.trim(), raw_text: details.trim() });
  }

  return (
    <section className="demand-workspace" aria-labelledby="demand-title">
      <div className="workspace-intro">
        <div className="pane-kicker"><FileText size={16} aria-hidden="true" /> {pendingDemand ? "需求草稿" : "新需求"}</div>
        <h1 id="demand-title">描述需求</h1>
        <p className="pane-copy">{pendingDemand ? "需求已经保存。解决本地错误后可重试需求发现会话。" : project.name}</p>
      </div>
      <form className="demand-form" onSubmit={submit}>
        <label>
          <span>需求标题</span>
          <input
            value={title}
            onChange={(event) => setTitle(event.target.value)}
            readOnly={Boolean(pendingDemand)}
            placeholder="输入简洁的工作标题"
            autoComplete="off"
          />
        </label>
        <label>
          <span>需求详情</span>
          <textarea
            value={details}
            onChange={(event) => setDetails(event.target.value)}
            readOnly={Boolean(pendingDemand)}
            placeholder="用自己的话描述期望结果。这个阶段允许存在不确定性。"
            rows={8}
          />
        </label>
        <div className="form-action-row">
          <span>{pendingDemand ? "重试已保存需求，不会创建重复记录" : "创建仅具备规划权限的需求发现会话"}</span>
          <button className="primary-button" type="submit" disabled={submitting || !title.trim() || !details.trim()}>
            {submitting ? <LoaderCircle size={15} className="spin" aria-hidden="true" /> : <ArrowRight size={15} aria-hidden="true" />}
            {pendingDemand ? "重试需求发现" : "开始需求发现"}
          </button>
        </div>
      </form>
    </section>
  );
}
