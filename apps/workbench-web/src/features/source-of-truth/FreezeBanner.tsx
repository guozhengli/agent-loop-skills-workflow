import { LoaderCircle, LockKeyhole, Snowflake } from "lucide-react";

interface Props {
  fileCount: number;
  freezeConfirmed: boolean;
  submitting: boolean;
  onFreeze: () => void;
}

export function FreezeBanner({ fileCount, freezeConfirmed, submitting, onFreeze }: Props) {
  return (
    <section className="freeze-banner" aria-label="Source of Truth freeze confirmation">
      <div className="freeze-icon"><Snowflake size={17} aria-hidden="true" /></div>
      <div className="freeze-copy">
        <span>Immutable snapshot gate</span>
        <strong>Confirm and freeze {fileCount} Source of Truth files</strong>
        <p>The snapshot hash will bind the delivery plan, task context, and every Task Loop Contract.</p>
      </div>
      <button className="primary-button" type="button" disabled={submitting} onClick={onFreeze}>
        {submitting ? <LoaderCircle size={14} className="spin" aria-hidden="true" /> : <LockKeyhole size={14} aria-hidden="true" />}
        {freezeConfirmed ? "Freeze snapshot" : "Confirm and freeze"}
      </button>
    </section>
  );
}
