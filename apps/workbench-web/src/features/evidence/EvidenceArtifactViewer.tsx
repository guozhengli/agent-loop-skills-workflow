import { Braces, FileText } from "lucide-react";

import type { TaskEvidenceArtifact } from "../../api/client";

export function EvidenceArtifactViewer({ artifact }: { artifact: TaskEvidenceArtifact | null }) {
  if (!artifact) {
    return <p className="evidence-inspector-empty">Select an artifact to inspect its content.</p>;
  }
  const safe = isSafeArtifactPath(artifact.path) && artifact.integrity !== "invalid_path";
  const json = safe && (artifact.path.endsWith(".json") || artifact.kind.endsWith("_json"));
  const path = safe ? artifact.path : "Invalid artifact path";
  return (
    <section className="evidence-artifact-viewer" aria-label="Selected artifact">
      <header>
        {json ? <Braces size={14} aria-hidden="true" /> : <FileText size={14} aria-hidden="true" />}
        <code>{path}</code>
        {artifact.content_truncated && <span>Truncated</span>}
      </header>
      {safe && artifact.content ? (
        <pre><code>{formatContent(artifact.content, json)}</code></pre>
      ) : (
        <p>Content unavailable for {artifact.integrity.replaceAll("_", " ")} artifact.</p>
      )}
    </section>
  );
}

export function isSafeArtifactPath(path: string) {
  const parts = path.split("/");
  return parts.length >= 3 &&
    parts[0] === ".ai-dev" &&
    ["evidence", "changes", "acceptance", "knowledge"].includes(parts[1]) &&
    parts.slice(2).every((part) => Boolean(part) && part !== "." && part !== ".." && !part.includes("\\"));
}

function formatContent(content: string, json: boolean) {
  if (!json) return content;
  try {
    return JSON.stringify(JSON.parse(content), null, 2);
  } catch {
    return content;
  }
}
