import { LoaderCircle, ThumbsDown, ThumbsUp } from "lucide-react";
import { useEffect, useRef, useState } from "react";

import {
  WorkbenchApiError,
  type KnowledgeCandidate,
  type KnowledgeFeedback,
  type KnowledgeFeedbackResult
} from "../../api/client";
import { statusLabel } from "../../localization/statusLabels";
import { localizedRequestError } from "../../localization/zh-CN";

export function KnowledgeCandidateCard({ candidate, feedback, onFeedback }: {
  candidate: KnowledgeCandidate;
  feedback: KnowledgeFeedback | null;
  onFeedback: (candidateId: string, value: -1 | 1, note?: string) => Promise<KnowledgeFeedbackResult>;
}) {
  const [recorded, setRecorded] = useState(feedback);
  const [status, setStatus] = useState(candidate.status);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const candidateRef = useRef(candidate.id);
  const requestRef = useRef<symbol | null>(null);
  candidateRef.current = candidate.id;
  useEffect(() => {
    setRecorded(feedback);
    setStatus(candidate.status);
    requestRef.current = null;
    setSubmitting(false);
    setError(null);
  }, [candidate.id, feedback]);
  return (
    <section className={`knowledge-candidate-card ${candidate.status}`} aria-label="知识候选">
      <header><strong>{candidate.title}</strong><span>{statusLabel(status)}</span></header>
      <p>{candidate.body}</p>
      {recorded ? (
        <div className="knowledge-feedback-record">
          {recorded.value === 1 ? <ThumbsUp size={14} /> : <ThumbsDown size={14} />}
          <strong>{recorded.value === 1 ? "有帮助" : "无帮助"}</strong>
        </div>
      ) : (
        <div className="knowledge-feedback-actions">
          {submitting && <LoaderCircle size={14} className="spin" aria-label="正在记录反馈" />}
          <button type="button" title="标记为有帮助" aria-label="标记为有帮助" disabled={submitting} onClick={() => void submit(1)}><ThumbsUp size={14} /></button>
          <button type="button" title="标记为无帮助" aria-label="标记为无帮助" disabled={submitting} onClick={() => void submit(-1)}><ThumbsDown size={14} /></button>
        </div>
      )}
      {error && <p role="alert">{error}</p>}
    </section>
  );

  async function submit(value: -1 | 1) {
    if (requestRef.current) return;
    const operation = Symbol("knowledge-feedback");
    const candidateId = candidate.id;
    requestRef.current = operation;
    setSubmitting(true);
    setError(null);
    try {
      const result = await onFeedback(candidate.id, value, undefined);
      if (candidateRef.current === candidateId && requestRef.current === operation) {
        setRecorded(result.feedback);
        setStatus(result.candidate.status);
      }
    } catch (cause) {
      if (candidateRef.current === candidateId && requestRef.current === operation) {
        setError(cause instanceof WorkbenchApiError
          ? localizedRequestError(cause.status)
          : "知识反馈提交失败");
      }
    } finally {
      if (requestRef.current === operation) requestRef.current = null;
      if (candidateRef.current === candidateId) setSubmitting(false);
    }
  }
}
