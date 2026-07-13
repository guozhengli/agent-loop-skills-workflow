import { LoaderCircle, ThumbsDown, ThumbsUp } from "lucide-react";
import { useEffect, useRef, useState } from "react";

import type { KnowledgeCandidate, KnowledgeFeedback, KnowledgeFeedbackResult } from "../../api/client";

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
    <section className={`knowledge-candidate-card ${candidate.status}`} aria-label="Knowledge candidate">
      <header><strong>{candidate.title}</strong><span>{status}</span></header>
      <p>{candidate.body}</p>
      {recorded ? (
        <div className="knowledge-feedback-record">
          {recorded.value === 1 ? <ThumbsUp size={14} /> : <ThumbsDown size={14} />}
          <strong>{recorded.value === 1 ? "Useful" : "Not useful"}</strong>
        </div>
      ) : (
        <div className="knowledge-feedback-actions">
          {submitting && <LoaderCircle size={14} className="spin" aria-label="Recording feedback" />}
          <button type="button" title="Mark knowledge useful" aria-label="Mark knowledge useful" disabled={submitting} onClick={() => void submit(1)}><ThumbsUp size={14} /></button>
          <button type="button" title="Mark knowledge not useful" aria-label="Mark knowledge not useful" disabled={submitting} onClick={() => void submit(-1)}><ThumbsDown size={14} /></button>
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
        setError(cause instanceof Error ? cause.message : "Knowledge feedback failed");
      }
    } finally {
      if (requestRef.current === operation) requestRef.current = null;
      if (candidateRef.current === candidateId) setSubmitting(false);
    }
  }
}
