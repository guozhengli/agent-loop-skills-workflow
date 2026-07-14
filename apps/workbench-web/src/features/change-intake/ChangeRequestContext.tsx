import { FileClock, GitBranch, LockKeyhole } from "lucide-react";

import type { ChangeIntakeSession } from "../../api/client";

export function ChangeRequestContext({ session }: { session: ChangeIntakeSession }) {
  return (
    <section className="change-context-band" aria-label="变更请求上下文">
      <div>
        <FileClock size={15} aria-hidden="true" />
        <span>原验收</span>
        <strong>{session.acceptance_id}</strong>
      </div>
      <div>
        <GitBranch size={15} aria-hidden="true" />
        <span>原运行</span>
        <strong>{session.run_id}</strong>
      </div>
      <div>
        <LockKeyhole size={15} aria-hidden="true" />
        <span>事实源快照</span>
        <strong>{session.source_snapshot_id}</strong>
      </div>
    </section>
  );
}
