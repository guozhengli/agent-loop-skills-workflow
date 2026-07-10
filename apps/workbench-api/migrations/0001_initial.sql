PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS projects (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  root_path TEXT NOT NULL,
  ai_dev_path TEXT NOT NULL,
  status TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS system_loop_policies (
  policy_id TEXT NOT NULL,
  version TEXT NOT NULL,
  content_hash TEXT NOT NULL,
  definition_json TEXT NOT NULL,
  contract_path TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'active',
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  PRIMARY KEY (policy_id, version, content_hash)
);

CREATE TABLE IF NOT EXISTS project_policy_acknowledgements (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  policy_id TEXT NOT NULL,
  policy_version TEXT NOT NULL,
  policy_hash TEXT NOT NULL,
  acknowledged_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  UNIQUE (project_id, policy_id, policy_version, policy_hash),
  FOREIGN KEY (policy_id, policy_version, policy_hash)
    REFERENCES system_loop_policies(policy_id, version, content_hash)
    ON DELETE RESTRICT
);

CREATE TABLE IF NOT EXISTS demands (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  title TEXT NOT NULL,
  raw_text TEXT NOT NULL,
  status TEXT NOT NULL,
  is_current INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE UNIQUE INDEX IF NOT EXISTS one_current_demand_per_project
ON demands(project_id)
WHERE is_current = 1;

CREATE UNIQUE INDEX IF NOT EXISTS one_executing_demand_per_project
ON demands(project_id)
WHERE status = 'executing';

CREATE TABLE IF NOT EXISTS discovery_sessions (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  demand_id TEXT NOT NULL REFERENCES demands(id) ON DELETE CASCADE,
  policy_id TEXT NOT NULL,
  policy_version TEXT NOT NULL,
  policy_hash TEXT NOT NULL,
  acknowledgement_id TEXT NOT NULL REFERENCES project_policy_acknowledgements(id) ON DELETE RESTRICT,
  status TEXT NOT NULL,
  resume_status TEXT,
  no_progress_count INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  completed_at TEXT,
  FOREIGN KEY (policy_id, policy_version, policy_hash)
    REFERENCES system_loop_policies(policy_id, version, content_hash)
    ON DELETE RESTRICT
);

CREATE UNIQUE INDEX IF NOT EXISTS one_active_discovery_session_per_demand
ON discovery_sessions(demand_id)
WHERE status NOT IN ('completed', 'cancelled', 'policy_violation');

CREATE TABLE IF NOT EXISTS discovery_domain_statuses (
  session_id TEXT NOT NULL REFERENCES discovery_sessions(id) ON DELETE CASCADE,
  domain TEXT NOT NULL,
  status TEXT NOT NULL,
  reason TEXT,
  focused_attempts INTEGER NOT NULL DEFAULT 0,
  updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  PRIMARY KEY (session_id, domain)
);

CREATE TABLE IF NOT EXISTS discovery_readiness_gates (
  session_id TEXT NOT NULL REFERENCES discovery_sessions(id) ON DELETE CASCADE,
  gate TEXT NOT NULL,
  passed INTEGER NOT NULL DEFAULT 0,
  evidence_summary TEXT,
  updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  PRIMARY KEY (session_id, gate)
);

CREATE TABLE IF NOT EXISTS discovery_interactions (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL REFERENCES discovery_sessions(id) ON DELETE CASCADE,
  sequence INTEGER NOT NULL,
  interaction_type TEXT NOT NULL,
  domain TEXT,
  body_json TEXT NOT NULL,
  made_progress INTEGER NOT NULL,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  UNIQUE (session_id, sequence)
);

CREATE TABLE IF NOT EXISTS confirmation_records (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  demand_id TEXT NOT NULL REFERENCES demands(id) ON DELETE CASCADE,
  session_id TEXT NOT NULL REFERENCES discovery_sessions(id) ON DELETE CASCADE,
  checkpoint TEXT NOT NULL,
  subject_type TEXT NOT NULL,
  subject_id TEXT NOT NULL,
  subject_hash TEXT NOT NULL,
  confirmed_by TEXT NOT NULL,
  confirmed_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE INDEX IF NOT EXISTS confirmation_records_by_session_checkpoint
ON confirmation_records(session_id, checkpoint, confirmed_at);

CREATE TABLE IF NOT EXISTS source_of_truth_snapshots (
  id TEXT PRIMARY KEY,
  demand_id TEXT NOT NULL REFERENCES demands(id) ON DELETE CASCADE,
  parent_snapshot_id TEXT REFERENCES source_of_truth_snapshots(id) ON DELETE RESTRICT,
  discovery_session_id TEXT REFERENCES discovery_sessions(id) ON DELETE RESTRICT,
  policy_id TEXT NOT NULL DEFAULT '',
  policy_version TEXT NOT NULL DEFAULT '',
  policy_hash TEXT NOT NULL DEFAULT '',
  version INTEGER NOT NULL,
  status TEXT NOT NULL,
  manifest_path TEXT NOT NULL DEFAULT '',
  content_hash TEXT NOT NULL,
  project_sot_path TEXT NOT NULL,
  prd_path TEXT NOT NULL,
  architecture_path TEXT NOT NULL,
  ui_spec_path TEXT NOT NULL,
  test_plan_path TEXT NOT NULL,
  acceptance_path TEXT NOT NULL,
  decision_boundary_path TEXT NOT NULL DEFAULT '',
  confirmation_id TEXT REFERENCES confirmation_records(id) ON DELETE RESTRICT,
  summary TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  confirmed_at TEXT
);

CREATE UNIQUE INDEX IF NOT EXISTS one_current_snapshot_per_demand
ON source_of_truth_snapshots(demand_id)
WHERE status = 'current';

CREATE TABLE IF NOT EXISTS delivery_plans (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL UNIQUE REFERENCES discovery_sessions(id) ON DELETE CASCADE,
  demand_id TEXT NOT NULL REFERENCES demands(id) ON DELETE CASCADE,
  source_snapshot_id TEXT NOT NULL REFERENCES source_of_truth_snapshots(id) ON DELETE RESTRICT,
  content_hash TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'draft',
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS user_stories (
  id TEXT PRIMARY KEY,
  demand_id TEXT NOT NULL REFERENCES demands(id) ON DELETE CASCADE,
  delivery_plan_id TEXT REFERENCES delivery_plans(id) ON DELETE CASCADE,
  source_snapshot_id TEXT NOT NULL REFERENCES source_of_truth_snapshots(id) ON DELETE RESTRICT,
  title TEXT NOT NULL,
  body TEXT NOT NULL,
  status TEXT NOT NULL,
  acceptance_criteria_json TEXT NOT NULL DEFAULT '[]',
  sort_order INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS internal_tasks (
  id TEXT PRIMARY KEY,
  story_id TEXT NOT NULL REFERENCES user_stories(id) ON DELETE CASCADE,
  demand_id TEXT NOT NULL REFERENCES demands(id) ON DELETE CASCADE,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  delivery_plan_id TEXT REFERENCES delivery_plans(id) ON DELETE CASCADE,
  source_snapshot_id TEXT NOT NULL REFERENCES source_of_truth_snapshots(id) ON DELETE RESTRICT,
  loop_contract_id TEXT,
  title TEXT NOT NULL,
  body TEXT NOT NULL,
  status TEXT NOT NULL,
  task_context_path TEXT,
  task_context_hash TEXT NOT NULL,
  planned_contract_goal TEXT,
  sort_order INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS loop_contracts (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  demand_id TEXT NOT NULL REFERENCES demands(id) ON DELETE CASCADE,
  task_id TEXT NOT NULL REFERENCES internal_tasks(id) ON DELETE CASCADE,
  source_snapshot_id TEXT NOT NULL REFERENCES source_of_truth_snapshots(id) ON DELETE RESTRICT,
  source_snapshot_hash TEXT NOT NULL,
  task_context_hash TEXT NOT NULL,
  version INTEGER NOT NULL,
  status TEXT NOT NULL,
  loop_type TEXT NOT NULL,
  goal TEXT NOT NULL,
  inputs_json TEXT NOT NULL DEFAULT '[]',
  allowed_actions_json TEXT NOT NULL DEFAULT '[]',
  forbidden_actions_json TEXT NOT NULL DEFAULT '[]',
  success_criteria_json TEXT NOT NULL DEFAULT '[]',
  stop_conditions_json TEXT NOT NULL DEFAULT '[]',
  violation_conditions_json TEXT NOT NULL DEFAULT '[]',
  retry_policy_json TEXT NOT NULL DEFAULT '{}',
  human_decision_points_json TEXT NOT NULL DEFAULT '[]',
  evidence_required_json TEXT NOT NULL DEFAULT '[]',
  downstream_effects_json TEXT NOT NULL DEFAULT '[]',
  decision_boundary_json TEXT NOT NULL DEFAULT '{}',
  max_attempts INTEGER NOT NULL DEFAULT 3,
  max_wall_clock_seconds INTEGER NOT NULL DEFAULT 3600,
  no_progress_attempts INTEGER NOT NULL DEFAULT 3,
  command_timeout_seconds INTEGER NOT NULL DEFAULT 300,
  max_output_bytes INTEGER NOT NULL DEFAULT 1048576,
  max_agent_turns INTEGER NOT NULL DEFAULT 20,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  confirmed_at TEXT
);

CREATE TABLE IF NOT EXISTS runs (
  id TEXT PRIMARY KEY,
  task_id TEXT NOT NULL REFERENCES internal_tasks(id) ON DELETE CASCADE,
  loop_contract_id TEXT NOT NULL REFERENCES loop_contracts(id) ON DELETE RESTRICT,
  source_snapshot_id TEXT NOT NULL REFERENCES source_of_truth_snapshots(id) ON DELETE RESTRICT,
  source_snapshot_hash TEXT NOT NULL,
  task_context_hash TEXT NOT NULL,
  adapter_kind TEXT NOT NULL,
  status TEXT NOT NULL,
  attempt INTEGER NOT NULL,
  started_at TEXT,
  finished_at TEXT,
  exit_code INTEGER,
  summary TEXT,
  stop_reason TEXT,
  token_usage_json TEXT NOT NULL DEFAULT '{}',
  metadata_json TEXT NOT NULL DEFAULT '{}'
);

CREATE TABLE IF NOT EXISTS run_events (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL,
  event_type TEXT NOT NULL,
  payload_json TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS discovery_evidence (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL REFERENCES discovery_sessions(id) ON DELETE CASCADE,
  kind TEXT NOT NULL,
  summary TEXT NOT NULL,
  metadata_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS evidence_items (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  demand_id TEXT NOT NULL REFERENCES demands(id) ON DELETE CASCADE,
  task_id TEXT NOT NULL REFERENCES internal_tasks(id) ON DELETE CASCADE,
  run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
  kind TEXT NOT NULL,
  title TEXT NOT NULL,
  status TEXT NOT NULL,
  command TEXT,
  artifact_path TEXT,
  summary TEXT,
  metadata_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS decisions (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  demand_id TEXT NOT NULL REFERENCES demands(id) ON DELETE CASCADE,
  discovery_session_id TEXT REFERENCES discovery_sessions(id) ON DELETE CASCADE,
  task_id TEXT,
  run_id TEXT,
  status TEXT NOT NULL,
  reason TEXT NOT NULL,
  question TEXT NOT NULL,
  options_json TEXT NOT NULL DEFAULT '[]',
  resolution TEXT,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  resolved_at TEXT
);

CREATE TABLE IF NOT EXISTS comments (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  demand_id TEXT,
  task_id TEXT,
  run_id TEXT,
  parent_id TEXT,
  author_kind TEXT NOT NULL,
  body TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS change_summaries (
  id TEXT PRIMARY KEY,
  task_id TEXT NOT NULL REFERENCES internal_tasks(id) ON DELETE CASCADE,
  run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
  summary_path TEXT NOT NULL,
  status TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS knowledge_candidates (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  demand_id TEXT,
  task_id TEXT,
  title TEXT NOT NULL,
  body TEXT NOT NULL,
  status TEXT NOT NULL,
  source_kind TEXT NOT NULL,
  usage_count INTEGER NOT NULL DEFAULT 0,
  metadata_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS feedback (
  id TEXT PRIMARY KEY,
  knowledge_candidate_id TEXT NOT NULL REFERENCES knowledge_candidates(id) ON DELETE CASCADE,
  value INTEGER NOT NULL,
  note TEXT,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS ui_state (
  key TEXT PRIMARY KEY,
  value_json TEXT NOT NULL,
  updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS agent_adapters (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  display_name TEXT NOT NULL,
  enabled INTEGER NOT NULL DEFAULT 1,
  config_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
