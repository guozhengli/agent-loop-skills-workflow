import { LoaderCircle, LockKeyhole, Snowflake } from "lucide-react";

interface Props {
  fileCount: number;
  freezeConfirmed: boolean;
  submitting: boolean;
  onFreeze: () => void;
}

export function FreezeBanner({ fileCount, freezeConfirmed, submitting, onFreeze }: Props) {
  return (
    <section className="freeze-banner" aria-label="事实源冻结确认">
      <div className="freeze-icon"><Snowflake size={17} aria-hidden="true" /></div>
      <div className="freeze-copy">
        <span>不可变快照门禁</span>
        <strong>确认并冻结 {fileCount} 个事实源文件</strong>
        <p>快照哈希将绑定交付计划、任务上下文和每一份任务循环合同。</p>
      </div>
      <button className="primary-button" type="button" disabled={submitting} onClick={onFreeze}>
        {submitting ? <LoaderCircle size={14} className="spin" aria-hidden="true" /> : <LockKeyhole size={14} aria-hidden="true" />}
        {freezeConfirmed ? "冻结快照" : "确认并冻结"}
      </button>
    </section>
  );
}
