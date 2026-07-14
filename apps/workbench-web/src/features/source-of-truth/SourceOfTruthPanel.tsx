import { FileCheck2, FileText, Fingerprint } from "lucide-react";
import { useEffect, useState } from "react";
import type { SourceOfTruthView } from "../../api/client";
import { sourceModeLabel } from "../../localization/statusLabels";

export function SourceOfTruthPanel({ source }: { source: SourceOfTruthView }) {
  const [selectedFile, setSelectedFile] = useState(source.files[0]?.name ?? "");

  useEffect(() => {
    if (!source.files.some((file) => file.name === selectedFile)) {
      setSelectedFile(source.files[0]?.name ?? "");
    }
  }, [selectedFile, source]);

  const activeFile = source.files.find((file) => file.name === selectedFile) ?? source.files[0];

  return (
    <section className="source-panel" aria-label="事实源文件">
      <div className="source-panel-head">
        <div>
          <span className="thread-kicker">事实源</span>
          <strong>{source.mode === "frozen" ? `快照 v${source.snapshot?.version}` : "需求草稿"}</strong>
        </div>
        <span className={`source-mode ${source.mode}`}>
          {source.mode === "frozen" ? <FileCheck2 size={13} aria-hidden="true" /> : <FileText size={13} aria-hidden="true" />}
          {sourceModeLabel(source.mode)}
        </span>
      </div>

      {source.snapshot && (
        <div className="source-binding">
          <Fingerprint size={13} aria-hidden="true" />
          <span>{source.snapshot.id}</span>
          <code>{shortHash(source.snapshot.content_hash)}</code>
        </div>
      )}

      <div className="source-file-tabs" role="tablist" aria-label="事实源文件列表">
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
        <p className="inspector-empty">当前没有可用的事实源文件。</p>
      )}
    </section>
  );
}

function shortHash(hash: string) {
  return hash.length > 14 ? `${hash.slice(0, 8)}...${hash.slice(-6)}` : hash;
}
