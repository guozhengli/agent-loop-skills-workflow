import { Braces, FileText } from "lucide-react";

import type { TaskEvidenceArtifact } from "../../api/client";
import { integrityStatusLabel } from "../../localization/statusLabels";

export function EvidenceArtifactViewer({ artifact }: { artifact: TaskEvidenceArtifact | null }) {
  if (!artifact) {
    return <p className="evidence-inspector-empty">选择一个产物以查看内容。</p>;
  }
  const safe = isSafeArtifactPath(artifact.path) && artifact.integrity !== "invalid_path";
  const json = safe && (artifact.path.endsWith(".json") || artifact.kind.endsWith("_json"));
  const path = safe ? artifact.path : "无效的产物路径";
  return (
    <section className="evidence-artifact-viewer" aria-label="已选择的产物">
      <header>
        {json ? <Braces size={14} aria-hidden="true" /> : <FileText size={14} aria-hidden="true" />}
        <code>{path}</code>
        {artifact.content_truncated && <span>内容已截断</span>}
      </header>
      {safe && artifact.content ? (
        <pre><code>{formatContent(artifact.content, json)}</code></pre>
      ) : (
        <p>无法查看完整性状态为“{integrityStatusLabel(artifact.integrity)}”的产物内容。</p>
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
