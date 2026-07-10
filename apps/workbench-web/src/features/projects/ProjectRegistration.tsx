import { FolderPlus, LoaderCircle } from "lucide-react";
import { type FormEvent, useState } from "react";

interface Props {
  submitting: boolean;
  onSubmit: (input: { name: string; root_path: string }) => Promise<void>;
}

export function ProjectRegistration({ submitting, onSubmit }: Props) {
  const [name, setName] = useState("");
  const [rootPath, setRootPath] = useState("");

  function submit(event: FormEvent) {
    event.preventDefault();
    if (!name.trim() || !rootPath.trim()) return;
    void onSubmit({ name: name.trim(), root_path: rootPath.trim() });
  }

  return (
    <section className="onboarding-pane" aria-labelledby="register-project-title">
      <div className="pane-kicker">
        <FolderPlus size={16} aria-hidden="true" />
        Project authorization
      </div>
      <h1 id="register-project-title">Register local project</h1>
      <p className="pane-copy">The canonical project root becomes the Workbench filesystem boundary.</p>
      <form className="workbench-form" onSubmit={submit}>
        <label>
          <span>Project name</span>
          <input
            value={name}
            onChange={(event) => setName(event.target.value)}
            placeholder="Agent Loop Workbench"
            autoComplete="off"
          />
        </label>
        <label>
          <span>Project root</span>
          <input
            value={rootPath}
            onChange={(event) => setRootPath(event.target.value)}
            placeholder="/Users/name/Projects/repository"
            autoComplete="off"
            spellCheck={false}
          />
        </label>
        <button className="primary-button" type="submit" disabled={submitting || !name.trim() || !rootPath.trim()}>
          {submitting ? <LoaderCircle size={15} className="spin" aria-hidden="true" /> : <FolderPlus size={15} aria-hidden="true" />}
          Register project
        </button>
      </form>
    </section>
  );
}
