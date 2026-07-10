import { FileCheck2, FileText, Fingerprint } from "lucide-react";
import { useEffect, useState } from "react";
import type { SourceOfTruthView } from "../../api/client";

export function SourceOfTruthPanel({ source }: { source: SourceOfTruthView }) {
  const [selectedFile, setSelectedFile] = useState(source.files[0]?.name ?? "");

  useEffect(() => {
    if (!source.files.some((file) => file.name === selectedFile)) {
      setSelectedFile(source.files[0]?.name ?? "");
    }
  }, [selectedFile, source]);

  const activeFile = source.files.find((file) => file.name === selectedFile) ?? source.files[0];

  return (
    <section className="source-panel" aria-label="Source of Truth files">
      <div className="source-panel-head">
        <div>
          <span className="thread-kicker">Source of Truth</span>
          <strong>{source.mode === "frozen" ? `Snapshot v${source.snapshot?.version}` : "Demand draft"}</strong>
        </div>
        <span className={`source-mode ${source.mode}`}>
          {source.mode === "frozen" ? <FileCheck2 size={13} aria-hidden="true" /> : <FileText size={13} aria-hidden="true" />}
          {source.mode}
        </span>
      </div>

      {source.snapshot && (
        <div className="source-binding">
          <Fingerprint size={13} aria-hidden="true" />
          <span>{source.snapshot.id}</span>
          <code>{shortHash(source.snapshot.content_hash)}</code>
        </div>
      )}

      <div className="source-file-tabs" role="tablist" aria-label="Source files">
        {source.files.map((file) => (
          <button
            key={file.name}
            type="button"
            role="tab"
            aria-selected={file.name === activeFile?.name}
            className={file.name === activeFile?.name ? "active" : ""}
            onClick={() => setSelectedFile(file.name)}
          >
            <FileText size={12} aria-hidden="true" />
            {file.name}
          </button>
        ))}
      </div>

      {activeFile ? (
        <div className="source-preview">
          <div className="source-path">{activeFile.path}</div>
          <pre><code>{activeFile.content}</code></pre>
        </div>
      ) : (
        <p className="inspector-empty">No Source of Truth files are available.</p>
      )}
    </section>
  );
}

function shortHash(hash: string) {
  return hash.length > 14 ? `${hash.slice(0, 8)}...${hash.slice(-6)}` : hash;
}
