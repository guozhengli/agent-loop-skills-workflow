# AI Loop Dev Workbench MVP Implementation Plan

> **For agentic workers:** REQUIRED: Use superpowers:subagent-driven-development if subagents are explicitly authorized by the user and available, or superpowers:executing-plans in the current session. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build a personal local Web workbench that turns a vague demand into a confirmed Source of Truth, Loop Contract, Codex-backed task loop, verification evidence, and final acceptance record.

**Architecture:** A local React/Vite frontend talks to a Rust/Axum backend over HTTP and Server-Sent Events. SQLite stores policy acknowledgements, workflow state, autonomous iterations, decisions, evidence, indexes, and knowledge metadata, while versioned Markdown under each target project's `.ai-dev/` directory remains the execution-facing audit trail. Fixed System Loop Contracts govern control-plane loops such as Demand Discovery; task-specific Loop Contracts bind execution to an immutable Source of Truth snapshot. A backend `LoopCoordinator` owns the durable agentic outer loop and uses `AgentAdapter` implementations to invoke Codex CLI or future runtimes.

**Tech Stack:** Rust, Axum, Tokio, rusqlite, SQLite, React, TypeScript, Vite, TanStack Query, SSE, Markdown files, SHA-256 content hashes, Codex CLI.

---

## Project Goal Summary

The project is a local engineering workbench for loop-driven AI development. It should help one human convert a vague product idea into a clarified, frozen, executable development contract, then let Codex autonomously implement a bounded task while the workbench records tests, browser verification, change summaries, decision pauses, and acceptance evidence.

The core principle is **Definition Before Autonomy**:

- before execution, AI must keep asking until PRD, architecture, UI, test plan, acceptance criteria, decision boundary, and Loop Contract are sufficiently clear;
- the initial discovery conversation runs under a fixed, versioned System Loop Contract whose required domains, outputs, boundaries, gates, and confirmations cannot be weakened by a demand;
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
- `docs/contracts/DEMAND_DISCOVERY_LOOP_CONTRACT_V1.md`: fixed first-loop policy.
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
- policy registry, project policy acknowledgements, discovery sessions, checkpoint confirmations, and immutable snapshot hashes;
- Rust domain models and repository layer.
- Markdown writer/reader for `.ai-dev/` project files.
- Single-executing-demand invariant per project, independent from UI selection.
- Contract gate invariant: no task run can start unless the linked Loop Contract is confirmed.

Done when:

- a local project can be registered;
- multiple draft/backlog demands can coexist while at most one demand executes;
- the fixed discovery policy can be acknowledged and attached to a discovery session;
- Source of Truth files can be generated and updated;
- a frozen Source of Truth snapshot cannot be edited and has a reproducible content hash;
- a confirmed Loop Contract can be persisted;
- attempts to start a run without a confirmed contract fail with a typed domain error.

### Phase 2: Fixed Demand Discovery Contract Engine

Purpose: execute the first user-facing requirements loop under `system.demand-discovery@1` without granting project-execution authority.

Deliverables:

- packaged and content-hashed System Loop Contract;
- project policy acknowledgement;
- discovery session state machine;
- required-domain readiness matrix;
- question, answer, assumption, and decision records;
- five explicit confirmation checkpoints;
- demand draft file generation and structural validation;
- immutable Source of Truth snapshot creation;
- story/task generation bound to the snapshot;
- unconfirmed Task Loop Contract draft generation.

Done when:

- discovery cannot start before policy acknowledgement;
- every required domain is confirmed, explicitly not applicable, or blocked;
- discovery cannot write product files or launch project commands;
- freeze and delivery-plan confirmations cannot be inferred by the AI;
- successful completion produces all fixed artifacts and evidence defined by the policy.

### Phase 3: React Workbench Board and Confirmation UX

Purpose: expose the contract-governed workflow as an engineering board similar in feel to the Codex app.

Deliverables:

- Project sidebar and separate selected/executing demand indicators;
- Demand Discovery workspace driven by the fixed policy domains;
- readiness and blocker panel;
- Source of Truth draft/snapshot side panel;
- scope, design, freeze, delivery-plan, and task-contract confirmation screens;
- user story and internal task board;
- decision queue for exceptions;
- evidence drawer and change summary thread.

Done when:

- the user can see the policy version and acknowledgement status;
- the UI cannot skip required domains or confirmation checkpoints;
- the user can inspect exact files before freeze;
- unconfirmed Task Loop Contracts keep all run actions disabled.

### Phase 4: AgentAdapter and Codex CLI Task Loop

Purpose: run one Codex-backed task loop behind a stable adapter interface.

Deliverables:

- `LoopCoordinator` durable iteration state machine.
- `TaskGuard` contract, snapshot, permission, and budget validator.
- structured agent proposal and guard decision protocol.
- `AgentAdapter` trait.
- `CodexCliAdapter`.
- task context writer.
- process runner with streaming output.
- cancellation support.
- run summary collector.
- file change collector.
- retry/stop policy evaluator.
- progress/no-progress evaluator.
- independent Change Reviewer input/output protocol.

Done when:

- the backend can prepare a task workspace/context;
- execute multiple autonomous iterations without routine user prompts;
- automatically authorize ordinary decisions inside the contract and record their rationale;
- run Codex CLI for one internal task;
- stream run output to the UI;
- persist run state transitions;
- stop on success, failure threshold, cancel, or contract violation.
- only the coordinator can mark the task passed after verification and independent review.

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
- accepted/change-requested demand state.

Done when:

- a user can accept the completed slice or request changes with a reason;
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
- own the durable agentic `LoopCoordinator` and `TaskGuard`;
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
      iteration.rs
      agent_proposal.rs
      guard_decision.rs
      reviewer_result.rs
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
    orchestration/
      mod.rs
      coordinator.rs
      task_guard.rs
      progress.rs
      disposition.rs
      reviewer.rs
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
- `GET /api/system-loop-policies/:policy_id/versions/:version`
- `POST /api/projects/:project_id/policy-acknowledgements`
- `POST /api/projects/:project_id/demands`
- `GET /api/projects/:project_id/demands`
- `GET /api/demands/:demand_id`
- `POST /api/demands/:demand_id/discovery-sessions`
- `GET /api/discovery-sessions/:session_id`
- `POST /api/discovery-sessions/:session_id/interactions`
- `POST /api/discovery-sessions/:session_id/domain-statuses`
- `POST /api/discovery-sessions/:session_id/checkpoints/:checkpoint/confirm`
- `POST /api/demands/:demand_id/source-of-truth/draft`
- `POST /api/demands/:demand_id/source-of-truth/freeze`
- `POST /api/demands/:demand_id/stories`
- `POST /api/tasks`
- `POST /api/tasks/:task_id/loop-contract`
- `POST /api/loop-contracts/:contract_id/verification-commands`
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

system_loop_policies
  policy_id
  version
  content_hash
  contract_path
  status
  created_at

project_policy_acknowledgements
  id
  project_id
  policy_id
  policy_version
  policy_hash
  acknowledged_at

demands
  id
  project_id
  title
  raw_text
  status
  is_current
  created_at
  updated_at

discovery_sessions
  id
  project_id
  demand_id
  policy_id
  policy_version
  policy_hash
  acknowledgement_id
  status
  no_progress_count
  created_at
  completed_at

discovery_domain_statuses
  session_id
  domain
  status
  reason
  updated_at

discovery_interactions
  id
  session_id
  sequence
  interaction_type
  body_json
  created_at

confirmation_records
  id
  project_id
  demand_id
  session_id
  checkpoint
  subject_type
  subject_id
  subject_hash
  confirmed_at

source_of_truth_snapshots
  id
  demand_id
  parent_snapshot_id
  discovery_session_id
  policy_id
  policy_version
  policy_hash
  version
  status
  manifest_path
  content_hash
  project_sot_path
  prd_path
  architecture_path
  ui_spec_path
  test_plan_path
  acceptance_path
  decision_boundary_path
  summary
  created_at
  confirmed_at
  confirmation_id

loop_contracts
  id
  project_id
  demand_id
  task_id
  source_snapshot_id
  source_snapshot_hash
  task_context_hash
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
  max_attempts
  max_wall_clock_seconds
  no_progress_attempts
  command_timeout_seconds
  max_output_bytes
  max_agent_turns
  created_at
  confirmed_at

user_stories
  id
  demand_id
  source_snapshot_id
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
  source_snapshot_id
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
  source_snapshot_id
  source_snapshot_hash
  task_context_hash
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

run_iterations
  id
  run_id
  sequence
  status
  observed_state_hash
  started_at
  finished_at

agent_proposals
  id
  iteration_id
  goal
  understanding_json
  planned_steps_json
  expected_files_json
  requested_actions_json
  verification_intent_json
  uncertainty_json
  contract_clauses_json
  created_at

guard_decisions
  id
  iteration_id
  status
  authorized_actions_json
  rejected_actions_json
  reason_json
  created_at

material_agent_decisions
  id
  iteration_id
  decision_class
  category
  decision
  rationale
  authority_source
  created_at

reviewer_results
  id
  iteration_id
  status
  findings_json
  source_snapshot_id
  source_snapshot_hash
  created_at

progress_evaluations
  id
  iteration_id
  progress_status
  signals_json
  no_progress_class
  created_at

coordinator_dispositions
  id
  iteration_id
  disposition
  reason_json
  created_at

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

- at most one demand with `status = executing` per project; `is_current` is independent UI state;
- discovery sessions require an acknowledgement whose policy id, version, and hash match the packaged System Loop Contract;
- all fixed discovery domains and confirmation checkpoints must satisfy `system.demand-discovery@1` before completion;
- frozen Source of Truth snapshots are immutable and content-addressed;
- stories, tasks, Task Loop Contracts, and runs reference one snapshot id and hash;
- `runs` require a confirmed `loop_contracts.status = confirmed`;
- run creation rejects stale snapshot or task-context bindings;
- `internal_tasks.loop_contract_id` must point to the confirmed contract used for execution;
- evidence is append-only for completed runs.
- each coordinator iteration persists proposal, guard, action/result, verification, reviewer, progress, and disposition before another iteration begins;
- maker-agent completion claims never transition a task to passed without coordinator evidence gates.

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

The adapter is a runtime bridge, not the outer-loop owner. The `LoopCoordinator` follows `docs/architecture/AGENTIC_EXECUTION_MODEL.md` and persists each observe/propose/guard/act/inspect/verify/review/decide iteration. If Codex CLI cannot reliably produce a structured proposal before mutation in one invocation, MVP uses a read-only planning call followed by a guard-approved execution call.

Codex CLI MVP behavior:

- verify `codex` is available without reading secrets;
- run from the target project directory or configured task workspace;
- pass a generated task prompt that references `.ai-dev/source-of-truth`, `.ai-dev/tasks`, and `.ai-dev/loop-contracts`;
- stream stdout/stderr as `run_events`;
- classify exit status;
- collect changed files using git when available, otherwise filesystem timestamps or a conservative changed-file summary;
- never approve its own completion without Verification Runner evidence.

MVP can start without parallel worktrees because one project has at most one executing demand and task execution is sequential in the first vertical slice. Before direct project execution, the workbench must record and protect existing user changes as defined by the local security model. Worktrees can be added later for stronger task isolation or future parallelism.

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
    DECISION_BOUNDARY.md
  demands/
    DEMAND-0001/
      policy-reference.md
      demand.md
      discovery.md
      assumptions.md
      decisions.md
      readiness.md
      stories.md
      freeze-record.md
      source-of-truth-draft/
        PROJECT_SOURCE_OF_TRUTH.md
        PRD.md
        ARCHITECTURE.md
        UI_SPEC.md
        TEST_PLAN.md
        ACCEPTANCE.md
        DECISION_BOUNDARY.md
      source-of-truth-snapshots/
        SOT-0001/
          manifest.json
          PROJECT_SOURCE_OF_TRUTH.md
          PRD.md
          ARCHITECTURE.md
          UI_SPEC.md
          TEST_PLAN.md
          ACCEPTANCE.md
          DECISION_BOUNDARY.md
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
-> acknowledge system.demand-discovery@1
-> generate clarification questions
-> record user answers
-> complete all fixed discovery domains
-> produce and validate required discovery files
-> confirm scope and material design choices
-> confirm and freeze an immutable Source of Truth snapshot
-> split into 2-3 user stories
-> select one user story and one internal task
-> confirm delivery plan
-> generate a Task Loop Contract bound to the snapshot
-> user separately confirms the Task Loop Contract
-> run Codex-backed task loop
-> run verification
-> show evidence and change summary
-> user accepts
-> record one knowledge candidate with +1/-1
```

Slice implementation order:

1. Health endpoint and frontend shell.
2. Project registration and `.ai-dev` initializer.
3. System policy registry and project acknowledgement.
4. Demand create/read with separate selected and executing state.
5. Discovery session state machine, fixed domains, and checkpoint confirmations.
6. Demand draft file generation and validation.
7. Immutable Source of Truth snapshot and content hashing.
8. Story/task generation bound to the snapshot and delivery-plan confirmation.
9. Task Loop Contract create/confirm with snapshot, context, and budget gates.
10. Codex adapter availability check and dry-run event streaming.
11. Real Codex CLI run for one task.
12. Verification command runner.
13. Evidence and change summary UI.
14. Acceptance and knowledge feedback.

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

- [x] Step 1: Write `LOCAL_RUNTIME.md` with local process topology, storage paths, and safety boundaries.
- [x] Step 2: Write `MVP_VERTICAL_SLICE.md` with the one-demand, one-task Codex-backed loop scenario.
- [x] Step 3: Document applicable System/Task Loop Contract gates.
- [x] Step 4: Confirm both docs exclude CI/CD, K8s/VM deployment, multi-user SaaS, mobile, and line-level diff comments.

### Task 2: Create Backend App Shell

**Files:**

- Create: `apps/workbench-api/Cargo.toml`
- Create: `apps/workbench-api/src/main.rs`
- Create: `apps/workbench-api/src/app.rs`
- Create: `apps/workbench-api/src/config.rs`
- Create: `apps/workbench-api/src/error.rs`
- Create: `apps/workbench-api/src/routes/mod.rs`
- Create: `apps/workbench-api/src/routes/health.rs`

- [x] Step 1: Add Rust crate with Axum/Tokio dependencies.
- [x] Step 2: Add config struct for bind address and database path using placeholders or defaults only.
- [x] Step 3: Add typed app error.
- [x] Step 4: Add `/api/health`.
- [x] Step 5: Run backend formatting and tests.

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

- [x] Step 1: Add Vite React TypeScript app.
- [x] Step 2: Add API client for `/api/health`.
- [x] Step 3: Build Codex-like local workbench shell: sidebar, main board region, inspector panel.
- [x] Step 4: Add empty states for no project and no selected/executing demand.
- [x] Step 5: Run frontend tests/typecheck/build.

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

- [x] Step 1: Define initial canonical `.ai-dev` paths.
- [x] Step 2: Define initial Markdown templates.
- [x] Step 3: Add tests for path construction and required file names.
- [x] Step 4: Add the sample fixture for manual inspection.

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

- [x] Step 1: Add strongly typed IDs and initial enums.
- [x] Step 2: Add initial statuses for demand, contract, task, run, evidence, and decision.
- [x] Step 3: Add initial contract readiness and decision boundary structs.
- [x] Step 4: Add serialization tests for public API shapes.
- [x] Step 5: Replace initial statuses with the normative state machines and add transition tests.
- [x] Step 6: Add System Loop Policy, acknowledgement, discovery session, domain status, and confirmation domain types.

### Task 6: Add SQLite Migrations and Repositories

**Files:**

- Create: `apps/workbench-api/migrations/0001_initial.sql`
- Create: `apps/workbench-api/src/db/repositories/mod.rs`
- Create repository files under `apps/workbench-api/src/db/repositories/`

- [x] Step 1: Create initial schema foundation.
- [x] Step 2: Add project repository.
- [x] Step 3: Replace the initial `active` demand model with separate `is_current` and single-`executing` constraints.
- [x] Step 4: Add System Loop Policy, acknowledgement, discovery session, domain status, and confirmation repositories.
- [x] Step 5: Extend snapshot, story, task, contract, and run repositories with immutable snapshot/hash bindings.
- [x] Step 6: Add initial database invariant tests.
- [x] Step 7: Add migration and invariant tests for the revised policy/snapshot model.

## Chunk 3: Source of Truth and Contract Gates

### Task 7: Implement Source of Truth Sync

**Files:**

- Create: `apps/workbench-api/src/ai_dev_fs/markdown.rs`
- Create: `apps/workbench-api/src/ai_dev_fs/sync.rs`
- Create: `apps/workbench-api/src/services/project_service.rs`
- Create: `apps/workbench-api/src/services/demand_service.rs`

- [x] Step 1: Initialize the initial `.ai-dev` Source of Truth projection in a registered project.
- [x] Step 2: Write the fixed discovery demand files and Source of Truth drafts under the demand directory.
- [x] Step 3: Freeze an immutable snapshot with manifest and SHA-256 content hash.
- [x] Step 4: Add tests that SQLite bindings, manifest hashes, immutable files, and current projection agree.

### Task 8: Implement Fixed Demand Discovery Contract Engine

**Files:**

- Create: `apps/workbench-api/src/policies/mod.rs`
- Create: `apps/workbench-api/src/policies/registry.rs`
- Create: `apps/workbench-api/src/policies/demand_discovery.rs`
- Create: `apps/workbench-api/src/services/policy_service.rs`
- Create: `apps/workbench-api/src/services/discovery_service.rs`
- Create: `apps/workbench-api/tests/demand_discovery_contract.rs`
- Package: `docs/contracts/DEMAND_DISCOVERY_LOOP_CONTRACT_V1.json`

- [x] Step 1: Load and canonicalize the packaged JSON policy, compute its content hash, and expose its id/version/hash.
- [x] Step 2: Require a matching project acknowledgement before creating a discovery session.
- [x] Step 3: Enforce the normative discovery state machine and reject invalid transitions.
- [x] Step 4: Require every fixed domain to resolve to confirmed, not-applicable-with-reason, or blocked.
- [x] Step 5: Enforce the three-attempt critical-domain and three-interaction no-progress limits.
- [x] Step 6: Require explicit scope, design, freeze, and delivery-plan confirmation records.
- [x] Step 7: Enforce planning-only authority and reject project execution operations.
- [x] Step 8: Complete discovery only when every required artifact, readiness gate, checkpoint, snapshot binding, and evidence record passes.
- [x] Step 9: Add negative tests for skipped domains, inferred confirmations, unauthorized operations, stale policy acknowledgement, and missing artifacts.

### Task 9: Enforce Task Loop Contract Before Runs

**Files:**

- Create: `apps/workbench-api/src/services/contract_service.rs`
- Create: `apps/workbench-api/src/services/task_service.rs`
- Create: `apps/workbench-api/src/services/run_service.rs`

- [x] Step 1: Create Loop Contract draft from a task.
- [x] Step 2: Confirm Loop Contract only after all required fields exist.
- [x] Step 3: Reject run creation if contract is missing, draft, rejected, or stale.
- [x] Step 4: Add tests for the no-contract-no-run rule.

### Task 9A: Expose the Guarded Workbench Bootstrap API

**Files:**

- Modify: `apps/workbench-api/src/app.rs`
- Modify: `apps/workbench-api/src/config.rs`
- Modify: `apps/workbench-api/src/error.rs`
- Create route modules under `apps/workbench-api/src/routes/` for policies, projects, demands, and discovery.
- Modify: `apps/workbench-web/src/api/client.ts`
- Create: `apps/workbench-api/tests/workbench_bootstrap_api.rs`

- [x] Step 1: Open the local SQLite database with migrations and register the packaged Discovery policy at startup.
- [x] Step 2: Replace permissive CORS with the configured Workbench Web origin.
- [x] Step 3: Generate a startup token and require both the exact Origin and `X-Workbench-Token` for state-changing requests.
- [x] Step 4: Capture the startup token into tab-scoped `sessionStorage` and remove it from the browser URL.
- [x] Step 5: Expose policy lookup, project registration/list, policy acknowledgement, demand creation, Discovery Session creation, and Discovery workbench snapshot queries.
- [x] Step 6: Keep the bootstrap snapshot explicitly non-executable with `execution_allowed: false`.
- [x] Step 7: Add route-level tests for the complete bootstrap chain, token/origin rejection, and absence of unauthorized side effects.

## Chunk 4: Workbench UI for the Gate

### Task 10: Project and Demand UI

**Files:**

- Create project and demand feature components under `apps/workbench-web/src/features/`.
- Modify API client modules under `apps/workbench-web/src/api/`.

- [x] Step 1: Add project create/select flow.
- [x] Step 2: Add vague demand composer.
- [x] Step 3: Show selected demand, executing demand, fixed policy domains, readiness, and blockers separately.
- [x] Step 4: Confirm run controls are absent before task/contract exist.

Task 10 stops at the guarded Discovery bootstrap and read-only engineering board. Interactive clarification, Source of Truth review/freeze, delivery-plan confirmation, and Loop Contract review remain in the following tasks.

### Task 11: Source of Truth and Contract UI

**Files:**

- Create Source of Truth and contract feature components under `apps/workbench-web/src/features/`.

- [x] Step 1: Add Source of Truth side panel.
- [x] Step 2: Add freeze confirmation banner.
- [x] Step 3: Add Loop Contract review page.
- [x] Step 4: Add disabled run action until contract status is confirmed.

Task 11 exposes only the fixed seven Source of Truth files, binds freeze confirmation to the exact bytes displayed to the user, rejects paths that resolve outside the registered project, and derives task execution authority from a confirmed contract with current, hash-verified snapshot and task-context bindings. Frozen-file or current-projection tampering removes authority. The Run action becomes available after confirmation, but deliberately stops at the Task 12 coordinator boundary instead of creating a synthetic run.

## Chunk 5: Codex-Backed Task Loop

### Task 12: Implement Agentic Loop Coordinator with Fake Adapter

**Files:**

- Create: `apps/workbench-api/src/orchestration/mod.rs`
- Create: `apps/workbench-api/src/orchestration/coordinator.rs`
- Create: `apps/workbench-api/src/orchestration/task_guard.rs`
- Create: `apps/workbench-api/src/orchestration/progress.rs`
- Create: `apps/workbench-api/src/orchestration/disposition.rs`
- Create: `apps/workbench-api/src/orchestration/reviewer.rs`
- Create: `apps/workbench-api/src/agent/mod.rs`
- Create: `apps/workbench-api/src/agent/adapter.rs`
- Create: `apps/workbench-api/src/agent/task_context.rs`
- Create: `apps/workbench-api/src/agent/events.rs`
- Create: `apps/workbench-api/src/agent/process.rs`
- Create: `apps/workbench-api/src/agent/fake.rs`
- Create: `apps/workbench-api/tests/agentic_task_loop.rs`

- [x] Step 1: Define structured proposal, action class, guard decision, iteration result, reviewer result, progress signal, and coordinator disposition types.
- [x] Step 2: Define the adapter trait as a planning/execution runtime bridge, not the completion authority.
- [x] Step 3: Implement Task Guard validation for contract, snapshot/context hashes, authority, budgets, blockers, and execution slot.
- [x] Step 4: Implement append-only iteration persistence before loop continuation.
- [x] Step 5: Implement observable progress and same-class no-progress evaluation.
- [x] Step 6: Implement independent reviewer protocol against Source of Truth and evidence.
- [x] Step 7: Add a scripted fake adapter that proposes, changes state, fails verification, repairs, and recommends completion.
- [x] Step 8: Verify the coordinator automatically continues through routine decisions and one repair cycle without user input.
- [x] Step 9: Verify the coordinator rejects a forbidden action and pauses with a structured human escalation packet.
- [x] Step 10: Verify only the coordinator marks the task passed after verification and reviewer gates.
- [x] Step 11: Verify restart/resume continues from the latest persisted disposition without repeating completed iterations.

Task 12 now provides a durable fake-backed agentic loop rather than an in-memory simulation. The coordinator records a guarded `prepared` iteration before any mutation, atomically persists result/verification/review/progress/disposition afterward, and converts interrupted mutating iterations into a human-reviewed recovery decision instead of replaying them. Task Guard revalidates frozen Source of Truth and generated execution-authority files on every iteration, rejects `.ai-dev` mutation, secret reads, external-symlink escape, unreported file changes, self-asserted delegation, and commands outside the initial strict verification templates. Contract confirmation synchronizes the database and the confirmed Markdown projection, and either side becoming stale removes execution authority. Completion requires an actual workspace delta, change summary, structured verification evidence, independent per-criterion and required-evidence approval, current bindings, and coordinator authority. Blocked runs retain their audit history; a resolved decision releases a fresh run attempt. Migration `0002` preserves legacy run rows while retiring duplicate active runs before adding the active-run uniqueness constraint.

### Task 13: Add Codex CLI Adapter

**Files:**

- Create: `apps/workbench-api/src/agent/codex_cli.rs`

- [x] Step 1: Check Codex CLI availability.
- [x] Step 2: Determine and test whether Codex CLI can reliably produce a structured read-only proposal before mutation.
- [x] Step 3: Build one-call or two-call planning/execution invocation according to that capability result.
- [x] Step 4: Stream stdout/stderr and structured adapter events into the coordinator iteration.
- [x] Step 5: Support process-group cancellation and orphan reconciliation.
- [x] Step 6: Collect runtime summary, usage, action results, and changed-file summary without declaring task completion.
- [x] Step 7: Run the same coordinator contract tests against Codex adapter test doubles/fixtures.

Task 13 now provides a two-call Codex CLI bridge: a structured read-only planning call followed only after Task Guard authorization by a workspace-write execution call. Both calls run with ephemeral sessions, strict non-interactive configuration, disabled network access, allowlisted environment variables, bounded output, explicit timeouts, and process-group ownership. The adapter operates on a sanitized isolated mirror that omits project secrets and generated artifacts, detects concurrent source changes, validates every changed path against authorized actions, prepares all file writes before applying any, and never lets Codex decide task completion. JSONL stdout and stderr are redacted and appended to durable `run_events` while the process is still active; exit status, token usage, timing, output limits, changed files, and isolation metadata remain available to the coordinator. Cancellation, orphan lease reconciliation, child-process cleanup, early pipe failure, and duplex I/O are covered by process-level tests. A real `CodexCliAdapter` backed by a fake executable passes the same coordinator guard, persistence, verification, reviewer, and completion contract as the scripted adapter.

Known MVP boundary: `codex exec` does not currently expose a verified host-wide read allowlist. The adapter therefore enforces the personal-local threat model with a sanitized project mirror, no inherited shell environment, network denial for generated commands, and redacted event persistence, but it does not claim complete isolation from unrelated host files. Stronger permission-profile/app-server or external sandbox isolation remains a hardening gate before the threat model expands beyond personal local use.

## Chunk 6: Verification, Evidence, Acceptance

### Task 14: Verification Runner

**Files:**

- Create: `apps/workbench-api/src/verification/mod.rs`
- Create: `apps/workbench-api/src/verification/runner.rs`
- Create: `apps/workbench-api/src/verification/browser.rs`
- Create: `apps/workbench-api/src/verification/evidence_writer.rs`

- [x] Step 1: Run configured shell commands from task contract.
- [x] Step 2: Store command output summaries.
- [x] Step 3: Add browser verification placeholder for frontend tasks.
- [x] Step 4: Write evidence Markdown and SQLite records.

Task 14 adds a first-class verification-command registry to each Task Loop Contract. Discovery derives only commands supported by a strict structured registry and observable project entry points, while the authenticated draft-only verification-command endpoint lets the user correct that registry before confirmation. Empty, malformed, non-canonical, post-confirmation, or legacy-unacknowledged registries cannot authorize a new run. The coordinator passes only Task Guard-authorized commands to the runner, which executes executable plus argv without a shell, clears ambient environment variables, uses an isolated temporary `HOME`/`TMPDIR`, enforces contract timeout and output budgets, redacts persisted output, and classifies failures as retryable, blocking, or needs-human.

Each verification iteration writes append-only command, browser, and summary records to SQLite and matching Markdown under `.ai-dev/evidence/<task-id>/<run-id>/`. Replaying an already persisted iteration reuses its result instead of rerunning commands. Multi-iteration runs retain one document title with ordered iteration sections, and file writes are rolled back if the SQLite transaction fails. UI-scoped changes are deliberately blocked with `browser_verification_pending` until real browser automation is implemented; backend-only changes record browser verification as not applicable.

Known MVP boundary: verification commands are explicit, user-confirmed project commands, but the local runner is not yet an OS-level filesystem or network sandbox. Environment isolation prevents accidental ambient-secret inheritance, but a malicious project test script could still attempt host file or network access. This is acceptable only for the personal-local trusted-project MVP and remains a hardening gate before broader use.

### Task 15: Evidence and Acceptance UI

**Files:**

- Create evidence, decisions, and knowledge feature components under `apps/workbench-web/src/features/`.

- [ ] Step 1: Show run console via SSE.
- [ ] Step 2: Show evidence list and artifacts.
- [ ] Step 3: Show change summary thread.
- [ ] Step 4: Add Accept / Request changes controls.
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
