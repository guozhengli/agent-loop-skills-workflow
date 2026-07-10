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
        <div className="pane-kicker"><FileText size={16} aria-hidden="true" /> {pendingDemand ? "Draft demand" : "New demand"}</div>
        <h1 id="demand-title">Describe the demand</h1>
        <p className="pane-copy">{pendingDemand ? "The demand is saved. Retry its Discovery Session after resolving the local error." : project.name}</p>
      </div>
      <form className="demand-form" onSubmit={submit}>
        <label>
          <span>Demand title</span>
          <input
            value={title}
            onChange={(event) => setTitle(event.target.value)}
            readOnly={Boolean(pendingDemand)}
            placeholder="A concise working title"
            autoComplete="off"
          />
        </label>
        <label>
          <span>Demand details</span>
          <textarea
            value={details}
            onChange={(event) => setDetails(event.target.value)}
            readOnly={Boolean(pendingDemand)}
            placeholder="State the outcome in your own words. Uncertainty is expected at this stage."
            rows={8}
          />
        </label>
        <div className="form-action-row">
          <span>{pendingDemand ? "Retries the saved demand without creating a duplicate" : "Creates a planning-only Discovery Session"}</span>
          <button className="primary-button" type="submit" disabled={submitting || !title.trim() || !details.trim()}>
            {submitting ? <LoaderCircle size={15} className="spin" aria-hidden="true" /> : <ArrowRight size={15} aria-hidden="true" />}
            {pendingDemand ? "Retry discovery" : "Start discovery"}
          </button>
        </div>
      </form>
    </section>
  );
}
