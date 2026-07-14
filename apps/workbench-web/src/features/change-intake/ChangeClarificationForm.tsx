import { useEffect, useState } from "react";
import { ArrowRight, CheckCircle2 } from "lucide-react";

import type {
  ChangeIntakeClarificationField,
  ChangeIntakeQuestion
} from "../../api/client";

interface Props {
  questions: ChangeIntakeQuestion[];
  disabled: boolean;
  onAnswer: (field: ChangeIntakeClarificationField, answer: string) => void;
  onAnalyze: () => void;
}

export function ChangeClarificationForm({ questions, disabled, onAnswer, onAnalyze }: Props) {
  const [answers, setAnswers] = useState<Record<string, string>>({});
  useEffect(() => {
    setAnswers(Object.fromEntries(questions.map((question) => [question.field, question.answer ?? ""])));
  }, [questions]);
  const complete = questions.every((question) => question.answered);

  return (
    <section className="change-work-section" aria-labelledby="change-clarification-title">
      <div className="change-section-heading">
        <div>
          <span>固定边界问题</span>
          <h2 id="change-clarification-title">先把变更目标问清楚</h2>
        </div>
        <strong>{questions.filter((question) => question.answered).length}/{questions.length}</strong>
      </div>
      <div className="change-question-grid">
        {questions.map((question, index) => (
          <label key={question.field} className="change-question-field">
            <span>
              <b>{String(index + 1).padStart(2, "0")}</b>
              {question.label}
              {question.answered && <CheckCircle2 size={13} aria-label="已回答" />}
            </span>
            <textarea
              value={answers[question.field] ?? ""}
              disabled={disabled}
              rows={3}
              onChange={(event) => setAnswers((current) => ({
                ...current,
                [question.field]: event.target.value
              }))}
              onBlur={() => {
                const answer = (answers[question.field] ?? "").trim();
                if (answer && answer !== question.answer) onAnswer(question.field, answer);
              }}
            />
          </label>
        ))}
      </div>
      <div className="change-section-actions">
        <button
          className="primary-action"
          type="button"
          disabled={!complete || disabled}
          onClick={onAnalyze}
        >
          分析变更路线 <ArrowRight size={14} aria-hidden="true" />
        </button>
      </div>
    </section>
  );
}
