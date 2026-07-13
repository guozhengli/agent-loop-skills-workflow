# Evidence and Acceptance Vertical Slice Implementation Plan

> **For agentic workers:** REQUIRED: Use superpowers:subagent-driven-development (if subagents available) or superpowers:executing-plans to implement this plan. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 把已确认的 Task Loop Contract 接到一个后台运行的 Codex Maker、独立只读 Codex Checker、持久化 Evidence、显式 Accept / Request changes 和一条可反馈 Knowledge Candidate，完成第一个 backend-only MVP 闭环。

**Architecture:** Axum 通过 `TaskExecutionRuntime` 在 `spawn_blocking` 中驱动现有同步 `LoopCoordinator`，SQLite 继续作为运行时事实源，`.ai-dev/` 保存可校验的审计投影。Maker、Verification Runner、Checker 分权运行；只有 Coordinator 在最终 Evidence 完整后可标记 Task passed，只有用户在确认固定 `system.acceptance@1` 后可接受或退回修改。

**Tech Stack:** Rust 2021, Axum 0.7, Tokio, rusqlite/SQLite, serde, SHA-256, Codex CLI, React 19, TypeScript, Vite 7, Vitest, Testing Library, fetch-based SSE.

**Authoritative spec:** `docs/superpowers/specs/2026-07-11-evidence-acceptance-vertical-slice-design.md`

**Execution rules:**

- 每个任务先使用 `@superpowers:test-driven-development` 写失败测试，再写最小实现。
- 读取配置或写启动说明前使用 `@personal-env-secret-guard`；不得读取 `.env` 内容或把 token 写进命令、文档、fixture。
- 修改 Coordinator、权限、持久化、恢复或状态迁移时使用 `@karpathy-guidelines`，只做服务于本切片的局部重构。
- 每个 Task 完成后运行该 Task 的定向测试并单独 commit；每个 Chunk 结束后运行对应子系统全量回归。
- 自动化测试必须使用 scripted runtime 或 fake Codex executable，不依赖真实凭据、网络或模型调用。
- 第一条真实闭环使用 backend-only fixture；UI-changing task 仍因 browser verification pending 而不能 passed。
- 不实现 `system.change-intake@1`、真实 browser automation、并行 run、Claude Adapter、CI/CD 或部署。

---

## Chunk 1: Fixed Acceptance Control Plane and Durable Primitives

### Task 1: Package and Register `system.acceptance@1`

**Files:**

- Create: `docs/contracts/ACCEPTANCE_LOOP_CONTRACT_V1.json`
- Create: `docs/contracts/ACCEPTANCE_LOOP_CONTRACT_V1.md`
- Create: `apps/workbench-api/src/policies/acceptance.rs`
- Create: `apps/workbench-api/src/policies/registry.rs`
- Modify: `apps/workbench-api/src/policies/mod.rs`
- Modify: `apps/workbench-api/src/app.rs`
- Modify: `apps/workbench-api/src/routes/policies.rs`
- Modify: `apps/workbench-api/src/routes/projects.rs`
- Test: `apps/workbench-api/tests/acceptance_policy_api.rs`
- Test: `apps/workbench-api/tests/workbench_bootstrap_api.rs`

- [ ] **Step 1: Write failing policy contract tests**

Create tests that assert:

```rust
#[test]
fn acceptance_policy_is_fixed_and_forbids_project_execution() {
    let rules = workbench_api::policies::acceptance::bundled_rules().unwrap();
    assert!(!rules.allow_project_execution);
    assert_eq!(rules.allowed_decisions, ["accepted", "change_requested"]);
    assert!(rules.forbidden_operations.contains(&"write_product_file".to_string()));
    assert!(rules.forbidden_operations.contains(&"confirm_on_behalf_of_user".to_string()));
}
```

Also assert the exact packaged policy is registered by `AppState::new`, its canonical hash is stable, and changing an authority-relevant list fails runtime validation.

- [ ] **Step 2: Run the new policy tests and verify RED**

Run:

```bash
cd apps/workbench-api
cargo test --test acceptance_policy_api -- --nocapture
```

Expected: FAIL because the Acceptance policy assets and module do not exist.

- [ ] **Step 3: Add the fixed JSON and normative Markdown contract**

The JSON must include exact values for:

```json
{
  "policy_id": "system.acceptance",
  "version": "1.0.0",
  "loop_type": "acceptance",
  "authority": ["planning_read", "planning_write"],
  "allow_project_execution": false,
  "allowed_decisions": ["accepted", "change_requested"],
  "allowed_operations": [
    "read_acceptance_evidence",
    "record_policy_acknowledgement",
    "record_acceptance_decision",
    "write_acceptance_audit",
    "create_knowledge_candidate",
    "record_knowledge_feedback"
  ],
  "forbidden_operations": [
    "write_product_file",
    "execute_project_command",
    "start_task_run",
    "change_source_of_truth",
    "change_loop_contract",
    "read_secret",
    "confirm_on_behalf_of_user",
    "hide_required_evidence"
  ],
  "required_outputs": ["acceptance_record"],
  "success_requires": [
    "explicit_user_decision",
    "current_binding_integrity",
    "complete_evidence_manifest",
    "independent_checker_approval"
  ]
}
```

The Markdown must explain that policy acknowledgement is one-time per project/version, while each passed run still requires a separate explicit decision.

- [ ] **Step 4: Implement a bundled policy registry**

Add focused APIs:

```rust
pub fn bundled_policies() -> Result<Vec<SystemLoopPolicy>, PolicyRegistryError>;
pub fn bundled_policy(policy_id: &str, version: &str)
    -> Result<Option<BundledPolicy>, PolicyRegistryError>;
```

`BundledPolicy` exposes the stored `SystemLoopPolicy` plus presentation fields needed by HTTP. `acceptance.rs` must validate all authority/security lists against compiled constants, following `demand_discovery.rs` rather than trusting JSON.

- [ ] **Step 5: Register every bundled policy at app startup**

Refactor `AppState::new` to iterate `bundled_policies()` and upsert both Demand Discovery and Acceptance. Preserve the existing constructor signature so unrelated API tests remain unchanged.

- [ ] **Step 6: Make policy and acknowledgement routes registry-backed**

Implement:

```text
GET  /api/system-loop-policies/:policy_id/versions/:version
GET  /api/projects/:project_id/policy-acknowledgements?policy_id=system.acceptance&version=1.0.0
POST /api/projects/:project_id/policy-acknowledgements
```

For backward compatibility, GET without query parameters continues to return Demand Discovery acknowledgement status. POST validates the exact packaged id/version/hash and returns `409` for stale or unknown references.

- [ ] **Step 7: Run policy API and bootstrap regression tests**

Run:

```bash
cd apps/workbench-api
cargo test --test acceptance_policy_api --test workbench_bootstrap_api -- --nocapture
```

Expected: PASS; existing Demand Discovery bootstrap behavior remains unchanged.

- [ ] **Step 8: Commit Task 1**

```bash
git add docs/contracts apps/workbench-api/src/policies apps/workbench-api/src/app.rs apps/workbench-api/src/routes/policies.rs apps/workbench-api/src/routes/projects.rs apps/workbench-api/tests/acceptance_policy_api.rs apps/workbench-api/tests/workbench_bootstrap_api.rs
git commit -m "feat: add fixed acceptance loop policy"
```

### Task 2: Add Acceptance, Cancellation, and Recovery Schema

**Files:**

- Create: `apps/workbench-api/migrations/0004_evidence_acceptance.sql`
- Modify: `apps/workbench-api/src/db/mod.rs`
- Modify: `apps/workbench-api/src/domain/ids.rs`
- Create: `apps/workbench-api/src/domain/acceptance.rs`
- Modify: `apps/workbench-api/src/domain/mod.rs`
- Modify: `apps/workbench-api/src/domain/task.rs`
- Modify: `apps/workbench-api/src/domain/run.rs`
- Modify: `apps/workbench-api/src/domain/knowledge.rs`
- Modify: `apps/workbench-api/src/orchestration/reviewer.rs`
- Test: `apps/workbench-api/tests/acceptance_schema.rs`
- Test: `apps/workbench-api/tests/domain_serialization.rs`

- [ ] **Step 1: Write failing migration and serialization tests**

Tests must verify:

- reopening the same on-disk DB applies migration exactly once;
- `acceptance_records` has one row per run;
- `acceptance_write_intents` is recovery metadata, not a final decision;
- `feedback` allows one row per candidate;
- `(run_id, seq)` is unique in `run_events`;
- `runs.cancellation_requested_at` exists;
- `TaskStatus::ChangeRequested` serializes as `change_requested`;
- `ReviewerFinding` preserves severity, criterion, message, and evidence refs while legacy string findings still deserialize.

- [ ] **Step 2: Run schema tests and verify RED**

Run:

```bash
cd apps/workbench-api
cargo test --test acceptance_schema --test domain_serialization -- --nocapture
```

Expected: FAIL on missing migration/tables/types.

- [ ] **Step 3: Create migration `0004_evidence_acceptance.sql`**

Include:

```sql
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

CREATE UNIQUE INDEX one_acceptance_per_run ON acceptance_records(run_id);
CREATE UNIQUE INDEX one_feedback_per_candidate ON feedback(knowledge_candidate_id);
CREATE UNIQUE INDEX run_event_sequence ON run_events(run_id, seq);
CREATE UNIQUE INDEX one_change_summary_per_run ON change_summaries(run_id);
CREATE INDEX runs_latest_by_task ON runs(task_id, attempt DESC);
CREATE INDEX acceptance_latest_by_demand ON acceptance_records(demand_id, created_at DESC);
```

Before creating the unique indexes, remove later duplicate `run_events`, `feedback`, and `change_summaries` rows while preserving the smallest `id` or `rowid` in each ownership group. Add migration tests for those exact cases. Define foreign keys to project/demand/task/run/policy acknowledgement/knowledge candidate records as specified.

- [ ] **Step 4: Make migration loading idempotent**

SQLite cannot use `ADD COLUMN IF NOT EXISTS`. Keep `0004_evidence_acceptance.sql` limited to `CREATE TABLE IF NOT EXISTS`, duplicate cleanup, and `CREATE INDEX IF NOT EXISTS`. In `Database::from_connection`, probe and add each new column separately:

```text
if runs.cancellation_requested_at is absent -> ALTER TABLE runs ADD COLUMN cancellation_requested_at TEXT
if reviewer_results.finding_details_json is absent -> ALTER TABLE reviewer_results ADD COLUMN finding_details_json TEXT NOT NULL DEFAULT '[]'
then execute 0004_evidence_acceptance.sql unconditionally
```

Run both conditional `ALTER TABLE` statements and all of `0004` in one `rusqlite` transaction so any later DDL failure rolls back the added columns and duplicate cleanup. Test databases representing: no migration, first column only, second column only, tables only, fully migrated, and a forced post-cleanup DDL failure. Do not rewrite migrations `0001`-`0003`.

- [ ] **Step 5: Add exact domain types**

Add typed ids `AcceptanceId`, `AcceptanceWriteIntentId`, and `FeedbackId`. Define:

```rust
pub enum AcceptanceDecision { Accepted, ChangeRequested }
pub enum AcceptanceWriteIntentStatus { Prepared, Failed }
pub struct AcceptanceRecord {
    pub id: AcceptanceId,
    pub project_id: ProjectId,
    pub demand_id: DemandId,
    pub task_id: TaskId,
    pub run_id: RunId,
    pub policy: PolicyReference,
    pub policy_acknowledgement_id: PolicyAcknowledgementId,
    pub decision: AcceptanceDecision,
    pub reason: Option<String>,
    pub source_snapshot_id: SourceOfTruthSnapshotId,
    pub source_snapshot_hash: String,
    pub task_context_hash: String,
    pub loop_contract_id: LoopContractId,
    pub loop_contract_hash: String,
    pub evidence_manifest_hash: String,
    pub change_summary_hash: String,
    pub reviewer_result_hash: String,
    pub knowledge_candidate_id: Option<KnowledgeCandidateId>,
    pub record_path: String,
    pub record_hash: String,
    pub created_at: String,
}
pub struct ReviewerFinding {
    pub severity: ReviewerFindingSeverity,
    pub criterion: String,
    pub message: String,
    pub evidence_refs: Vec<String>,
}
```

Add `TaskStatus::Verifying` and `TaskStatus::ChangeRequested`. Keep `ReviewerResult.findings: Vec<String>` for existing coordinator tests and add `finding_details: Vec<ReviewerFinding>` with `#[serde(default)]`.

- [ ] **Step 6: Run schema and all domain tests**

Run:

```bash
cd apps/workbench-api
cargo test --test acceptance_schema --test domain_serialization --test db_invariants -- --nocapture
```

Expected: PASS.

- [ ] **Step 7: Commit Task 2**

```bash
git add apps/workbench-api/migrations/0004_evidence_acceptance.sql apps/workbench-api/src/db/mod.rs apps/workbench-api/src/domain apps/workbench-api/src/orchestration/reviewer.rs apps/workbench-api/tests/acceptance_schema.rs apps/workbench-api/tests/domain_serialization.rs
git commit -m "feat: add acceptance persistence schema"
```

### Task 3: Centralize Run Events and Conditional State Transitions

**Files:**

- Create: `apps/workbench-api/src/db/repositories/run_events.rs`
- Modify: `apps/workbench-api/src/db/repositories/mod.rs`
- Modify: `apps/workbench-api/src/db/repositories/runs.rs`
- Modify: `apps/workbench-api/src/db/repositories/tasks.rs`
- Modify: `apps/workbench-api/src/db/repositories/demands.rs`
- Modify: `apps/workbench-api/src/orchestration/coordinator.rs`
- Test: `apps/workbench-api/tests/runtime_persistence.rs`
- Test: `apps/workbench-api/tests/agentic_task_loop.rs`

- [ ] **Step 1: Write failing event-order and transition tests**

Cover:

```rust
let first = events.append(&run_id, "run_prepared", json!({})).unwrap();
let second = events.append(&run_id, "planning_started", json!({})).unwrap();
assert_eq!((first.seq, second.seq), (1, 2));
```

Also prove:

- concurrent appenders cannot duplicate sequence numbers;
- a stale `expected_status` transition returns a typed conflict;
- preparing a run and claiming demand/task state is one SQLite transaction;
- cancellation request timestamp is idempotent;
- existing coordinator runtime events still redact before persistence.

- [ ] **Step 2: Run persistence tests and verify RED**

```bash
cd apps/workbench-api
cargo test --test runtime_persistence -- --nocapture
```

Expected: FAIL because direct SQL still allocates event sequences and repositories lack conditional transitions.

- [ ] **Step 3: Implement `RunEventRepository`**

Provide:

```rust
pub fn append(&self, run_id: &RunId, event_type: &str, payload: Value)
    -> Result<RunEventRecord, DbError>;
pub fn append_in_transaction(
    tx: &rusqlite::Transaction<'_>,
    run_id: &RunId,
    event_type: &str,
    payload: &Value,
) -> Result<RunEventRecord, DbError>;
pub fn list_after(&self, run_id: &RunId, after_seq: i64, limit: usize)
    -> Result<Vec<RunEventRecord>, DbError>;
```

Sequence allocation and insert must occur in the same SQLite transaction. Redact `AgentEvent` before calling the repository.

- [ ] **Step 4: Replace every direct `MAX(seq) + 1` call**

Update `SqliteRunEventSink`, iteration persistence, interrupted-run handling, and all coordinator stage events to use the repository. Search after the edit:

```bash
rg -n "MAX\(seq\)|INSERT INTO run_events" apps/workbench-api/src
```

Expected: only `run_events.rs` contains sequence allocation/insert SQL.

- [ ] **Step 5: Add conditional workflow transitions**

Implement these exact repository transitions:

```rust
pub fn transition(&self, run_id: &RunId, expected: RunStatus, next: RunStatus)
    -> Result<(), DbError>;
pub fn request_cancellation(&self, run_id: &RunId) -> Result<Run, DbError>;
pub fn prepare_execution(&self, task_id: &TaskId, adapter_kind: &str)
    -> Result<Run, DbError>;
```

Allowed edges for this slice are fixed:

```text
Run:  queued -> preparing -> running -> verifying -> reviewing -> passed
Run:  reviewing -> running (coordinator-owned disposition transaction only)
Run:  queued|preparing|running|verifying|reviewing -> cancelled|failed|blocked|policy_violation
Task: ready -> running -> verifying -> passed
Task: not_started -> ready (only in the user Loop Contract confirmation transaction)
Task: verifying -> running (coordinator-owned disposition transaction only)
Task: running|verifying -> failed|blocked
Task: passed -> change_requested
Demand: planned -> executing -> awaiting_acceptance -> accepted|change_requested
Demand: executing -> blocked
Task/Demand: blocked -> ready/planned (user-resolution transaction only)
```

Each transition uses a parameterized `UPDATE` whose `WHERE` clause matches the concrete expected status passed to the repository method, and returns `DbError::InvalidStateTransition` when the affected-row count is not one. User Loop Contract confirmation is the only operation allowed to perform `not_started -> ready`, in the same transaction as conditional `draft -> confirmed`; `ready` does not auto-execute. Historical matching `confirmed + not_started` pairs rerun discovery, readiness, verification-registry, assigned-contract, and current-binding checks before repair; stale pairs remain `not_started`. `prepare_execution` starts an SQLite `IMMEDIATE` transaction before checking the execution slot, inserts the run as `queued`, performs `queued -> preparing`, sets task `ready -> running`, sets demand `planned -> executing`, and rejects any active project run/demand in one transaction. Concurrent connections that obtain the write lock within the local wait window return a durable winner plus a domain conflict; exhausting the production five-second window returns the typed transient `ExecutionSlotBusy` error for retry instead of `ActiveRunExists`. The public Run/Task transition APIs reject the `reviewing -> running` and `verifying -> running` back-edges. Only a coordinator-owned helper may perform both after proving that the exact iteration belongs to the run/task and has a durable `Retry` or `Continue` disposition. `Passed` and every terminal state cannot take either back-edge. User resolution owns `blocked -> ready` plus Demand `blocked -> planned`; it requires the latest blocked Run with a terminal `run_blocked` event, exactly one open recovery-category Decision bound to that Run, and a still confirmed/current binding in the same transaction. Interrupted detection uses that same recovery-category parser for Decisions bound to the candidate Run; unrelated open Decisions cannot create `InterruptedIteration`, and resolving the recovery Decision permits a new attempt while unrelated Decisions remain open. Unknown persisted Run, Task, Demand, and coordinator-disposition values return `InvalidPersistedState` instead of defaulting. New runtime/acceptance code must not use unconditional `set_status`.

- [ ] **Step 6: Refactor Coordinator to emit explicit stage events**

Persist `planning_started/completed`, `guard_authorized/blocked`, `execution_started/completed`, `verification_started/completed`, `review_started/completed`, `iteration_disposition`, and terminal `run_passed`/`run_failed`/`run_blocked` events. Terminal state and event commit atomically; payloads include sequence/disposition/reason where applicable so SSE consumers can terminate deterministically. Stage events describe backend-owned state; Maker/Checker events remain separate. A `Retry` or `Continue` disposition returns the same run and task to `running` only after review completes; the next call begins a fresh planning stage and cannot skip any downstream stage or reuse the prior guard decision.

- [ ] **Step 7: Run coordinator and persistence regressions**

```bash
cd apps/workbench-api
cargo test --test runtime_persistence --test agentic_task_loop --test codex_cli_adapter -- --nocapture
```

Expected: PASS; no duplicate event sequence, no completion-authority regression.

- [ ] **Step 8: Commit Task 3**

```bash
git add apps/workbench-api/src/db/repositories apps/workbench-api/src/orchestration/coordinator.rs apps/workbench-api/tests/runtime_persistence.rs apps/workbench-api/tests/agentic_task_loop.rs
git commit -m "refactor: centralize durable run state"
```

### Chunk 1 Verification

- [ ] Run:

```bash
cd apps/workbench-api
cargo fmt --all -- --check
cargo test --test acceptance_policy_api --test acceptance_schema --test runtime_persistence --test workbench_bootstrap_api --test agentic_task_loop --no-fail-fast
cargo clippy --all-targets -- -D warnings
```

Expected: all PASS, zero clippy warnings.

---

## Chunk 2: Independent Checker and Managed Task Runtime

### Task 4: Extract Shared Safe Codex Runtime Utilities

**Files:**

- Create: `apps/workbench-api/src/agent/codex_runtime.rs`
- Modify: `apps/workbench-api/src/agent/codex_cli.rs`
- Modify: `apps/workbench-api/src/agent/mod.rs`
- Test: `apps/workbench-api/tests/codex_runtime.rs`
- Test: `apps/workbench-api/tests/codex_cli_adapter.rs`

- [ ] **Step 1: Add regression tests around current Maker behavior**

Lock these existing guarantees before extraction:

- sanitized mirror excludes `.env*`, keys, `.git`, `.ai-dev/evidence`, and unrelated generated artifacts;
- environment is cleared and only allowlisted transport/runtime variable names are forwarded;
- JSONL stdout/stderr is redacted;
- changed paths are validated before write-back;
- process-group cancellation and orphan leases remain functional.

- [ ] **Step 2: Run tests to establish GREEN baseline**

```bash
cd apps/workbench-api
cargo test --test codex_cli_adapter --test agent_process -- --nocapture
```

Expected: PASS before refactor.

- [ ] **Step 3: Extract only shared primitives**

Move these responsibilities to `codex_runtime.rs` with `pub(crate)` APIs:

```rust
pub(crate) struct SanitizedMirror { /* temp root, digest, excluded paths */ }
pub(crate) fn create_sanitized_mirror(project_root: &Path) -> Result<SanitizedMirror, AgentAdapterError>;
pub(crate) fn codex_environment() -> BTreeMap<String, String>;
pub(crate) fn parse_codex_events(output: &ProcessOutput) -> ParsedEvents;
pub(crate) fn process_line_event(stream: ProcessStream, line: &[u8]) -> Option<AgentEvent>;
pub(crate) fn lease_dir(role: &str) -> PathBuf;
```

Do not move Maker-specific proposal schema, execution schema, prompt, write-back, or changed-file authorization.

- [ ] **Step 4: Re-run Maker and process tests**

```bash
cd apps/workbench-api
cargo test --test codex_runtime --test codex_cli_adapter --test agent_process -- --nocapture
```

Expected: PASS with no observable Maker behavior change.

- [ ] **Step 5: Commit Task 4**

```bash
git add apps/workbench-api/src/agent/codex_runtime.rs apps/workbench-api/src/agent/codex_cli.rs apps/workbench-api/src/agent/mod.rs apps/workbench-api/tests/codex_runtime.rs apps/workbench-api/tests/codex_cli_adapter.rs
git commit -m "refactor: share safe Codex runtime primitives"
```

### Task 5: Implement the Read-Only Codex Checker

**Files:**

- Create: `apps/workbench-api/src/agent/codex_reviewer.rs`
- Modify: `apps/workbench-api/src/agent/mod.rs`
- Modify: `apps/workbench-api/src/agent/task_context.rs`
- Modify: `apps/workbench-api/src/orchestration/reviewer.rs`
- Modify: `apps/workbench-api/src/orchestration/coordinator.rs`
- Test: `apps/workbench-api/tests/codex_cli_reviewer.rs`
- Test: `apps/workbench-api/tests/agentic_task_loop.rs`

- [ ] **Step 1: Write failing Checker schema tests**

Use a fake executable and assert:

- output must cover every exact success criterion once;
- output must cover every exact evidence requirement once;
- unknown, duplicate, or missing keys are rejected;
- `approved` with a false criterion or blocking finding is rejected;
- Checker prompt includes frozen SOT, contract, actual changed files, verification evidence, and prior unresolved findings;
- Checker prompt excludes Maker private conversation and cannot write back to project root;
- Checker events are redacted and use `checker_*` event types.

- [ ] **Step 2: Run Checker tests and verify RED**

```bash
cd apps/workbench-api
cargo test --test codex_cli_reviewer -- --nocapture
```

Expected: FAIL because `CodexCliReviewer` does not exist.

- [ ] **Step 3: Add streaming review protocol without breaking scripted reviewers**

Extend the trait:

```rust
pub trait ChangeReviewer: Send {
    fn review(
        &mut self,
        context: &ReviewContext,
        result: &IterationResult,
        verification: &VerificationResult,
    ) -> Result<ReviewerResult, ReviewError>;

    fn review_streaming(
        &mut self,
        context: &ReviewContext,
        result: &IterationResult,
        verification: &VerificationResult,
        event_sink: Arc<dyn AgentEventSink>,
    ) -> Result<ReviewerResult, ReviewError> {
        self.review(context, result, verification)
    }

    fn cancel(&self, _run_id: &RunId) -> Result<(), ReviewError> { Ok(()) }
}
```

Add `Send` to `AgentAdapter` and `VerificationRunner` too, and update every existing implementation plus test double so all trait objects can cross `spawn_blocking` safely.

- [ ] **Step 4: Implement strict read-only Checker invocation**

`CodexCliReviewer` must:

- create a fresh sanitized mirror for every review;
- write control/schema/output files outside the mirrored project content;
- invoke `codex exec` with `--sandbox read-only`, `--ask-for-approval never`, strict config, no inherited shell environment, disabled plugins/apps, and a distinct role/lease directory;
- set `sandbox_workspace_write.network_access=false` defensively; disable shell/unified-exec/browser/computer/MCP/plugin/app/workspace-dependency/fan-out tools, and give the model only a bounded backend-generated packet of coordinator-observed changed files from the sanitized mirror; reject any command or external-tool event as a runtime-policy violation;
- bind the fresh mirror to the post-execution workspace hash captured before verification, and validate every returned evidence reference against actual changed paths or deterministic verification evidence;
- verify the mirror digest is unchanged after invocation, so a model that attempts a write cannot be approved;
- never apply mirror changes to the target project;
- parse structured output into `ReviewerResult.finding_details`, derive legacy summary strings, and validate exact coverage in backend code.

- [ ] **Step 5: Wire Coordinator to `review_streaming`**

Use the existing durable event sink. Checker approval remains one input to `decide`; it does not call task/run repositories directly.

- [ ] **Step 6: Run Checker and coordinator tests**

```bash
cd apps/workbench-api
cargo test --test codex_cli_reviewer --test agentic_task_loop -- --nocapture
```

Expected: PASS, including a repair iteration where Checker first requests changes and later approves.

- [ ] **Step 7: Commit Task 5**

```bash
git add apps/workbench-api/src/agent apps/workbench-api/src/orchestration/reviewer.rs apps/workbench-api/src/orchestration/coordinator.rs apps/workbench-api/tests/codex_cli_reviewer.rs apps/workbench-api/tests/agentic_task_loop.rs
git commit -m "feat: add independent Codex checker"
```

### Task 6: Finalize Completion Evidence Before `passed`

**Files:**

- Create: `apps/workbench-api/src/ai_dev_fs/completion_evidence.rs`
- Create: `apps/workbench-api/src/ai_dev_fs/file_transaction.rs`
- Modify: `apps/workbench-api/src/ai_dev_fs/mod.rs`
- Create: `apps/workbench-api/src/services/evidence_service.rs`
- Modify: `apps/workbench-api/src/services/mod.rs`
- Modify: `apps/workbench-api/src/orchestration/coordinator.rs`
- Modify: `apps/workbench-api/src/verification/evidence_writer.rs`
- Test: `apps/workbench-api/tests/completion_evidence.rs`
- Test: `apps/workbench-api/tests/agentic_task_loop.rs`

- [ ] **Step 1: Write failing finalization tests**

Assert a passed candidate iteration produces:

```text
.ai-dev/evidence/<task>/<run>/reviewer.md
.ai-dev/evidence/<task>/<run>/manifest.json
.ai-dev/changes/<task>/<run>/change-summary.md
.ai-dev/changes/<task>/<run>/file-changes.md
```

Also assert:

- Task 14 files remain `evidence.md`, `test-output.md`, `browser-check.md`;
- changed files come from coordinator-observed paths;
- hashes in `manifest.json` match exact bytes;
- one `change_summaries` row exists per run;
- replay for the same final iteration is idempotent;
- a file/hash failure leaves run `reviewing`, not `passed`.

- [ ] **Step 2: Run finalization tests and verify RED**

```bash
cd apps/workbench-api
cargo test --test completion_evidence -- --nocapture
```

Expected: FAIL because final evidence artifacts do not exist.

- [ ] **Step 3: Implement deterministic projection writers**

Use canonical JSON and SHA-256 helpers. Extract Task 14's private snapshot/restore behavior into `ai_dev_fs/file_transaction.rs` with focused `capture`, `install_temp`, and `restore` functions, then make both `evidence_writer.rs` and `completion_evidence.rs` use it. All destinations must pass canonical project-root containment and symlink checks.

- [ ] **Step 4: Split iteration persistence from final pass transition**

Refactor Coordinator flow:

```text
persist completed iteration + disposition
if disposition != Passed -> persist existing terminal/nonterminal statuses
if disposition == Passed:
  EvidenceService.finalize(run_id, iteration_id)
  revalidate contract/snapshot/task-context bindings
  conditional transaction: reviewing -> passed, task -> passed, demand -> awaiting_acceptance
```

On restart, a persisted Passed disposition with a non-passed run is finalized idempotently and then transitioned; an interrupted mutating iteration still follows the existing human-block rule. Startup also checks every already-`passed` run: missing or hash-mismatched final artifacts append an integrity event and make AcceptanceService report an integrity blocker. Do not rewrite historical `passed` status or silently regenerate the artifacts.

- [ ] **Step 5: Run completion and coordinator tests**

```bash
cd apps/workbench-api
cargo test --test completion_evidence --test verification_runner --test agentic_task_loop -- --nocapture
```

Expected: PASS.

- [ ] **Step 6: Commit Task 6**

```bash
git add apps/workbench-api/src/ai_dev_fs apps/workbench-api/src/services/evidence_service.rs apps/workbench-api/src/services/mod.rs apps/workbench-api/src/orchestration/coordinator.rs apps/workbench-api/src/verification/evidence_writer.rs apps/workbench-api/tests/completion_evidence.rs apps/workbench-api/tests/agentic_task_loop.rs
git commit -m "feat: finalize evidence before task completion"
```

### Task 7: Add Background Runtime, Start/Cancel API, Restart Reconciliation, and SSE

**Files:**

- Create: `apps/workbench-api/src/orchestration/runtime.rs`
- Create: `apps/workbench-api/src/orchestration/runtime_recovery.rs`
- Modify: `apps/workbench-api/src/orchestration/mod.rs`
- Modify: `apps/workbench-api/src/orchestration/coordinator.rs`
- Modify: `apps/workbench-api/src/verification/runner.rs`
- Modify: `apps/workbench-api/src/app.rs`
- Modify: `apps/workbench-api/src/main.rs`
- Modify: `apps/workbench-api/src/error.rs`
- Create: `apps/workbench-api/src/routes/runs.rs`
- Create: `apps/workbench-api/src/routes/run_events.rs`
- Modify: `apps/workbench-api/src/routes/mod.rs`
- Modify: `apps/workbench-api/Cargo.toml`
- Test: `apps/workbench-api/tests/run_api.rs`
- Test: `apps/workbench-api/tests/runtime_recovery.rs`

- [ ] **Step 1: Write failing runtime API tests with a scripted factory**

Test:

- `POST /api/tasks/:task_id/runs` returns `202` and a `preparing` run before the task finishes;
- `GET /api/runs/:run_id` returns current stage/status/attempt/task/binding/cancellation summary;
- a second active project run returns `409` and active ids;
- unavailable Maker/Checker capability returns `409` before run creation;
- background execution reaches passed with ordered stage events;
- cancel during Maker, verification, and Checker produces one durable `cancelled` terminal state;
- repeated cancel is idempotent;
- SSE GET rejects missing token/wrong origin, resumes after `after_seq`, emits heartbeat, and closes after terminal events;
- restart resumes safe preparing/completed-disposition runs and blocks interrupted mutating iterations.

- [ ] **Step 2: Run runtime tests and verify RED**

```bash
cd apps/workbench-api
cargo test --test run_api --test runtime_recovery -- --nocapture
```

Expected: FAIL because runtime/routes do not exist.

- [ ] **Step 3: Add runtime trait boundaries and test injection**

Define:

```rust
pub trait TaskRuntimeFactory: Send + Sync {
    fn check_capabilities(&self) -> Result<RuntimeCapabilities, RuntimeError>;
    fn create_bundle(&self, run_id: &RunId) -> Result<TaskRuntimeBundle, RuntimeError>;
}

pub struct TaskRuntimeBundle {
    pub maker: Box<dyn AgentAdapter + Send>,
    pub verifier: Box<dyn VerificationRunner + Send>,
    pub checker: Box<dyn ChangeReviewer + Send>,
    pub cancellation: RunCancellation,
}
```

`AppState::new` uses `ProductionTaskRuntimeFactory`; add `AppState::with_runtime_factory` for integration tests. Factory creation never runs Codex until start is requested.

- [ ] **Step 4: Split Coordinator run preparation/execution**

Add:

```rust
pub fn prepare_run(&self, task_id: &TaskId, adapter_kind: &str) -> Result<Run, CoordinatorError>;
pub fn execute_prepared_run(
    &self,
    run_id: &RunId,
    task_id: &TaskId,
    maker: &mut dyn AgentAdapter,
    verifier: &mut dyn VerificationRunner,
    checker: &mut dyn ChangeReviewer,
) -> Result<CoordinatorOutcome, CoordinatorError>;
```

Keep `run_task` as a wrapper used by existing tests. Do not duplicate Task Guard validation.

- [ ] **Step 5: Implement `TaskExecutionRuntime`**

The runtime:

- checks capabilities;
- calls `prepare_run` synchronously;
- registers the shared `RunCancellation` handle before spawning;
- uses `tokio::task::spawn_blocking` for the synchronous loop;
- persists an explicit terminal failure event for uncaught errors;
- removes only in-memory active handles after terminal persistence;
- checks `cancellation_requested_at` at every phase boundary.

Extend `VerificationRunner` with a default cancel method. `LocalVerificationRunner` tracks active process keys by run id and cancels them through its cloneable `ProcessSupervisor`.

`POST /api/runs/:run_id/cancel` must execute in this order:

```text
transaction: set cancellation_requested_at if absent + append run_cancellation_requested
commit
signal shared RunCancellation handle
return current run/cancellation state
```

No live handle is required for the first two durable steps.

- [ ] **Step 6: Implement authenticated run routes and fetch-SSE**

Add `async-stream = "0.3"` and Tokio `sync,time` features. `routes/runs.rs` owns start/cancel/run-summary JSON; `routes/run_events.rs` owns only SSE. The SSE handler calls a shared `authorize_browser_command(headers)` helper because global GET middleware is read-only. Emit `id`, `event`, JSON `data`, and heartbeat comments.

- [ ] **Step 7: Reconcile active runs at startup**

Before serving requests, `runtime_recovery.rs` classifies active runs using persisted iterations/dispositions/cancellation flags. Resume only safe states; never replay an interrupted mutating iteration. It also runs final-evidence and acceptance-write-intent integrity checks. Production startup should log counts, not project contents or tokens.

- [ ] **Step 8: Run runtime/API tests and all existing coordinator tests**

```bash
cd apps/workbench-api
cargo test --test run_api --test runtime_recovery --test agentic_task_loop --test codex_cli_adapter --test verification_runner -- --nocapture
```

Expected: PASS.

- [ ] **Step 9: Commit Task 7**

```bash
git add apps/workbench-api/Cargo.toml apps/workbench-api/src/app.rs apps/workbench-api/src/main.rs apps/workbench-api/src/error.rs apps/workbench-api/src/orchestration apps/workbench-api/src/routes apps/workbench-api/src/verification/runner.rs apps/workbench-api/tests/run_api.rs apps/workbench-api/tests/runtime_recovery.rs
git commit -m "feat: run guarded tasks in background"
```

### Chunk 2 Verification

- [ ] Run:

```bash
cd apps/workbench-api
cargo fmt --all -- --check
cargo test --test codex_runtime --test codex_cli_reviewer --test completion_evidence --test run_api --test runtime_recovery --test agentic_task_loop --no-fail-fast
cargo clippy --all-targets -- -D warnings
```

Expected: all PASS.

---

## Chunk 3: Evidence Query, Acceptance Decision, and Knowledge Feedback

### Task 8: Build the Aggregate Evidence Query API

**Files:**

- Create: `apps/workbench-api/src/db/repositories/acceptance.rs`
- Create: `apps/workbench-api/src/db/repositories/knowledge.rs`
- Modify: `apps/workbench-api/src/db/repositories/mod.rs`
- Modify: `apps/workbench-api/src/services/evidence_service.rs`
- Create: `apps/workbench-api/src/routes/evidence.rs`
- Modify: `apps/workbench-api/src/routes/mod.rs`
- Test: `apps/workbench-api/tests/evidence_api.rs`

- [ ] **Step 1: Write failing aggregate evidence tests**

For `GET /api/tasks/:task_id/evidence`, assert the response includes:

```text
task/demand/run ids and statuses
contract/snapshot/task-context bindings and integrity
iteration summaries and actual changed files
verification evidence and browser status
Checker criteria/evidence matrices and structured findings
artifact path, hash, content, and integrity status
Acceptance policy reference/acknowledgement status
acceptance record, knowledge candidate, feedback when present
```

Add missing-file, hash-mismatch, symlink escape, and malicious stored-path tests by inserting an `evidence_items.artifact_path` that points outside the allowed `.ai-dev` roots. The endpoint accepts no path parameter and must report the stored artifact as `invalid_path` instead of reading or omitting it.

- [ ] **Step 2: Run evidence API tests and verify RED**

```bash
cd apps/workbench-api
cargo test --test evidence_api -- --nocapture
```

Expected: FAIL because aggregate route/service queries do not exist.

- [ ] **Step 3: Implement read repositories and public DTOs**

Repositories return typed rows only. `EvidenceService::task_evidence(task_id)` assembles the chain and validates stored canonical paths under only:

```text
.ai-dev/evidence/
.ai-dev/changes/
.ai-dev/acceptance/
.ai-dev/knowledge/
```

Never accept an artifact path from the HTTP request.

- [ ] **Step 4: Add the read route and error mapping**

Return `404` for unknown task, `200` with nullable run/evidence before execution, and integrity status values `valid | missing | hash_mismatch | invalid_path`.

- [ ] **Step 5: Run evidence and security regressions**

```bash
cd apps/workbench-api
cargo test --test evidence_api --test verification_runner --test source_and_contract_api -- --nocapture
```

Expected: PASS.

- [ ] **Step 6: Commit Task 8**

```bash
git add apps/workbench-api/src/db/repositories apps/workbench-api/src/services/evidence_service.rs apps/workbench-api/src/routes/evidence.rs apps/workbench-api/src/routes/mod.rs apps/workbench-api/tests/evidence_api.rs
git commit -m "feat: expose task evidence chain"
```

### Task 9: Implement Recoverable Accept / Request Changes

**Files:**

- Create: `apps/workbench-api/src/ai_dev_fs/acceptance.rs`
- Create: `apps/workbench-api/src/ai_dev_fs/knowledge.rs`
- Modify: `apps/workbench-api/src/ai_dev_fs/mod.rs`
- Create: `apps/workbench-api/src/services/acceptance_service.rs`
- Modify: `apps/workbench-api/src/services/mod.rs`
- Create: `apps/workbench-api/src/routes/acceptance.rs`
- Modify: `apps/workbench-api/src/routes/mod.rs`
- Modify: `apps/workbench-api/src/db/repositories/acceptance.rs`
- Modify: `apps/workbench-api/src/db/repositories/knowledge.rs`
- Modify: `apps/workbench-api/src/error.rs`
- Test: `apps/workbench-api/tests/acceptance_api.rs`
- Test: `apps/workbench-api/tests/acceptance_recovery.rs`

- [ ] **Step 1: Write failing acceptance precondition tests**

Assert `POST /api/runs/:run_id/acceptance` returns conflict when:

- Acceptance policy is unacknowledged;
- run is not latest passed run;
- task/demand status is wrong;
- contract/snapshot/task-context binding is stale;
- evidence manifest, change summary, reviewer approval, or artifact integrity is incomplete;
- a conflicting prior decision exists.

Assert `change_requested` without trimmed reason returns `422 Unprocessable Entity`; add an `AppError::Unprocessable` mapping rather than treating it as generic `400`.

- [ ] **Step 2: Run acceptance tests and verify RED**

```bash
cd apps/workbench-api
cargo test --test acceptance_api --test acceptance_recovery -- --nocapture
```

Expected: FAIL because service/route/write-intent handling does not exist.

- [ ] **Step 3: Implement deterministic acceptance projection**

`ai_dev_fs/acceptance.rs` renders exact ids, policy reference, user decision/reason, binding hashes, evidence/change/reviewer hashes, candidate id, and timestamp to:

```text
.ai-dev/acceptance/<demand-id>/<acceptance-id>.md
```

Use same-filesystem temp files, canonical root checks, no arbitrary path input, and exact-byte SHA-256.

For accepted decisions, `ai_dev_fs/knowledge.rs` also renders the deterministic candidate base projection to:

```text
.ai-dev/knowledge/candidates/<candidate-id>.md
```

Candidate title/body derives only from accepted task, final change summary, structured reviewer result, and evidence refs; no additional model call is allowed.

- [ ] **Step 4: Implement durable write-intent protocol**

`AcceptanceService::decide` performs:

```text
render acceptance temp projection and, for accepted, candidate temp projection
transaction 1: revalidate + insert prepared intent with generated ids
atomically install every projection named by the intent
transaction 2: verify every hash + insert acceptance/candidate rows + conditional status transitions + delete intent
```

`accepted` transitions demand to `accepted`, leaves run/task `passed`, and creates one suggested candidate. `change_requested` transitions demand and task to `change_requested`, preserves run/evidence, creates no candidate, and never starts another run or supersedes the contract automatically.

- [ ] **Step 5: Add idempotency and startup reconciliation**

Same run + same decision/reason returns the existing record. Conflicting decision returns `409`. Reconciliation reuses acceptance/candidate ids from a prepared intent, completes only when every named projection matches its expected hash, or marks intent failed and removes only uncommitted per-record projections while statuses remain unchanged. A committed row with a missing/mismatched file is an integrity blocker.

- [ ] **Step 6: Run acceptance and recovery tests**

```bash
cd apps/workbench-api
cargo test --test acceptance_api --test acceptance_recovery -- --nocapture
```

Expected: PASS for Accept, Request changes, duplicate request, crash points, and stale evidence.

- [ ] **Step 7: Commit Task 9**

```bash
git add apps/workbench-api/src/ai_dev_fs/acceptance.rs apps/workbench-api/src/ai_dev_fs/knowledge.rs apps/workbench-api/src/ai_dev_fs/mod.rs apps/workbench-api/src/services/acceptance_service.rs apps/workbench-api/src/services/mod.rs apps/workbench-api/src/routes/acceptance.rs apps/workbench-api/src/routes/mod.rs apps/workbench-api/src/db/repositories/acceptance.rs apps/workbench-api/src/db/repositories/knowledge.rs apps/workbench-api/src/error.rs apps/workbench-api/tests/acceptance_api.rs apps/workbench-api/tests/acceptance_recovery.rs
git commit -m "feat: record evidence-bound acceptance decisions"
```

### Task 10: Add One-Time Knowledge Feedback

**Files:**

- Create: `apps/workbench-api/src/services/knowledge_service.rs`
- Modify: `apps/workbench-api/src/services/mod.rs`
- Create: `apps/workbench-api/src/routes/knowledge.rs`
- Modify: `apps/workbench-api/src/routes/mod.rs`
- Modify: `apps/workbench-api/src/db/repositories/knowledge.rs`
- Modify: `apps/workbench-api/src/ai_dev_fs/knowledge.rs`
- Test: `apps/workbench-api/tests/knowledge_feedback_api.rs`

- [ ] **Step 1: Write failing candidate and feedback tests**

Assert:

- accepted decision from Task 9 exposes exactly one existing `suggested` candidate linked to project/demand/task/run/acceptance;
- `+1` transitions suggested -> trusted;
- `-1` transitions suggested -> rejected;
- identical replay is idempotent, conflicting second feedback is `409`;
- feedback appends one audit section without rewriting base identity/source.

- [ ] **Step 2: Run knowledge tests and verify RED**

```bash
cd apps/workbench-api
cargo test --test knowledge_feedback_api -- --nocapture
```

Expected: FAIL.

- [ ] **Step 3: Implement projection and service**

`KnowledgeService::record_feedback(candidate_id, value, note)` validates `value` is `1` or `-1` and follows this exact order:

```text
load candidate and reject conflicting existing feedback
snapshot exact candidate-file bytes
append deterministic feedback section to a same-directory temp file
atomically install the temp file
transaction: insert feedback + conditionally update suggested -> trusted|rejected
if DB transaction fails: restore exact snapshot bytes (or remove newly created file)
after success: verify final file hash and return candidate + feedback
```

Identical replay returns the existing result without appending again. Startup reports a feedback row/file mismatch as an integrity blocker; it does not invent or append feedback.

- [ ] **Step 4: Add authenticated route**

Implement:

```text
POST /api/knowledge-candidates/:candidate_id/feedback
```

Return the updated candidate plus immutable feedback record.

- [ ] **Step 5: Run knowledge and acceptance regressions**

```bash
cd apps/workbench-api
cargo test --test knowledge_feedback_api --test acceptance_api --test evidence_api -- --nocapture
```

Expected: PASS.

- [ ] **Step 6: Commit Task 10**

```bash
git add apps/workbench-api/src/ai_dev_fs/knowledge.rs apps/workbench-api/src/services/knowledge_service.rs apps/workbench-api/src/services/mod.rs apps/workbench-api/src/routes/knowledge.rs apps/workbench-api/src/routes/mod.rs apps/workbench-api/src/db/repositories/knowledge.rs apps/workbench-api/tests/knowledge_feedback_api.rs
git commit -m "feat: add accepted knowledge feedback"
```

### Task 11: Prove the Backend-Only Vertical Slice

**Files:**

- Create: `apps/workbench-api/tests/evidence_acceptance_vertical_slice.rs`
- Create: `apps/workbench-api/examples/evidence_acceptance_smoke.rs`

- [ ] **Step 1: Write one full fake-Codex integration test**

The test must:

```text
register project
acknowledge Demand Discovery policy
create/freeze demand and confirm delivery plan
confirm Task Loop Contract with backend-only cargo test command
start task through HTTP
observe Maker iteration and persisted SSE events
run deterministic verification
receive independent Checker approval
verify task/run passed and demand awaiting_acceptance
acknowledge system.acceptance@1
Accept through HTTP
verify acceptance file and candidate
submit +1 or -1
reopen DB and verify the whole chain remains readable
```

Use a fake Codex executable and scripted project fixture; no real network/model call.

- [ ] **Step 2: Run vertical slice and verify RED if any integration gap remains**

```bash
cd apps/workbench-api
cargo test --test evidence_acceptance_vertical_slice -- --nocapture
```

Expected: initially FAIL only on remaining integration gaps, not missing planned modules.

- [ ] **Step 3: Route any integration failure back to its owning task**

If the test fails, classify the gap under Task 7, 8, 9, or 10. Return to that task, add a focused failing test in its named test file, implement the fix, run that task's GREEN commands, and commit with that task's exact file list before rerunning this integration test. Do not make untracked production edits from Task 11 and do not bypass a gate to make the vertical slice pass.

- [ ] **Step 4: Run the complete backend suite**

```bash
cd apps/workbench-api
cargo fmt --all
cargo test --all-targets --no-fail-fast
cargo clippy --all-targets -- -D warnings
cargo fmt --all -- --check
```

Expected: all tests PASS, zero warnings.

- [ ] **Step 5: Add a deterministic local smoke example**

`examples/evidence_acceptance_smoke.rs` accepts exactly one scenario argument:

```text
accept
change-requested
```

It creates a temporary backend-only project, seeds completed Discovery plus a confirmed contract, injects the same scripted Maker/Checker runtime used by tests, starts Axum on `127.0.0.1:4317`, and prints the normal generated Workbench URL. The `accept` and `change-requested` modes start from fresh independent temporary state. It must never print project contents, fake process output containing secret-like values, or persist its generated token to disk.

- [ ] **Step 6: Run both smoke scenarios to verify deterministic setup**

Run each command, confirm the backend reaches its listening state, then stop it before starting the next:

```bash
cd apps/workbench-api
cargo run --example evidence_acceptance_smoke -- accept
cargo run --example evidence_acceptance_smoke -- change-requested
```

Expected: each invocation prints one local Workbench URL and serves an independently seeded scenario without real Codex/network access.

- [ ] **Step 7: Commit Task 11**

```bash
git add apps/workbench-api/tests/evidence_acceptance_vertical_slice.rs apps/workbench-api/examples/evidence_acceptance_smoke.rs
git commit -m "test: prove evidence acceptance vertical slice"
```

### Chunk 3 Verification

- [ ] Run:

```bash
cd apps/workbench-api
cargo test --test evidence_api --test acceptance_api --test acceptance_recovery --test knowledge_feedback_api --test evidence_acceptance_vertical_slice --no-fail-fast
git diff --check
```

Expected: all PASS, diff check clean.

---

## Chunk 4: React Run Console, Evidence Inspector, and Human Acceptance

### Task 12: Add Typed Runtime/Evidence API Client and SSE Parser

**Files:**

- Modify: `apps/workbench-web/src/api/client.ts`
- Modify: `apps/workbench-web/src/api/client.test.ts`
- Create: `apps/workbench-web/src/features/runs/runEventStream.ts`
- Create: `apps/workbench-web/src/features/runs/runEventStream.test.ts`
- Create: `apps/workbench-web/src/features/runs/useRunEventStream.ts`

- [ ] **Step 1: Write failing API and stream parser tests**

Cover typed functions:

```text
startTaskRun(taskId)
getRun(runId)
cancelRun(runId)
getTaskEvidence(taskId)
getAcceptancePolicy()
getPolicyAcknowledgementStatus(projectId, policy)
acknowledgePolicy(projectId, policy)
recordAcceptance(runId, decision, reason?)
recordKnowledgeFeedback(candidateId, value, note?)
```

SSE parser tests must handle partial UTF-8 chunks, multiple events per chunk, heartbeat comments, duplicate sequence ids, reconnect cursor, JSON parse failure as a visible stream error, and terminal close.

Security tests must assert:

- authenticated SSE GET sends `X-Workbench-Token` from session storage;
- the token never appears in the stream URL or `after_seq` query;
- missing token leaves the header absent and surfaces backend `401` rather than silently downgrading;
- normal read-only GET functions still do not attach the write token.

- [ ] **Step 2: Run frontend tests and verify RED**

```bash
cd apps/workbench-web
npm test -- src/api/client.test.ts src/features/runs/runEventStream.test.ts
```

Expected: FAIL because APIs/parser do not exist.

- [ ] **Step 3: Add DTOs and authenticated stream fetch**

Keep ordinary GET behavior unchanged. Add a dedicated helper:

```ts
export function authenticatedWorkbenchFetch(
  input: RequestInfo | URL,
  init: RequestInit = {},
  fetcher: FetchLike = fetch
) { /* always attach X-Workbench-Token */ }
```

Use it only for SSE and authenticated commands. Never put the token in query parameters.

- [ ] **Step 4: Implement pure parser and React hook**

`runEventStream.ts` owns byte decoding and event framing. `useRunEventStream` owns abort/reconnect/backoff and deduplicates by sequence. The hook stops reconnecting after a terminal event or explicit component unmount.

- [ ] **Step 5: Run API/parser tests and typecheck**

```bash
cd apps/workbench-web
npm test -- src/api/client.test.ts src/features/runs/runEventStream.test.ts
npm run typecheck
```

Expected: PASS.

- [ ] **Step 6: Commit Task 12**

```bash
git add apps/workbench-web/src/api apps/workbench-web/src/features/runs
git commit -m "feat: add run and evidence web client"
```

### Task 13: Build the Run Workspace and Event Timeline

**Files:**

- Create: `apps/workbench-web/src/features/runs/RunWorkspace.tsx`
- Create: `apps/workbench-web/src/features/runs/RunWorkspace.test.tsx`
- Create: `apps/workbench-web/src/features/runs/RunStageStrip.tsx`
- Create: `apps/workbench-web/src/features/runs/RunEventTimeline.tsx`
- Create: `apps/workbench-web/src/features/evidence/ChangeSummaryThread.tsx`
- Create: `apps/workbench-web/src/features/runs/useTaskExecution.ts`
- Create: `apps/workbench-web/src/styles/execution.css`
- Modify: `apps/workbench-web/src/main.tsx`

- [ ] **Step 1: Write failing run workspace tests**

Assert:

- stages are fixed-size and map persisted events to Planning/Execution/Verification/Review/Evidence;
- high-signal events show by default;
- Maker/Checker rows expand without resizing control bars;
- cancel is available only for active run states and calls `cancelRun` once;
- passed run shows change summary and delegates final decision controls to the next task;
- blocked/failed/cancelled states retain evidence access;
- reload state can render before SSE reconnect.

- [ ] **Step 2: Run component tests and verify RED**

```bash
cd apps/workbench-web
npm test -- src/features/runs/RunWorkspace.test.tsx
```

Expected: FAIL.

- [ ] **Step 3: Implement task execution controller**

`useTaskExecution(taskId)` owns start, latest run/evidence refresh, stream cursor, cancel, and terminal refresh. It does not own project/demand discovery state and does not duplicate `AppShell` selection logic.

- [ ] **Step 4: Implement Codex-like execution surface**

Use lucide icons, compact stage strip, chronological timeline, and stable dimensions. No marketing cards, nested cards, line-level diff UI, or explanatory feature copy. Add styles in `execution.css` rather than growing the existing 1600-line `app.css` further.

- [ ] **Step 5: Run component tests, typecheck, and build**

```bash
cd apps/workbench-web
npm test -- src/features/runs/RunWorkspace.test.tsx
npm run typecheck
npm run build
```

Expected: PASS.

- [ ] **Step 6: Commit Task 13**

```bash
git add apps/workbench-web/src/features/runs apps/workbench-web/src/features/evidence/ChangeSummaryThread.tsx apps/workbench-web/src/styles/execution.css apps/workbench-web/src/main.tsx
git commit -m "feat: add task run workspace"
```

### Task 14: Build Evidence, Acceptance, and Knowledge Inspector

**Files:**

- Create: `apps/workbench-web/src/features/evidence/EvidenceInspector.tsx`
- Create: `apps/workbench-web/src/features/evidence/EvidenceInspector.test.tsx`
- Create: `apps/workbench-web/src/features/evidence/EvidenceArtifactViewer.tsx`
- Create: `apps/workbench-web/src/features/acceptance/AcceptancePolicyGate.tsx`
- Create: `apps/workbench-web/src/features/acceptance/AcceptanceBar.tsx`
- Create: `apps/workbench-web/src/features/acceptance/AcceptanceBar.test.tsx`
- Create: `apps/workbench-web/src/features/acceptance/AcceptanceRecordView.tsx`
- Create: `apps/workbench-web/src/features/knowledge/KnowledgeCandidateCard.tsx`
- Create: `apps/workbench-web/src/features/knowledge/KnowledgeCandidateCard.test.tsx`

- [ ] **Step 1: Write failing Evidence inspector tests**

Assert rendering for valid, missing, hash-mismatched, and invalid-path artifacts; binding integrity; command/browser evidence; Checker matrices/findings; changed files; and selected Markdown/JSON artifact content.

- [ ] **Step 2: Write failing Acceptance tests**

Assert:

- decision controls appear only for complete passed evidence;
- unacknowledged `system.acceptance@1` shows exact id/version/hash and only the acknowledgement action;
- Accept submits `accepted` without inventing a reason;
- Request changes opens inline composer and requires trimmed reason;
- submission re-fetches evidence before posting;
- immutable acceptance record replaces controls after success.

- [ ] **Step 3: Write failing Knowledge feedback tests**

Assert icon buttons have tooltips and accessible labels, call `+1/-1` once, and become immutable after feedback.

- [ ] **Step 4: Run component tests and verify RED**

```bash
cd apps/workbench-web
npm test -- src/features/evidence/EvidenceInspector.test.tsx src/features/acceptance/AcceptanceBar.test.tsx src/features/knowledge/KnowledgeCandidateCard.test.tsx
```

Expected: FAIL.

- [ ] **Step 5: Implement focused components**

Keep artifact path display relative; never expose absolute target-project paths. Color is not the only status signal. `Request changes` records and displays the reason but never calls start-run.

- [ ] **Step 6: Run component tests and typecheck**

```bash
cd apps/workbench-web
npm test -- src/features/evidence/EvidenceInspector.test.tsx src/features/acceptance/AcceptanceBar.test.tsx src/features/knowledge/KnowledgeCandidateCard.test.tsx
npm run typecheck
```

Expected: PASS.

- [ ] **Step 7: Commit Task 14**

```bash
git add apps/workbench-web/src/features/evidence apps/workbench-web/src/features/acceptance apps/workbench-web/src/features/knowledge
git commit -m "feat: add evidence and acceptance controls"
```

### Task 15: Integrate the Workbench Shell and Verify the Full UI Flow

**Files:**

- Modify: `apps/workbench-web/src/layout/AppShell.tsx`
- Modify: `apps/workbench-web/src/layout/AppShell.test.tsx`
- Modify: `apps/workbench-web/src/layout/InspectorPanel.tsx`
- Modify: `apps/workbench-web/src/styles/execution.css`
- Modify: `apps/workbench-web/src/styles/app.css` only for existing shell selectors that cannot live in `execution.css`
- Modify: `apps/workbench-web/src/features/contracts/LoopContractReview.tsx`
- Modify: `apps/workbench-web/src/features/contracts/LoopContractReview.test.tsx`

- [ ] **Step 1: Write failing shell integration tests**

Cover:

- unconfirmed contract keeps Run disabled;
- confirmed Run button calls backend instead of placeholder error;
- starting switches center pane from contract review to Run Workspace;
- selecting/reloading a demand restores latest run/evidence;
- active stream remains bound to selected demand/task and aborts on selection change;
- Inspector gains Evidence tab without removing Readiness/Source/Contract;
- passed run displays AcceptanceBar; accepted and change-requested records restore after reload;
- Request changes does not start a new task;
- mobile DOM order places run workspace before inspector content.

- [ ] **Step 2: Run shell tests and verify RED**

```bash
cd apps/workbench-web
npm test -- src/layout/AppShell.test.tsx src/features/contracts/LoopContractReview.test.tsx
```

Expected: FAIL on the current coordinator placeholder and missing evidence state.

- [ ] **Step 3: Integrate without moving runtime authority into React**

Extend `WorkbenchApi` injection with the new methods. `AppShell` chooses which surface to render and passes controller state; backend remains authoritative for all statuses. Remove the obsolete “coordinator not connected” placeholder.

- [ ] **Step 4: Finish responsive and accessibility states**

Verify no horizontal overflow at 1440px and 390px, no overlapping fixed controls, long hashes wrap, focus remains visible, icon-only buttons have labels/tooltips, and status changes use text/icon in addition to color.

- [ ] **Step 5: Run all frontend verification**

```bash
cd apps/workbench-web
npm test
npm run typecheck
npm run build
```

Expected: all PASS. There is no lint script in the current package, so do not claim lint was run.

- [ ] **Step 6: Run local smoke flow with scripted backend runtime**

Start the deterministic `accept` smoke backend and frontend in separate terminals. Open the exact local URL printed by the backend; do not paste that URL/token into test logs, commits, or chat:

```bash
cd apps/workbench-api && cargo run --example evidence_acceptance_smoke -- accept
cd apps/workbench-web && npm run dev
```

Verify in the browser:

```text
confirmed contract -> Run -> live timeline -> evidence -> Acceptance policy acknowledgement
-> Accept -> immutable record -> candidate -> +1/-1
```

Stop the accept backend, then start the independent change-request scenario:

```bash
cd apps/workbench-api && cargo run --example evidence_acceptance_smoke -- change-requested
```

Open its newly printed URL and verify Request changes requires a reason, records it, starts no new run, and remains execution-locked. This scenario must not reuse the accepted scenario's DB or project directory.

- [ ] **Step 7: Commit Task 15**

```bash
git add apps/workbench-web/src
git commit -m "feat: close evidence acceptance workbench loop"
```

### Chunk 4 Verification

- [ ] Run:

```bash
cd apps/workbench-web
npm test
npm run typecheck
npm run build
cd ../..
git diff --check
```

Expected: all PASS and diff check clean.

---

## Final Verification and Completion Evidence

- [ ] **Run the complete backend verification from the API crate**

```bash
cd apps/workbench-api
cargo fmt --all
cargo test --all-targets --no-fail-fast
cargo clippy --all-targets -- -D warnings
cargo fmt --all -- --check
```

- [ ] **Run the complete frontend verification**

```bash
cd ../workbench-web
npm test
npm run typecheck
npm run build
```

- [ ] **Run repository integrity checks**

```bash
cd ../..
git diff --check
git status --short
```

- [ ] **Inspect required vertical-slice evidence**

Run the deterministic automated inspection first:

```bash
cd apps/workbench-api
cargo test --test evidence_acceptance_vertical_slice -- --nocapture
```

The test must assert all of the following before it reports PASS:

```text
confirmed Task Loop Contract binding
durable run and ordered event log
verification evidence.md / test-output.md / browser-check.md
reviewer.md and manifest.json
change-summary.md and file-changes.md
explicit Acceptance policy acknowledgement
immutable Accept or Request changes record
one suggested Knowledge Candidate for accepted flow
one immutable +1/-1 feedback record
successful reload from SQLite plus .ai-dev projections
```

Then run both smoke examples from Task 11 and inspect the Evidence tab in the browser. Pass criteria: every listed artifact displays `valid`, binding integrity is current, the recorded decision is immutable after reload, and the feedback control is immutable after one choice. Do not manually inspect the SQLite file with ad hoc SQL containing the generated token or absolute project contents; the integration test is the machine-verifiable SQLite/projection consistency check.

- [ ] **Request final code review**

Use `@superpowers:requesting-code-review` against the authoritative spec and this plan. Resolve blocking findings, re-run affected tests, then re-run the complete verification commands above.

- [ ] **Commit final review-only fixes when they exist**

For every blocking review finding, first add a focused regression test and run it to observe the failure. Implement the smallest fix, run that test to GREEN, then rerun the affected subsystem and the complete verification commands above. List the exact test and production files changed by the review, stage only those explicit paths, and commit them as:

```bash
git commit -m "fix: address evidence acceptance review"
```

Do not create an empty commit and do not use a broad `git add .` that could include unrelated user changes.

Do not push. Do not mark the overall MVP complete merely because Task 15 passes; browser verification for UI-changing target tasks and Change Intake remain explicit follow-on work.
