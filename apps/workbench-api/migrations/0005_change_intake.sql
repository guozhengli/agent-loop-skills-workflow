PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS system_policy_presentations (
  policy_id TEXT NOT NULL,
  policy_version TEXT NOT NULL,
  policy_hash TEXT NOT NULL,
  locale TEXT NOT NULL,
  presentation_version TEXT NOT NULL,
  presentation_hash TEXT NOT NULL,
  sections_json TEXT NOT NULL,
  artifact_path TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  UNIQUE (
    policy_id, policy_version, policy_hash, locale, presentation_version, presentation_hash
  ),
  FOREIGN KEY (policy_id, policy_version, policy_hash)
    REFERENCES system_loop_policies(policy_id, version, content_hash)
    ON DELETE RESTRICT
);

CREATE TABLE IF NOT EXISTS project_policy_presentation_acknowledgements (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  policy_id TEXT NOT NULL,
  policy_version TEXT NOT NULL,
  policy_hash TEXT NOT NULL,
  locale TEXT NOT NULL,
  presentation_version TEXT NOT NULL,
  presentation_hash TEXT NOT NULL,
  acknowledged_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  UNIQUE (
    project_id, policy_id, policy_version, policy_hash, locale, presentation_version,
    presentation_hash
  ),
  FOREIGN KEY (
    policy_id, policy_version, policy_hash, locale, presentation_version, presentation_hash
  ) REFERENCES system_policy_presentations(
    policy_id, policy_version, policy_hash, locale, presentation_version, presentation_hash
  ) ON DELETE RESTRICT
);

CREATE TABLE IF NOT EXISTS change_intake_sessions (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE RESTRICT,
  demand_id TEXT NOT NULL REFERENCES demands(id) ON DELETE RESTRICT,
  acceptance_id TEXT NOT NULL REFERENCES acceptance_records(id) ON DELETE RESTRICT,
  run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE RESTRICT,
  task_id TEXT NOT NULL REFERENCES internal_tasks(id) ON DELETE RESTRICT,
  loop_contract_id TEXT NOT NULL REFERENCES loop_contracts(id) ON DELETE RESTRICT,
  source_snapshot_id TEXT NOT NULL REFERENCES source_of_truth_snapshots(id) ON DELETE RESTRICT,
  restarts_session_id TEXT REFERENCES change_intake_sessions(id) ON DELETE RESTRICT,
  policy_id TEXT NOT NULL,
  policy_version TEXT NOT NULL,
  policy_hash TEXT NOT NULL,
  policy_acknowledgement_id TEXT NOT NULL
    REFERENCES project_policy_acknowledgements(id) ON DELETE RESTRICT,
  presentation_locale TEXT NOT NULL,
  presentation_version TEXT NOT NULL,
  presentation_hash TEXT NOT NULL,
  presentation_acknowledgement_id TEXT NOT NULL
    REFERENCES project_policy_presentation_acknowledgements(id) ON DELETE RESTRICT,
  status TEXT NOT NULL CHECK (status IN (
    'created', 'clarifying', 'assessing', 'awaiting_route_confirmation', 'materializing',
    'materialization_failed', 'completed', 'blocked', 'paused', 'cancelled',
    'policy_violation'
  )),
  resume_status TEXT CHECK (resume_status IS NULL OR resume_status IN (
    'clarifying', 'assessing', 'awaiting_route_confirmation', 'blocked'
  )),
  stage TEXT NOT NULL CHECK (stage IN (
    'load_context', 'clarify_intent', 'assess_impact', 'recommend_route',
    'user_confirmation', 'materialize', 'finalize_record'
  )),
  context_hash TEXT NOT NULL,
  clarification_json TEXT NOT NULL DEFAULT '{}',
  current_proposal_id TEXT,
  selected_route TEXT CHECK (selected_route IS NULL OR selected_route IN (
    'implementation_correction', 'current_demand_change', 'backlog', 'new_demand'
  )),
  current_delivery_disposition TEXT CHECK (
    current_delivery_disposition IS NULL OR current_delivery_disposition IN (
      'requires_correction', 'close_unaccepted'
    )
  ),
  blocked_reason TEXT,
  state_revision INTEGER NOT NULL DEFAULT 0 CHECK (state_revision >= 0),
  draft_path TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  completed_at TEXT,
  FOREIGN KEY (policy_id, policy_version, policy_hash)
    REFERENCES system_loop_policies(policy_id, version, content_hash)
    ON DELETE RESTRICT,
  FOREIGN KEY (
    policy_id, policy_version, policy_hash, presentation_locale, presentation_version,
    presentation_hash
  ) REFERENCES system_policy_presentations(
    policy_id, policy_version, policy_hash, locale, presentation_version, presentation_hash
  ) ON DELETE RESTRICT,
  FOREIGN KEY (current_proposal_id)
    REFERENCES change_intake_proposals(id) ON DELETE RESTRICT
);

CREATE UNIQUE INDEX IF NOT EXISTS one_active_change_intake_per_demand
ON change_intake_sessions(demand_id)
WHERE status IN (
  'created', 'clarifying', 'assessing', 'awaiting_route_confirmation', 'materializing',
  'materialization_failed', 'blocked', 'paused'
);

CREATE UNIQUE INDEX IF NOT EXISTS one_active_change_intake_per_acceptance
ON change_intake_sessions(acceptance_id)
WHERE status IN (
  'created', 'clarifying', 'assessing', 'awaiting_route_confirmation', 'materializing',
  'materialization_failed', 'blocked', 'paused'
);

CREATE TABLE IF NOT EXISTS change_intake_interactions (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL REFERENCES change_intake_sessions(id) ON DELETE CASCADE,
  sequence INTEGER NOT NULL CHECK (sequence >= 0),
  interaction_type TEXT NOT NULL,
  body_json TEXT NOT NULL,
  made_progress INTEGER NOT NULL CHECK (made_progress IN (0, 1)),
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  UNIQUE (session_id, sequence)
);

CREATE TABLE IF NOT EXISTS change_intake_proposals (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL REFERENCES change_intake_sessions(id) ON DELETE CASCADE,
  sequence INTEGER NOT NULL CHECK (sequence >= 0),
  advisor_kind TEXT NOT NULL,
  context_hash TEXT NOT NULL,
  recommended_route TEXT NOT NULL CHECK (recommended_route IN (
    'implementation_correction', 'current_demand_change', 'backlog', 'new_demand'
  )),
  summary TEXT NOT NULL,
  rationale TEXT NOT NULL,
  impact_json TEXT NOT NULL,
  preserved_items_json TEXT NOT NULL,
  changed_items_json TEXT NOT NULL,
  route_blueprints_json TEXT NOT NULL,
  missing_questions_json TEXT NOT NULL,
  proposal_hash TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  UNIQUE (session_id, sequence)
);

CREATE TABLE IF NOT EXISTS change_intake_confirmations (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL UNIQUE REFERENCES change_intake_sessions(id) ON DELETE RESTRICT,
  proposal_id TEXT NOT NULL REFERENCES change_intake_proposals(id) ON DELETE RESTRICT,
  proposal_hash TEXT NOT NULL,
  recommended_route TEXT NOT NULL CHECK (recommended_route IN (
    'implementation_correction', 'current_demand_change', 'backlog', 'new_demand'
  )),
  selected_route TEXT NOT NULL CHECK (selected_route IN (
    'implementation_correction', 'current_demand_change', 'backlog', 'new_demand'
  )),
  override_reason TEXT,
  current_delivery_disposition TEXT CHECK (
    current_delivery_disposition IS NULL OR current_delivery_disposition IN (
      'requires_correction', 'close_unaccepted'
    )
  ),
  selected_blueprint_json TEXT NOT NULL,
  subject_hash TEXT NOT NULL,
  confirmed_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS change_intake_materialization_intents (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL UNIQUE REFERENCES change_intake_sessions(id) ON DELETE RESTRICT,
  confirmation_id TEXT NOT NULL
    REFERENCES change_intake_confirmations(id) ON DELETE RESTRICT,
  subject_hash TEXT NOT NULL,
  route TEXT NOT NULL CHECK (route IN (
    'implementation_correction', 'current_demand_change', 'backlog', 'new_demand'
  )),
  expected_state_json TEXT NOT NULL,
  output_ids_json TEXT NOT NULL,
  projection_json TEXT NOT NULL,
  owned_paths_json TEXT NOT NULL,
  installed_hashes_json TEXT,
  status TEXT NOT NULL CHECK (status IN ('prepared', 'files_installed', 'committed', 'failed')),
  owner_token TEXT,
  lease_expires_at TEXT,
  state_revision INTEGER NOT NULL DEFAULT 0 CHECK (state_revision >= 0),
  failure_reason TEXT,
  attempt_count INTEGER NOT NULL DEFAULT 0 CHECK (attempt_count >= 0),
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS change_intake_records (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL UNIQUE REFERENCES change_intake_sessions(id) ON DELETE RESTRICT,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE RESTRICT,
  demand_id TEXT NOT NULL REFERENCES demands(id) ON DELETE RESTRICT,
  acceptance_id TEXT NOT NULL UNIQUE REFERENCES acceptance_records(id) ON DELETE RESTRICT,
  confirmation_id TEXT NOT NULL UNIQUE
    REFERENCES change_intake_confirmations(id) ON DELETE RESTRICT,
  selected_route TEXT NOT NULL CHECK (selected_route IN (
    'implementation_correction', 'current_demand_change', 'backlog', 'new_demand'
  )),
  current_delivery_disposition TEXT CHECK (
    current_delivery_disposition IS NULL OR current_delivery_disposition IN (
      'requires_correction', 'close_unaccepted'
    )
  ),
  proposal_hash TEXT NOT NULL,
  context_hash TEXT NOT NULL,
  output_refs_json TEXT NOT NULL,
  presentation_locale TEXT NOT NULL,
  presentation_version TEXT NOT NULL,
  presentation_hash TEXT NOT NULL,
  presentation_acknowledgement_id TEXT NOT NULL
    REFERENCES project_policy_presentation_acknowledgements(id) ON DELETE RESTRICT,
  record_path TEXT NOT NULL,
  record_hash TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
