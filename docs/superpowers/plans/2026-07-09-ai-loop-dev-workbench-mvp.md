# AI Loop Dev Workbench MVP Implementation Plan

> **For agentic workers:** REQUIRED: Use superpowers:subagent-driven-development if subagents are explicitly authorized by the user and available, or superpowers:executing-plans in the current session. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build a personal local Web workbench that turns a vague demand into a confirmed Source of Truth, Loop Contract, Codex-backed task loop, verification evidence, and final acceptance record.

**Architecture:** A local React/Vite frontend talks to a Rust/Axum backend over HTTP and Server-Sent Events. SQLite stores UI indexes, workflow state, comments, runs, and knowledge metadata, while synchronized Markdown files under each target project's `.ai-dev/` directory remain the execution-facing source of truth. Agent execution is isolated behind an `AgentAdapter` trait, with a Codex CLI adapter as the first MVP implementation.

**Tech Stack:** Rust, Axum, Tokio, SQLx or rusqlite, SQLite, React, TypeScript, Vite, TanStack Query, SSE, Markdown files, Codex CLI.

---

## Project Goal Summary

The project is a local engineering workbench for loop-driven AI development. It should help one human convert a vague product idea into a clarified, frozen, executable development contract, then let Codex autonomously implement a bounded task while the workbench records tests, browser verification, change summaries, decision pauses, and acceptance evidence.

The core principle is **Definition Before Autonomy**:

- before execution, AI must keep asking until PRD, architecture, UI, test plan, acceptance criteria, decision boundary, and Loop Contract are sufficiently clear;
- after the user confirms a Loop Contract, AI should make ordinary implementation decisions inside the agreed boundary;
- when AI hits missing scope, repeated failures, architecture/product uncertainty, permission/security risk, or a contract violation, it must pause and ask the user.

MVP is intentionally local and personal. It is not a SaaS platform, not CI/CD, not a hosted agent runner, not a mobile app builder, and not a line-level code review tool.

## Product Phases

### Phase 0: Repository Skeleton and Local Runtime

Purpose: create the minimum app shell and shared conventions without implementing autonomous execution yet.

Deliverables:

- `apps/workbench-api/`: Rust/Axum backend crate.
- `apps/workbench-web/`: React/Vite frontend app.
- `docs/architecture/LOCAL_RUNTIME.md`: how the local workbench is started and where data lives.
- `docs/product/MVP_VERTICAL_SLICE.md`: concise statement of the first end-to-end slice.
- `examples/target-project/.ai-dev/`: sample project execution context fixture.
- `data/`: ignored local SQLite runtime directory, documented but not committed with real state.

Done when:

- backend starts locally;
- frontend starts locally;
- frontend can call a backend health endpoint;
- no agent execution exists yet.

### Phase 1: Core Domain, SQLite, and File Source of Truth

Purpose: define the durable state model and synchronize workflow state to `.ai-dev/` Markdown files.

Deliverables:

- SQLite schema for projects, demands, source snapshots, loop contracts, stories, tasks, runs, evidence, decisions, comments, knowledge candidates, and UI state.
- Rust domain models and repository layer.
- Markdown writer/reader for `.ai-dev/` project files.
- Single-active-demand invariant per project.
- Contract gate invariant: no task run can start unless the linked Loop Contract is confirmed.

Done when:

- a local project can be registered;
- a draft demand can be created;
- Source of Truth files can be generated and updated;
- a confirmed Loop Contract can be persisted;
- attempts to start a run without a confirmed contract fail with a typed domain error.

### Phase 2: React Workbench Board and Confirmation UX

Purpose: expose the workflow as an engineering board similar in feel to the Codex app.

Deliverables:

- Project sidebar.
- Active demand view.
- Source of Truth side panel.
- Demand discovery workspace.
- User story and internal task board.
- Loop Contract review/confirm screen.
- Decision queue for exceptions.
- Evidence drawer and change summary thread.

Done when:

- the user can create/select a project;
- enter a vague demand;
- view generated Source of Truth drafts;
- review and confirm a Loop Contract;
- see task states and evidence placeholders.

### Phase 3: Demand Discovery MVP

Purpose: turn a vague demand into minimal frozen planning artifacts before automation.

MVP can start with a deterministic/manual-assist loop instead of a full LLM demand agent. The important product behavior is the gate: execution is not allowed until readiness is explicit.

Deliverables:

- demand readiness checklist;
- question/answer records;
- draft PRD, architecture, UI spec, test plan, acceptance file generation;
- user confirmation flow for freezing Source of Truth;
- split one demand into 2-3 user stories and 1-3 internal tasks;
- generated Loop Contract draft for a selected task.

Done when:

- a vague demand can become a frozen minimal Source of Truth;
- one user story can produce one executable internal task;
- the generated Loop Contract must be explicitly confirmed by the user.

### Phase 4: AgentAdapter and Codex CLI Task Loop

Purpose: run one Codex-backed task loop behind a stable adapter interface.

Deliverables:

- `AgentAdapter` trait.
- `CodexCliAdapter`.
- task context writer.
- process runner with streaming output.
- cancellation support.
- run summary collector.
- file change collector.
- retry/stop policy evaluator.

Done when:

- the backend can prepare a task workspace/context;
- run Codex CLI for one internal task;
- stream run output to the UI;
- persist run state transitions;
- stop on success, failure threshold, cancel, or contract violation.

### Phase 5: Verification Runner and Evidence

Purpose: make completion evidence-based rather than agent-claimed.

Deliverables:

- verification command registry per project/task;
- unit/integration/E2E/browser verification runner;
- console error capture for browser checks if a UI project is involved;
- screenshot artifact registration;
- evidence Markdown and SQLite index synchronization;
- change summary generation inputs.

Done when:

- each completed task has commands run, statuses, timestamps, and artifacts;
- failures are classified into retryable, blocking, or needs-human-decision;
- UI shows evidence linked to the task and run.

### Phase 6: Acceptance and Knowledge Candidate

Purpose: close the MVP loop with human acceptance and optional reusable learning.

Deliverables:

- final acceptance screen;
- task-level change summary thread;
- demand-level evidence summary;
- knowledge candidate extraction placeholder;
- +1/-1 feedback on a candidate;
- accepted/rejected demand state.

Done when:

- a user can approve or reject the completed slice;
- a knowledge candidate is recorded with source project/task and feedback;
- the workbench can show the whole chain from demand to evidence.

## Local Web Workbench Architecture

Runtime shape:

```text
Workbench Web (React/Vite)
  -> HTTP JSON API for commands and queries
  -> SSE stream for agent run logs and task state updates

Workbench API (Rust/Axum)
  -> SQLite global local database
  -> .ai-dev/ Markdown files inside target projects
  -> AgentAdapter implementations
  -> Verification Runner

Target Project
  -> normal project files
  -> .ai-dev/ execution context
```

Backend responsibilities:

- enforce workflow invariants;
- own SQLite migrations and repositories;
- write and read `.ai-dev/` files;
- adapt Codex CLI process execution;
- stream run events;
- register evidence artifacts.

Frontend responsibilities:

- make state visible;
- collect user confirmations and decisions;
- show progress, logs, contract status, and evidence;
- avoid pretending automation is allowed before the contract gate.

The frontend should be quiet, dense, and engineering-oriented. Prefer a Codex-like sidebar, active thread/work area, board columns, compact task strips, and evidence panels over a marketing-style dashboard.

## Rust/Axum Backend Plan

Backend module map:

```text
apps/workbench-api/
  Cargo.toml
  src/
    main.rs
    app.rs
    config.rs
    error.rs
    routes/
      mod.rs
      health.rs
      projects.rs
      demands.rs
      source_of_truth.rs
      loop_contracts.rs
      tasks.rs
      runs.rs
      evidence.rs
      decisions.rs
      knowledge.rs
      events.rs
    domain/
      mod.rs
      ids.rs
      project.rs
      demand.rs
      source_of_truth.rs
      loop_contract.rs
      story.rs
      task.rs
      run.rs
      evidence.rs
      decision.rs
      knowledge.rs
    db/
      mod.rs
      migrations.rs
      repositories/
        mod.rs
        projects.rs
        demands.rs
        source_of_truth.rs
        loop_contracts.rs
        tasks.rs
        runs.rs
        evidence.rs
        decisions.rs
        knowledge.rs
    ai_dev_fs/
      mod.rs
      layout.rs
      markdown.rs
      sync.rs
      templates.rs
    agent/
      mod.rs
      adapter.rs
      codex_cli.rs
      task_context.rs
      process.rs
      events.rs
    verification/
      mod.rs
      runner.rs
      browser.rs
      evidence_writer.rs
    services/
      mod.rs
      project_service.rs
      demand_service.rs
      contract_service.rs
      task_service.rs
      run_service.rs
      acceptance_service.rs
```

API route groups:

- `GET /api/health`
- `POST /api/projects`
- `GET /api/projects`
- `GET /api/projects/:project_id`
- `POST /api/projects/:project_id/demands`
- `GET /api/projects/:project_id/demands`
- `GET /api/demands/:demand_id`
- `POST /api/demands/:demand_id/discovery/questions`
- `POST /api/demands/:demand_id/source-of-truth/draft`
- `POST /api/demands/:demand_id/source-of-truth/freeze`
- `POST /api/demands/:demand_id/stories`
- `POST /api/tasks`
- `POST /api/tasks/:task_id/loop-contract`
- `POST /api/loop-contracts/:contract_id/confirm`
- `POST /api/tasks/:task_id/runs`
- `POST /api/runs/:run_id/cancel`
- `GET /api/runs/:run_id/events`
- `GET /api/tasks/:task_id/evidence`
- `POST /api/decisions/:decision_id/resolve`
- `POST /api/knowledge-candidates/:candidate_id/feedback`

## SQLite Data Model

Initial tables:

```text
projects
  id
  name
  root_path
  ai_dev_path
  status
  created_at
  updated_at

demands
  id
  project_id
  title
  raw_text
  status
  active
  readiness_json
  created_at
  updated_at

source_of_truth_snapshots
  id
  demand_id
  version
  status
  project_sot_path
  prd_path
  architecture_path
  ui_spec_path
  test_plan_path
  acceptance_path
  summary
  created_at
  confirmed_at

loop_contracts
  id
  project_id
  demand_id
  task_id
  version
  status
  loop_type
  goal
  inputs_json
  allowed_actions_json
  forbidden_actions_json
  success_criteria_json
  stop_conditions_json
  violation_conditions_json
  retry_policy_json
  human_decision_points_json
  evidence_required_json
  downstream_effects_json
  decision_boundary_json
  created_at
  confirmed_at

user_stories
  id
  demand_id
  title
  body
  status
  acceptance_criteria_json
  sort_order
  created_at
  updated_at

internal_tasks
  id
  story_id
  demand_id
  project_id
  loop_contract_id
  title
  body
  status
  task_context_path
  sort_order
  created_at
  updated_at

runs
  id
  task_id
  loop_contract_id
  adapter_kind
  status
  attempt
  started_at
  finished_at
  exit_code
  summary
  stop_reason
  token_usage_json
  metadata_json

run_events
  id
  run_id
  seq
  event_type
  payload_json
  created_at

evidence_items
  id
  project_id
  demand_id
  task_id
  run_id
  kind
  title
  status
  command
  artifact_path
  summary
  metadata_json
  created_at

decisions
  id
  project_id
  demand_id
  task_id
  run_id
  status
  reason
  question
  options_json
  resolution
  created_at
  resolved_at

comments
  id
  project_id
  demand_id
  task_id
  run_id
  parent_id
  author_kind
  body
  created_at

change_summaries
  id
  task_id
  run_id
  summary_path
  status
  created_at

knowledge_candidates
  id
  project_id
  demand_id
  task_id
  title
  body
  status
  source_kind
  usage_count
  metadata_json
  created_at

feedback
  id
  knowledge_candidate_id
  value
  note
  created_at

ui_state
  key
  value_json
  updated_at

agent_adapters
  id
  kind
  display_name
  enabled
  config_json
  created_at
  updated_at
```

Critical constraints:

- at most one `demands.active = true` for a project where status is executing;
- `runs` require a confirmed `loop_contracts.status = confirmed`;
- `internal_tasks.loop_contract_id` must point to the confirmed contract used for execution;
- evidence is append-only for completed runs.

## React/Vite Frontend Plan

Frontend module map:

```text
apps/workbench-web/
  package.json
  vite.config.ts
  tsconfig.json
  src/
    main.tsx
    App.tsx
    styles/
      tokens.css
      app.css
    api/
      client.ts
      events.ts
      projects.ts
      demands.ts
      sourceOfTruth.ts
      loopContracts.ts
      tasks.ts
      runs.ts
      evidence.ts
    routes/
      WorkbenchRoute.tsx
      ProjectRoute.tsx
      DemandRoute.tsx
    layout/
      AppShell.tsx
      ProjectSidebar.tsx
      TopBar.tsx
      InspectorPanel.tsx
    features/
      projects/
        ProjectCreateDialog.tsx
        ProjectList.tsx
      demands/
        DemandComposer.tsx
        ActiveDemandHeader.tsx
        DiscoveryPanel.tsx
        ReadinessChecklist.tsx
      source-of-truth/
        SourceOfTruthPanel.tsx
        SourceFileTabs.tsx
        FreezeBanner.tsx
      contracts/
        LoopContractReview.tsx
        DecisionBoundaryCard.tsx
        ContractConfirmBar.tsx
      board/
        EngineeringBoard.tsx
        UserStoryCard.tsx
        TaskCard.tsx
        TaskProgressStrip.tsx
      runs/
        RunConsole.tsx
        RunStatusBadge.tsx
        RunControls.tsx
      evidence/
        EvidenceDrawer.tsx
        EvidenceList.tsx
        ChangeSummaryThread.tsx
      decisions/
        DecisionQueue.tsx
        DecisionPrompt.tsx
      knowledge/
        KnowledgeCandidateCard.tsx
    types/
      api.ts
      domain.ts
```

Main views:

- project list/sidebar;
- active demand board;
- discovery and readiness panel;
- Source of Truth side panel;
- Loop Contract review;
- task run console;
- evidence/change summary drawer;
- exception-only decision queue.

Important UI rules:

- one active executing demand per project must be visually obvious;
- unconfirmed contract state must disable run actions;
- task strip colors: green passed, flashing green running, red failed/blocked, orange warning, light gray not started;
- decision queue should show only boundary exceptions, not routine implementation choices.

## AgentAdapter and Codex CLI MVP

Trait shape:

```text
AgentAdapter
  kind() -> AgentKind
  check_available() -> AdapterAvailability
  prepare_workspace(TaskRunRequest) -> PreparedWorkspace
  write_task_context(PreparedWorkspace, TaskContext) -> TaskContextRef
  run(PreparedWorkspace, RunCommand, EventSink) -> RunResult
  collect_file_changes(PreparedWorkspace) -> FileChangeSummary
  cancel(RunId) -> CancelResult
```

Codex CLI MVP behavior:

- verify `codex` is available without reading secrets;
- run from the target project directory or configured task workspace;
- pass a generated task prompt that references `.ai-dev/source-of-truth`, `.ai-dev/tasks`, and `.ai-dev/loop-contracts`;
- stream stdout/stderr as `run_events`;
- classify exit status;
- collect changed files using git when available, otherwise filesystem timestamps or a conservative changed-file summary;
- never approve its own completion without Verification Runner evidence.

MVP can start without parallel worktrees because the product constraint says one active demand per project. Worktrees can be added later for task isolation or future parallelism.

## `.ai-dev` File Structure

Target project layout:

```text
.ai-dev/
  source-of-truth/
    PROJECT_SOURCE_OF_TRUTH.md
    PRD.md
    ARCHITECTURE.md
    UI_SPEC.md
    TEST_PLAN.md
    ACCEPTANCE.md
  demands/
    DEMAND-0001/
      demand.md
      discovery.md
      readiness.md
      stories.md
      freeze-record.md
  loop-contracts/
    CONTRACT-0001.md
  tasks/
    TASK-0001/
      task.md
      task-context.md
      progress.md
      findings.md
      decisions.md
  evidence/
    TASK-0001/
      RUN-0001/
        evidence.md
        test-output.md
        browser-check.md
        screenshots/
  changes/
    TASK-0001/
      RUN-0001/
        change-summary.md
        file-changes.md
  decisions/
    DECISION-0001.md
  knowledge/
    candidates.md
```

File ownership:

- SQLite owns indexes, statuses, relationships, comments, UI state, and run events.
- Markdown owns execution context and human-readable audit trail.
- Backend sync code must keep both aligned.
- Agents read Markdown; the UI reads SQLite plus Markdown previews.

## First Vertical Slice

Scenario:

```text
create project
-> enter vague demand
-> generate clarification questions
-> record user answers
-> produce minimal Source of Truth drafts
-> freeze Source of Truth
-> split into 2-3 user stories
-> select one user story and one internal task
-> generate Loop Contract
-> user confirms Loop Contract
-> run Codex-backed task loop
-> run verification
-> show evidence and change summary
-> user accepts
-> record one knowledge candidate with +1/-1
```

Slice implementation order:

1. Health endpoint and frontend shell.
2. Project registration and `.ai-dev` initializer.
3. Demand create/read and active-demand guard.
4. Source of Truth file generation.
5. Loop Contract create/confirm and no-contract execution guard.
6. Story/task generation as deterministic backend actions.
7. Codex adapter availability check and dry-run event streaming.
8. Real Codex CLI run for one task.
9. Verification command runner.
10. Evidence and change summary UI.
11. Acceptance and knowledge feedback.

## First Stage Files and Modules

Create these first, before any agent automation:

```text
docs/
  architecture/
    LOCAL_RUNTIME.md
  product/
    MVP_VERTICAL_SLICE.md

apps/
  workbench-api/
    Cargo.toml
    src/
      main.rs
      app.rs
      config.rs
      error.rs
      routes/
        mod.rs
        health.rs
      domain/
        mod.rs
        ids.rs
      db/
        mod.rs
        migrations.rs
      ai_dev_fs/
        mod.rs
        layout.rs
        templates.rs
  workbench-web/
    package.json
    vite.config.ts
    tsconfig.json
    index.html
    src/
      main.tsx
      App.tsx
      styles/
        tokens.css
        app.css
      api/
        client.ts
      layout/
        AppShell.tsx
        ProjectSidebar.tsx
        InspectorPanel.tsx

examples/
  target-project/
    .ai-dev/
      source-of-truth/
        PROJECT_SOURCE_OF_TRUTH.md
        PRD.md
        ARCHITECTURE.md
        UI_SPEC.md
        TEST_PLAN.md
        ACCEPTANCE.md
```

Phase 1 should not create:

- Codex CLI execution code;
- verification runner;
- knowledge extraction;
- worktree orchestration;
- CI/CD or deployment files;
- multi-user auth.

## Chunk 1: Skeleton and Runtime Contract

### Task 1: Document the Local Runtime

**Files:**

- Create: `docs/architecture/LOCAL_RUNTIME.md`
- Create: `docs/product/MVP_VERTICAL_SLICE.md`

- [ ] Step 1: Write `LOCAL_RUNTIME.md` with local process topology, storage paths, and safety boundaries.
- [ ] Step 2: Write `MVP_VERTICAL_SLICE.md` with the one-demand, one-task Codex-backed loop scenario.
- [ ] Step 3: Confirm both docs explicitly state that no automation can run without a confirmed Loop Contract.
- [ ] Step 4: Confirm both docs exclude CI/CD, K8s/VM deployment, multi-user SaaS, mobile, and line-level diff comments.

### Task 2: Create Backend App Shell

**Files:**

- Create: `apps/workbench-api/Cargo.toml`
- Create: `apps/workbench-api/src/main.rs`
- Create: `apps/workbench-api/src/app.rs`
- Create: `apps/workbench-api/src/config.rs`
- Create: `apps/workbench-api/src/error.rs`
- Create: `apps/workbench-api/src/routes/mod.rs`
- Create: `apps/workbench-api/src/routes/health.rs`

- [ ] Step 1: Add Rust crate with Axum/Tokio dependencies.
- [ ] Step 2: Add config struct for bind address and database path using placeholders or defaults only.
- [ ] Step 3: Add typed app error.
- [ ] Step 4: Add `/api/health`.
- [ ] Step 5: Run backend formatting and tests.

### Task 3: Create Frontend App Shell

**Files:**

- Create: `apps/workbench-web/package.json`
- Create: `apps/workbench-web/vite.config.ts`
- Create: `apps/workbench-web/tsconfig.json`
- Create: `apps/workbench-web/index.html`
- Create: `apps/workbench-web/src/main.tsx`
- Create: `apps/workbench-web/src/App.tsx`
- Create: `apps/workbench-web/src/styles/tokens.css`
- Create: `apps/workbench-web/src/styles/app.css`
- Create: `apps/workbench-web/src/api/client.ts`
- Create: `apps/workbench-web/src/layout/AppShell.tsx`
- Create: `apps/workbench-web/src/layout/ProjectSidebar.tsx`
- Create: `apps/workbench-web/src/layout/InspectorPanel.tsx`

- [ ] Step 1: Add Vite React TypeScript app.
- [ ] Step 2: Add API client for `/api/health`.
- [ ] Step 3: Build Codex-like local workbench shell: sidebar, main board region, inspector panel.
- [ ] Step 4: Add empty states for no project and no active demand.
- [ ] Step 5: Run frontend lint/typecheck/build.

### Task 4: Add `.ai-dev` Layout Utilities and Fixture

**Files:**

- Create: `apps/workbench-api/src/ai_dev_fs/mod.rs`
- Create: `apps/workbench-api/src/ai_dev_fs/layout.rs`
- Create: `apps/workbench-api/src/ai_dev_fs/templates.rs`
- Create: `examples/target-project/.ai-dev/source-of-truth/PROJECT_SOURCE_OF_TRUTH.md`
- Create: `examples/target-project/.ai-dev/source-of-truth/PRD.md`
- Create: `examples/target-project/.ai-dev/source-of-truth/ARCHITECTURE.md`
- Create: `examples/target-project/.ai-dev/source-of-truth/UI_SPEC.md`
- Create: `examples/target-project/.ai-dev/source-of-truth/TEST_PLAN.md`
- Create: `examples/target-project/.ai-dev/source-of-truth/ACCEPTANCE.md`

- [ ] Step 1: Define canonical `.ai-dev` paths.
- [ ] Step 2: Define minimal Markdown templates.
- [ ] Step 3: Add tests for path construction and required file names.
- [ ] Step 4: Add the sample fixture for manual inspection.

## Chunk 2: Domain and Database

### Task 5: Add Domain Types

**Files:**

- Create: `apps/workbench-api/src/domain/project.rs`
- Create: `apps/workbench-api/src/domain/demand.rs`
- Create: `apps/workbench-api/src/domain/source_of_truth.rs`
- Create: `apps/workbench-api/src/domain/loop_contract.rs`
- Create: `apps/workbench-api/src/domain/story.rs`
- Create: `apps/workbench-api/src/domain/task.rs`
- Create: `apps/workbench-api/src/domain/run.rs`
- Create: `apps/workbench-api/src/domain/evidence.rs`
- Create: `apps/workbench-api/src/domain/decision.rs`
- Create: `apps/workbench-api/src/domain/knowledge.rs`

- [ ] Step 1: Add strongly typed IDs and enums.
- [ ] Step 2: Add statuses for demand, contract, task, run, evidence, and decision.
- [ ] Step 3: Add contract readiness and decision boundary structs.
- [ ] Step 4: Add serialization tests for public API shapes.

### Task 6: Add SQLite Migrations and Repositories

**Files:**

- Create: `apps/workbench-api/migrations/0001_initial.sql`
- Create: `apps/workbench-api/src/db/repositories/mod.rs`
- Create repository files under `apps/workbench-api/src/db/repositories/`

- [ ] Step 1: Create initial schema.
- [ ] Step 2: Add project repository.
- [ ] Step 3: Add demand repository with single-active-demand transaction.
- [ ] Step 4: Add Loop Contract repository.
- [ ] Step 5: Add task/run/evidence repositories.
- [ ] Step 6: Add database tests for invariants.

## Chunk 3: Source of Truth and Contract Gates

### Task 7: Implement Source of Truth Sync

**Files:**

- Create: `apps/workbench-api/src/ai_dev_fs/markdown.rs`
- Create: `apps/workbench-api/src/ai_dev_fs/sync.rs`
- Create: `apps/workbench-api/src/services/project_service.rs`
- Create: `apps/workbench-api/src/services/demand_service.rs`

- [ ] Step 1: Initialize `.ai-dev` in a registered project.
- [ ] Step 2: Write minimal Source of Truth files from a demand draft.
- [ ] Step 3: Freeze a Source of Truth snapshot.
- [ ] Step 4: Add tests that SQLite paths match created Markdown files.

### Task 8: Enforce Loop Contract Before Runs

**Files:**

- Create: `apps/workbench-api/src/services/contract_service.rs`
- Create: `apps/workbench-api/src/services/task_service.rs`
- Create: `apps/workbench-api/src/services/run_service.rs`

- [ ] Step 1: Create Loop Contract draft from a task.
- [ ] Step 2: Confirm Loop Contract only after all required fields exist.
- [ ] Step 3: Reject run creation if contract is missing, draft, rejected, or stale.
- [ ] Step 4: Add tests for the no-contract-no-run rule.

## Chunk 4: Workbench UI for the Gate

### Task 9: Project and Demand UI

**Files:**

- Create project and demand feature components under `apps/workbench-web/src/features/`.
- Modify API client modules under `apps/workbench-web/src/api/`.

- [ ] Step 1: Add project create/select flow.
- [ ] Step 2: Add vague demand composer.
- [ ] Step 3: Show active demand status and readiness checklist.
- [ ] Step 4: Confirm run controls are absent before task/contract exist.

### Task 10: Source of Truth and Contract UI

**Files:**

- Create Source of Truth and contract feature components under `apps/workbench-web/src/features/`.

- [ ] Step 1: Add Source of Truth side panel.
- [ ] Step 2: Add freeze confirmation banner.
- [ ] Step 3: Add Loop Contract review page.
- [ ] Step 4: Add disabled run action until contract status is confirmed.

## Chunk 5: Codex-Backed Task Loop

### Task 11: Add AgentAdapter

**Files:**

- Create: `apps/workbench-api/src/agent/mod.rs`
- Create: `apps/workbench-api/src/agent/adapter.rs`
- Create: `apps/workbench-api/src/agent/task_context.rs`
- Create: `apps/workbench-api/src/agent/events.rs`
- Create: `apps/workbench-api/src/agent/process.rs`

- [ ] Step 1: Define adapter trait and event types.
- [ ] Step 2: Write task context from Source of Truth, task, and Loop Contract.
- [ ] Step 3: Add a fake adapter for tests.
- [ ] Step 4: Verify run event persistence with the fake adapter.

### Task 12: Add Codex CLI Adapter

**Files:**

- Create: `apps/workbench-api/src/agent/codex_cli.rs`

- [ ] Step 1: Check Codex CLI availability.
- [ ] Step 2: Build command invocation from task context.
- [ ] Step 3: Stream stdout/stderr into run events.
- [ ] Step 4: Support cancellation.
- [ ] Step 5: Collect run summary and changed-file summary.

## Chunk 6: Verification, Evidence, Acceptance

### Task 13: Verification Runner

**Files:**

- Create: `apps/workbench-api/src/verification/mod.rs`
- Create: `apps/workbench-api/src/verification/runner.rs`
- Create: `apps/workbench-api/src/verification/browser.rs`
- Create: `apps/workbench-api/src/verification/evidence_writer.rs`

- [ ] Step 1: Run configured shell commands from task contract.
- [ ] Step 2: Store command output summaries.
- [ ] Step 3: Add browser verification placeholder for frontend tasks.
- [ ] Step 4: Write evidence Markdown and SQLite records.

### Task 14: Evidence and Acceptance UI

**Files:**

- Create evidence, decisions, and knowledge feature components under `apps/workbench-web/src/features/`.

- [ ] Step 1: Show run console via SSE.
- [ ] Step 2: Show evidence list and artifacts.
- [ ] Step 3: Show change summary thread.
- [ ] Step 4: Add accept/reject controls.
- [ ] Step 5: Add one knowledge candidate card with +1/-1 feedback.

## Explicit Deferrals

Do not implement in MVP:

- CI/CD;
- K8s, VM, or remote deployment;
- multi-user auth or SaaS tenancy;
- mobile app generation;
- line-level diff comments;
- full Claude Code adapter;
- default parallel task execution;
- autonomous execution without user-confirmed Loop Contract;
- automatic reading of secrets or `.env` files.

## Verification Plan

Minimum verification commands once code exists:

```text
Backend:
  cargo fmt --check
  cargo test
  cargo clippy -- -D warnings

Frontend:
  npm run typecheck
  npm run lint
  npm run build

Vertical slice:
  start backend
  start frontend
  register sample project
  create demand
  freeze Source of Truth
  confirm Loop Contract
  run one fake-adapter task
  run one Codex-adapter task
  inspect evidence and acceptance record
```

Completion evidence for the MVP must include:

- Source of Truth files;
- confirmed Loop Contract file;
- task context;
- run events;
- verification command results;
- browser verification result when UI is involved;
- change summary;
- final acceptance record;
- one knowledge candidate with feedback.
