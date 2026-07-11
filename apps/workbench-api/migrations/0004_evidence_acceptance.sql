PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS acceptance_write_intents (
  id TEXT PRIMARY KEY,
  acceptance_id TEXT NOT NULL,
  knowledge_candidate_id TEXT,
  run_id TEXT NOT NULL UNIQUE REFERENCES runs(id) ON DELETE CASCADE,
  decision_json TEXT NOT NULL,
  expected_state_json TEXT NOT NULL,
  projection_json TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('prepared', 'failed')),
  failure_reason TEXT,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS acceptance_records (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  demand_id TEXT NOT NULL REFERENCES demands(id) ON DELETE CASCADE,
  task_id TEXT NOT NULL REFERENCES internal_tasks(id) ON DELETE CASCADE,
  run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE RESTRICT,
  policy_id TEXT NOT NULL,
  policy_version TEXT NOT NULL,
  policy_hash TEXT NOT NULL,
  policy_acknowledgement_id TEXT NOT NULL REFERENCES project_policy_acknowledgements(id) ON DELETE RESTRICT,
  decision TEXT NOT NULL CHECK (decision IN ('accepted', 'change_requested')),
  reason TEXT,
  source_snapshot_id TEXT NOT NULL REFERENCES source_of_truth_snapshots(id) ON DELETE RESTRICT,
  source_snapshot_hash TEXT NOT NULL,
  task_context_hash TEXT NOT NULL,
  loop_contract_id TEXT NOT NULL REFERENCES loop_contracts(id) ON DELETE RESTRICT,
  loop_contract_hash TEXT NOT NULL,
  evidence_manifest_hash TEXT NOT NULL,
  change_summary_hash TEXT NOT NULL,
  reviewer_result_hash TEXT NOT NULL,
  knowledge_candidate_id TEXT REFERENCES knowledge_candidates(id) ON DELETE RESTRICT,
  record_path TEXT NOT NULL,
  record_hash TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  FOREIGN KEY (policy_id, policy_version, policy_hash)
    REFERENCES system_loop_policies(policy_id, version, content_hash)
    ON DELETE RESTRICT
);

DELETE FROM run_events
WHERE id NOT IN (
  SELECT MIN(id)
  FROM run_events
  GROUP BY run_id, seq
);

DELETE FROM feedback
WHERE rowid NOT IN (
  SELECT MIN(rowid)
  FROM feedback
  GROUP BY knowledge_candidate_id
);

DELETE FROM change_summaries
WHERE rowid NOT IN (
  SELECT MIN(rowid)
  FROM change_summaries
  GROUP BY run_id
);

CREATE UNIQUE INDEX IF NOT EXISTS one_acceptance_per_run
ON acceptance_records(run_id);

CREATE UNIQUE INDEX IF NOT EXISTS one_feedback_per_candidate
ON feedback(knowledge_candidate_id);

CREATE UNIQUE INDEX IF NOT EXISTS run_event_sequence
ON run_events(run_id, seq);

CREATE UNIQUE INDEX IF NOT EXISTS one_change_summary_per_run
ON change_summaries(run_id);

CREATE INDEX IF NOT EXISTS runs_latest_by_task
ON runs(task_id, attempt DESC);

CREATE INDEX IF NOT EXISTS acceptance_latest_by_demand
ON acceptance_records(demand_id, created_at DESC);
