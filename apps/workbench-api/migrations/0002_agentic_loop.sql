PRAGMA foreign_keys = ON;

UPDATE runs
SET status = 'failed',
    finished_at = COALESCE(finished_at, CURRENT_TIMESTAMP),
    stop_reason = COALESCE(stop_reason, 'superseded during agentic-loop migration')
WHERE status IN ('queued', 'preparing', 'running', 'verifying', 'reviewing')
  AND id IN (
    SELECT id FROM (
      SELECT r.id,
             ROW_NUMBER() OVER (
               PARTITION BY t.project_id ORDER BY r.attempt DESC, r.rowid DESC
             ) AS active_rank
      FROM runs r
      JOIN internal_tasks t ON t.id = r.task_id
      WHERE r.status IN ('queued', 'preparing', 'running', 'verifying', 'reviewing')
    ) ranked
    WHERE active_rank > 1
  );

CREATE UNIQUE INDEX IF NOT EXISTS one_active_run_per_task
ON runs(task_id)
WHERE status IN ('queued', 'preparing', 'running', 'verifying', 'reviewing');

CREATE TABLE IF NOT EXISTS run_iterations (
  id TEXT PRIMARY KEY,
  run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
  sequence INTEGER NOT NULL,
  status TEXT NOT NULL,
  observed_state_hash TEXT NOT NULL,
  started_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  finished_at TEXT,
  UNIQUE (run_id, sequence)
);

CREATE TABLE IF NOT EXISTS agent_proposals (
  id TEXT PRIMARY KEY,
  iteration_id TEXT NOT NULL UNIQUE REFERENCES run_iterations(id) ON DELETE CASCADE,
  goal TEXT NOT NULL,
  understanding_json TEXT NOT NULL,
  planned_steps_json TEXT NOT NULL,
  expected_files_json TEXT NOT NULL,
  requested_actions_json TEXT NOT NULL,
  verification_intent_json TEXT NOT NULL,
  uncertainty_json TEXT NOT NULL,
  contract_clauses_json TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS guard_decisions (
  id TEXT PRIMARY KEY,
  iteration_id TEXT NOT NULL UNIQUE REFERENCES run_iterations(id) ON DELETE CASCADE,
  status TEXT NOT NULL,
  authorized_actions_json TEXT NOT NULL,
  rejected_actions_json TEXT NOT NULL,
  reason_json TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS material_agent_decisions (
  id TEXT PRIMARY KEY,
  iteration_id TEXT NOT NULL REFERENCES run_iterations(id) ON DELETE CASCADE,
  decision_class TEXT NOT NULL,
  category TEXT NOT NULL,
  decision TEXT NOT NULL,
  rationale TEXT NOT NULL,
  authority_source TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS iteration_results (
  id TEXT PRIMARY KEY,
  iteration_id TEXT NOT NULL UNIQUE REFERENCES run_iterations(id) ON DELETE CASCADE,
  status TEXT NOT NULL,
  observed_state_hash TEXT NOT NULL,
  changed_files_json TEXT NOT NULL,
  summary TEXT NOT NULL,
  change_summary TEXT NOT NULL DEFAULT '',
  completion_recommended INTEGER NOT NULL DEFAULT 0,
  output_bytes INTEGER NOT NULL DEFAULT 0,
  agent_turns INTEGER NOT NULL DEFAULT 0,
  wall_clock_seconds INTEGER NOT NULL DEFAULT 0,
  max_command_seconds INTEGER NOT NULL DEFAULT 0,
  metadata_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS verification_results (
  id TEXT PRIMARY KEY,
  iteration_id TEXT NOT NULL UNIQUE REFERENCES run_iterations(id) ON DELETE CASCADE,
  status TEXT NOT NULL,
  failure_class TEXT,
  summary TEXT NOT NULL,
  evidence_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS reviewer_results (
  id TEXT PRIMARY KEY,
  iteration_id TEXT NOT NULL UNIQUE REFERENCES run_iterations(id) ON DELETE CASCADE,
  status TEXT NOT NULL,
  findings_json TEXT NOT NULL,
  summary TEXT NOT NULL,
  criterion_results_json TEXT NOT NULL DEFAULT '{}',
  evidence_results_json TEXT NOT NULL DEFAULT '{}',
  source_snapshot_id TEXT NOT NULL REFERENCES source_of_truth_snapshots(id) ON DELETE RESTRICT,
  source_snapshot_hash TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS progress_evaluations (
  id TEXT PRIMARY KEY,
  iteration_id TEXT NOT NULL UNIQUE REFERENCES run_iterations(id) ON DELETE CASCADE,
  progress_status TEXT NOT NULL,
  signals_json TEXT NOT NULL,
  no_progress_class TEXT,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS coordinator_dispositions (
  id TEXT PRIMARY KEY,
  iteration_id TEXT NOT NULL UNIQUE REFERENCES run_iterations(id) ON DELETE CASCADE,
  disposition TEXT NOT NULL,
  reason_json TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
