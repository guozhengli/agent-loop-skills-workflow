# Change Intake Vertical Slice Implementation Plan

> **For agentic workers:** REQUIRED: Use superpowers:subagent-driven-development (if subagents available) or superpowers:executing-plans to implement this plan. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在最初三栏 Workbench UI 基线上，实现从 `change_requested` 验收记录到用户确认处理路线、生成替代控制面对象、确认新合同并重新进入 Codex-backed Task Loop 的第一条 Change Intake 闭环。

**Architecture:** SQLite 是状态与审计事实源，`.ai-dev/` 保存可校验投影；`ChangeIntakeAdvisor` 只读分析，`ChangeIntakeMaterializer` 只按用户已确认的 blueprint 写控制面对象。React 继续复用现有 `AppShell / ProjectSidebar / InspectorPanel`，Change Intake 只替换中心工作区并扩展 Inspector，不创建第二套应用外壳。

**Tech Stack:** Rust 2021, Axum 0.7, Tokio, rusqlite/SQLite, serde, SHA-256, Codex CLI, React 19, TypeScript, Vite 7, Vitest, Testing Library, Lucide.

**Authoritative spec:** `docs/superpowers/specs/2026-07-14-change-intake-vertical-slice-design.md`

**UI baseline:** `prototypes/demand-discovery-workbench.html`

**Execution rules:**

- 每个 Task 使用 `@superpowers:test-driven-development`：先写失败测试、确认 RED，再写最小实现。
- 读取配置、处理 Codex 进程环境或写启动说明前使用 `@personal-env-secret-guard`；不得读取 `.env` 内容。
- 修改状态机、权限、恢复或持久化时使用 `@karpathy-guidelines`，避免无关重构。
- 每个 Task 完成后运行定向测试并单独 commit；每个 Chunk 结束后运行对应子系统全量回归。
- 自动化测试使用 scripted advisor 或 fake Codex executable，不依赖真实凭据、网络或模型调用。
- 所有用户可见产品文案为中文；代码、命令、ID、hash、路径和原始 CLI 输出保持原值。
- 不实现 CI/CD、部署、多用户、Claude Adapter、移动端、行级 diff 评论或真实浏览器自动验证执行器。

---

## File And Module Map

### Backend control plane

```text
docs/contracts/
  CHANGE_INTAKE_LOOP_CONTRACT_V1.md
  CHANGE_INTAKE_LOOP_CONTRACT_V1.json
  presentations/
    DEMAND_DISCOVERY_LOOP_CONTRACT_V1.zh-CN.json
    ACCEPTANCE_LOOP_CONTRACT_V1.zh-CN.json
    CHANGE_INTAKE_LOOP_CONTRACT_V1.zh-CN.json

apps/workbench-api/migrations/
  0005_change_intake.sql

apps/workbench-api/src/
  policies/presentation.rs              # Versioned Chinese policy presentation loading/hash validation
  policies/change_intake.rs             # Fixed system.change-intake@1 runtime rules
  domain/change_intake.rs               # Session, proposal, route, blueprint, intent and record types
  db/repositories/change_intake.rs       # Change Intake persistence and conditional transitions
  agent/change_intake_advisor.rs         # Read-only advisor trait and scripted test implementation
  agent/codex_change_intake.rs           # Fresh Codex CLI advisor implementation
  ai_dev_fs/change_intake.rs             # draft.md / record.md / target projection rendering
  services/change_intake_service.rs      # Lifecycle, context, clarification, analysis, confirmation
  services/change_intake_materializer.rs # Lease-owned deterministic materialization and recovery
  routes/change_intake.rs                # Axum API
```

### Existing backend integration points

```text
apps/workbench-api/src/policies/registry.rs
apps/workbench-api/src/domain/policy.rs
apps/workbench-api/src/domain/discovery.rs
apps/workbench-api/src/db/mod.rs
apps/workbench-api/src/db/repositories/{policies,delivery_plans,discovery_sessions,loop_contracts}.rs
apps/workbench-api/src/services/{discovery_service,contract_service,acceptance_service}.rs
apps/workbench-api/src/orchestration/{runtime_recovery,task_guard}.rs
apps/workbench-api/src/{app,error,lib}.rs
apps/workbench-api/src/{agent,ai_dev_fs,domain,db/repositories,policies,routes,services}/mod.rs
```

### Frontend

```text
apps/workbench-web/src/localization/
  zh-CN.ts                            # Stable product labels and error text
  statusLabels.ts                    # Persisted enum to Chinese label mapping

apps/workbench-web/src/features/change-intake/
  ChangeIntakeWorkspace.tsx
  ChangeIntakeStageStrip.tsx
  ChangeRequestContext.tsx
  ChangeClarificationForm.tsx
  ChangeRouteSelector.tsx
  ChangeImpactMatrix.tsx
  ChangeRouteConfirmation.tsx
  ChangeIntakeRecordView.tsx
  ChangeIntakeInspector.tsx
  useChangeIntake.ts
```

`AppShell.tsx` remains the workflow router and owns project/demand selection. `ProjectSidebar.tsx` remains the only left navigation. `InspectorPanel.tsx` remains the only right inspector. Change Intake components do not render a topbar or sidebar.

---

## Chunk 1: Chinese Policy Baseline And Durable Primitives

### Task 1: Package `system.change-intake@1` And Versioned Chinese Policy Presentations

**Files:**

- Create: `docs/contracts/CHANGE_INTAKE_LOOP_CONTRACT_V1.md`
- Create: `docs/contracts/CHANGE_INTAKE_LOOP_CONTRACT_V1.json`
- Create: `docs/contracts/presentations/DEMAND_DISCOVERY_LOOP_CONTRACT_V1.zh-CN.json`
- Create: `docs/contracts/presentations/ACCEPTANCE_LOOP_CONTRACT_V1.zh-CN.json`
- Create: `docs/contracts/presentations/CHANGE_INTAKE_LOOP_CONTRACT_V1.zh-CN.json`
- Create: `apps/workbench-api/src/policies/presentation.rs`
- Create: `apps/workbench-api/src/policies/change_intake.rs`
- Modify: `apps/workbench-api/src/policies/mod.rs`
- Modify: `apps/workbench-api/src/policies/registry.rs`
- Test: `apps/workbench-api/tests/change_intake_policy.rs`
- Test: `apps/workbench-api/tests/policy_presentations.rs`

- [ ] **Step 1: Write failing policy and presentation tests**

Cover:

```rust
#[test]
fn change_intake_policy_is_planning_only() {
    let rules = workbench_api::policies::change_intake::bundled_rules().unwrap();
    assert!(!rules.allow_project_execution);
    assert_eq!(rules.routes, [
        "implementation_correction",
        "current_demand_change",
        "backlog",
        "new_demand",
    ]);
    assert!(rules.forbidden_operations.contains(&"write_product_file".to_string()));
    assert!(rules.forbidden_operations.contains(&"confirm_on_behalf_of_user".to_string()));
}
```

Also assert:

- JSON `human_contract_hash` equals the SHA-256 of the Chinese Markdown bytes;
- each presentation canonicalizes to a stable `presentation_hash`;
- presentation policy id/version/hash matches its machine policy;
- changing authorization-relevant sections changes the presentation hash;
- runtime rejects missing stages, domains, routes, confirmations, stop rules, or forbidden operations.

- [ ] **Step 2: Run tests and verify RED**

```bash
cd apps/workbench-api
cargo test --test change_intake_policy --test policy_presentations -- --nocapture
```

Expected: FAIL because the policy and presentation modules do not exist.

- [ ] **Step 3: Add the fixed Chinese human contract and machine JSON**

The machine JSON fixes:

```json
{
  "policy_id": "system.change-intake",
  "version": "1.0.0",
  "loop_type": "change_intake",
  "authority": ["planning_read", "planning_write"],
  "allow_project_execution": false,
  "routes": [
    "implementation_correction",
    "current_demand_change",
    "backlog",
    "new_demand"
  ],
  "required_stages": [
    "load_context",
    "clarify_intent",
    "assess_impact",
    "recommend_route",
    "user_confirmation",
    "materialize",
    "finalize_record"
  ],
  "required_impact_domains": [
    "requirements",
    "architecture",
    "ui",
    "testing",
    "permissions",
    "decision_boundary"
  ]
}
```

Add the complete allowed/forbidden operations, success requirements, stop conditions, failure thresholds, required questions and output requirements from the spec.

- [ ] **Step 4: Implement `PolicyPresentation` loading and validation**

Add focused types/functions:

```rust
pub struct PolicyPresentationReference {
    pub policy_id: String,
    pub policy_version: String,
    pub policy_hash: String,
    pub locale: String,
    pub presentation_version: String,
    pub presentation_hash: String,
}

pub fn bundled_presentations() -> Result<Vec<PolicyPresentation>, PolicyRegistryError>;
pub fn bundled_presentation(
    policy_id: &str,
    policy_version: &str,
    locale: &str,
) -> Result<Option<PolicyPresentation>, PolicyRegistryError>;
```

Canonicalize the full JSON including display sections but excluding no fields. Validate only `zh-CN` for MVP.

- [ ] **Step 5: Register Change Intake in the policy registry**

Extend `bundled_policies()` and `bundled_policy()` without changing existing Demand Discovery and Acceptance identities.

- [ ] **Step 6: Run policy tests and verify GREEN**

```bash
cd apps/workbench-api
cargo test --test change_intake_policy --test policy_presentations -- --nocapture
```

Expected: PASS.

- [ ] **Step 7: Commit Task 1**

```bash
git add docs/contracts apps/workbench-api/src/policies apps/workbench-api/tests/change_intake_policy.rs apps/workbench-api/tests/policy_presentations.rs
git commit -m "feat: add change intake policy presentations"
```

### Task 2: Add Change Intake Schema, Domain Types, And Repository Invariants

**Files:**

- Create: `apps/workbench-api/migrations/0005_change_intake.sql`
- Modify: `apps/workbench-api/src/db/mod.rs`
- Modify: `apps/workbench-api/src/domain/ids.rs`
- Modify: `apps/workbench-api/src/domain/policy.rs`
- Modify: `apps/workbench-api/src/domain/discovery.rs`
- Modify: `apps/workbench-api/src/domain/acceptance.rs`
- Create: `apps/workbench-api/src/domain/change_intake.rs`
- Modify: `apps/workbench-api/src/domain/mod.rs`
- Create: `apps/workbench-api/src/db/repositories/change_intake.rs`
- Modify: `apps/workbench-api/src/db/repositories/mod.rs`
- Modify: `apps/workbench-api/src/db/repositories/policies.rs`
- Modify: `apps/workbench-api/src/db/repositories/delivery_plans.rs`
- Modify: `apps/workbench-api/src/db/repositories/discovery_sessions.rs`
- Modify: `apps/workbench-api/src/db/repositories/acceptance.rs`
- Modify: `apps/workbench-api/src/ai_dev_fs/acceptance.rs`
- Test: `apps/workbench-api/tests/change_intake_schema.rs`
- Test: `apps/workbench-api/tests/change_intake_repository.rs`
- Test: `apps/workbench-api/tests/domain_serialization.rs`

- [ ] **Step 1: Write failing migration and domain tests**

Assert:

- migration reopens the same on-disk DB idempotently;
- one active intake per demand and acceptance;
- one final record per acceptance;
- cancelled/policy-violation history can restart with `restarts_session_id`;
- `materialization_failed` remains active and blocks restart;
- immutable confirmations and records reject duplicates with different hashes;
- proposal sequence and interaction sequence are unique;
- presentation acknowledgement references an existing presentation;
- replacement foreign keys never cascade-delete historical task/contract/acceptance/run;
- delivery plans support either a Discovery origin or Change Intake replacement origin.

- [ ] **Step 2: Run schema tests and verify RED**

```bash
cd apps/workbench-api
cargo test --test change_intake_schema --test change_intake_repository --test domain_serialization -- --nocapture
```

Expected: FAIL because migration 0005 and domain types do not exist.

- [ ] **Step 3: Add policy presentation tables and acknowledgements**

Create:

```text
system_policy_presentations
project_policy_presentation_acknowledgements
```

Add nullable presentation reference columns to legacy `discovery_sessions` and `acceptance_records` for historic rows. Extend Discovery and Acceptance domain/repository serialization plus Acceptance Markdown audit rendering so every new record stores and projects locale/version/hash/acknowledgement id. New service writes require non-null values; legacy null rows remain readable.

- [ ] **Step 4: Add Change Intake tables and indexes**

Create the exact session, interaction, proposal, confirmation, materialization intent and immutable record tables from the spec. Use CHECK constraints for route/status/disposition values and partial unique indexes for the active-state set.

- [ ] **Step 5: Extend controlled planning relationships**

Add:

```text
internal_tasks.replaces_task_id / origin_change_intake_id
user_stories.replaces_story_id / origin_change_intake_id
loop_contracts.replaces_contract_id / origin_change_intake_id
delivery_plans.origin_kind / origin_change_intake_id / replaces_delivery_plan_id
discovery_sessions.origin_change_intake_id
demands.origin_change_intake_id / parent_demand_id
```

Rebuild `delivery_plans` so `session_id` is nullable only when `origin_kind = 'change_intake_replacement'`; preserve all existing rows and foreign-key behavior.

- [ ] **Step 6: Add typed state and blueprint models**

Implement enums/structs for:

```text
ChangeIntakeStatus
ChangeIntakeStage
ChangeRoute
CurrentDeliveryDisposition
ImpactClassification
ChangeImpact
RouteBlueprints
DiscoveryDomainPlan
ChangeIntakeProposal
ChangeIntakeConfirmation
MaterializationIntentStatus
ChangeIntakeRecord
```

Parsing unknown persisted states must return a typed error, never default to a valid state.

- [ ] **Step 7: Implement repository CAS transitions**

Repository methods include:

```rust
create_session(...)
append_interaction(...)
insert_proposal(...)
confirm_route(...)
transition_status(id, expected_status, expected_revision, next_status)
claim_intent_lease(...)
renew_intent_lease(...)
transition_intent(...)
insert_final_record(...)
```

Every transition uses expected state/revision and returns a workflow conflict on stale writes.

- [ ] **Step 8: Run migration/repository tests and verify GREEN**

```bash
cd apps/workbench-api
cargo test --test change_intake_schema --test change_intake_repository --test domain_serialization -- --nocapture
```

Expected: PASS.

- [ ] **Step 9: Commit Task 2**

```bash
git add apps/workbench-api/migrations/0005_change_intake.sql apps/workbench-api/src/db apps/workbench-api/src/domain apps/workbench-api/tests/change_intake_schema.rs apps/workbench-api/tests/change_intake_repository.rs apps/workbench-api/tests/domain_serialization.rs
git commit -m "feat: add change intake persistence model"
```

### Task 3: Enforce Machine Policy Plus Chinese Presentation Gates

**Files:**

- Modify: `apps/workbench-api/src/app.rs`
- Modify: `apps/workbench-api/src/domain/policy.rs`
- Modify: `apps/workbench-api/src/db/repositories/policies.rs`
- Modify: `apps/workbench-api/src/db/repositories/discovery_sessions.rs`
- Modify: `apps/workbench-api/src/db/repositories/acceptance.rs`
- Modify: `apps/workbench-api/src/routes/policies.rs`
- Modify: `apps/workbench-api/src/routes/projects.rs`
- Modify: `apps/workbench-api/src/routes/discovery.rs`
- Modify: `apps/workbench-api/src/routes/acceptance.rs`
- Modify: `apps/workbench-api/src/services/discovery_service.rs`
- Modify: `apps/workbench-api/src/services/acceptance_service.rs`
- Test: `apps/workbench-api/tests/policy_presentation_api.rs`
- Test: `apps/workbench-api/tests/workbench_bootstrap_api.rs`
- Test: `apps/workbench-api/tests/acceptance_policy_api.rs`
- Modify: every backend test/fixture that creates a new Discovery Session or Acceptance decision

- [ ] **Step 1: Write failing API and gate tests**

Cover:

- policy GET returns machine reference and validated `zh-CN` presentation sections/reference;
- presentation acknowledgement requires exact policy/presentation hashes;
- project acknowledgement status GET returns machine and presentation acknowledgement states together after restart;
- Discovery creation and new Acceptance decisions reject missing/stale presentation acknowledgement;
- historic completed Discovery/Acceptance rows remain readable;
- changing presentation version requires new presentation acknowledgement without changing machine policy acknowledgement;
- wrong Origin and missing Workbench token are rejected for acknowledgement writes.

- [ ] **Step 2: Run tests and verify RED**

```bash
cd apps/workbench-api
cargo test --test policy_presentation_api --test workbench_bootstrap_api --test acceptance_policy_api -- --nocapture
```

- [ ] **Step 3: Register presentations at startup**

`AppState::with_runtime_factory` upserts bundled machine policies and bundled presentations before serving routes.

- [ ] **Step 4: Extend policy HTTP responses and acknowledgement API**

Implement:

```text
GET  /api/system-loop-policies/:policy_id/versions/:version?locale=zh-CN
POST /api/projects/:project_id/policy-acknowledgements
POST /api/projects/:project_id/policy-presentation-acknowledgements
GET  /api/projects/:project_id/policy-acknowledgements?policy_id=...&version=...&locale=zh-CN
```

The policy GET returns canonical sections from SQLite/backend, not a frontend copy. The project status GET returns both exact acknowledgement rows/references so the Workbench can restore the dual gate after reload.

- [ ] **Step 5: Add dual-gate validation to new loop actions**

Discovery Session creation and new Acceptance decisions require exact machine and presentation acknowledgements. Extend request DTOs/routes to receive or resolve the exact presentation reference; change Discovery repository/service creation signatures to accept both references; update every production call site and test fixture; persist both acknowledgement IDs. Do not rewrite existing completed records.

Update all backend tests and support fixtures that create new Discovery Sessions or Acceptance decisions to register/acknowledge the matching `zh-CN` presentation first. Keep separate seeded legacy-row tests proving historic null presentation fields remain readable but cannot authorize a new action.

- [ ] **Step 6: Run policy regressions**

```bash
cd apps/workbench-api
cargo test --test policy_presentation_api --test workbench_bootstrap_api --test demand_discovery_contract --test acceptance_policy_api --test policy_and_snapshot_invariants -- --nocapture
```

Expected: PASS.

- [ ] **Step 7: Commit Task 3**

```bash
git add apps/workbench-api/src/app.rs apps/workbench-api/src/domain/policy.rs apps/workbench-api/src/domain/discovery.rs apps/workbench-api/src/domain/acceptance.rs apps/workbench-api/src/db/repositories/policies.rs apps/workbench-api/src/db/repositories/discovery_sessions.rs apps/workbench-api/src/db/repositories/acceptance.rs apps/workbench-api/src/ai_dev_fs/acceptance.rs apps/workbench-api/src/routes/policies.rs apps/workbench-api/src/routes/projects.rs apps/workbench-api/src/routes/discovery.rs apps/workbench-api/src/routes/acceptance.rs apps/workbench-api/src/services/discovery_service.rs apps/workbench-api/src/services/acceptance_service.rs apps/workbench-api/tests
git commit -m "feat: bind chinese policy presentations"
```

### Chunk 1 Verification

- [ ] Run:

```bash
cd apps/workbench-api
cargo test --tests -- --nocapture
cargo fmt --check
```

Expected: all backend tests PASS and formatting is clean.

### Task 4: Convert The Existing Original Workbench Shell To Chinese

**Files:**

- Create: `apps/workbench-web/src/localization/zh-CN.ts`
- Create: `apps/workbench-web/src/localization/statusLabels.ts`
- Create: `apps/workbench-web/src/localization/statusLabels.test.ts`
- Create: `apps/workbench-web/src/localization/userVisibleChinese.test.tsx`
- Modify: `apps/workbench-web/src/api/client.ts`
- Modify: `apps/workbench-web/src/api/client.test.ts`
- Modify: `apps/workbench-web/src/layout/AppShell.tsx`
- Modify: `apps/workbench-web/src/layout/AppShell.test.tsx`
- Modify: `apps/workbench-web/src/layout/ProjectSidebar.tsx`
- Modify: `apps/workbench-web/src/layout/InspectorPanel.tsx`
- Modify: every user-visible component under `apps/workbench-web/src/features/`
- Modify: `apps/workbench-web/src/styles/app.css`

- [ ] **Step 1: Write failing localization and shell tests**

Cover:

- project, demand, Discovery, contract, run, evidence, acceptance and knowledge statuses map to Chinese;
- topbar, ProjectSidebar, Inspector tabs, empty/loading/error states and command labels display Chinese;
- policy authorization sections render backend `PolicyPresentation.sections`, not a local duplicate;
- code, command output, IDs, hashes and paths remain unchanged;
- static scans/tests find no remaining visible English product labels in the covered components;
- a render matrix mounts Project Registration, Policy Gates, Demand Discovery, Source of Truth, Contracts, Run, Evidence, Acceptance, Knowledge and shell empty/error/loading states, then rejects known English product-copy patterns while allowing code/commands/IDs/hashes/paths/raw output;
- the DOM still has one topbar, one ProjectSidebar, one workspace and one InspectorPanel.

- [ ] **Step 2: Run frontend tests and verify RED**

```bash
cd apps/workbench-web
npm test -- src/localization/statusLabels.test.ts src/localization/userVisibleChinese.test.tsx src/api/client.test.ts src/layout/AppShell.test.tsx
```

Expected: FAIL because centralized Chinese mappings and presentation DTOs do not exist.

- [ ] **Step 3: Add centralized Chinese product and status mappings**

Do not add a general i18n dependency. Map known persisted states explicitly; unknown states use a Chinese fallback plus raw diagnostic value.

- [ ] **Step 4: Add typed presentation fields to the web client**

Extend policy DTOs and acknowledgement calls for exact machine policy plus `zh-CN` presentation. Keep Workbench token behavior unchanged.

- [ ] **Step 5: Convert the existing UI without changing its information architecture**

Preserve `prototypes/demand-discovery-workbench.html` structure and existing `AppShell / ProjectSidebar / InspectorPanel`. Only replace product copy, status rendering and policy presentation content; do not create new navigation or marketing sections.

- [ ] **Step 6: Run frontend regression, typecheck and build**

```bash
cd apps/workbench-web
npm test
npm run typecheck
npm run build
```

Expected: PASS with the original three-column Workbench fully Chinese.

- [ ] **Step 7: Commit Task 4**

```bash
git add apps/workbench-web/src
git commit -m "feat: localize original workbench shell"
```

---

## Chunk 2: Change Intake Lifecycle And Read-Only Codex Advisor

### Task 5: Build Context Loading, Clarification, And Draft Projection

**Files:**

- Create: `apps/workbench-api/src/ai_dev_fs/change_intake.rs`
- Modify: `apps/workbench-api/src/ai_dev_fs/layout.rs`
- Modify: `apps/workbench-api/src/ai_dev_fs/mod.rs`
- Create: `apps/workbench-api/src/services/change_intake_service.rs`
- Modify: `apps/workbench-api/src/services/mod.rs`
- Modify: `apps/workbench-api/src/error.rs`
- Modify: `apps/workbench-api/src/orchestration/task_guard.rs`
- Modify: `apps/workbench-api/src/db/repositories/runs.rs`
- Test: `apps/workbench-api/tests/change_intake_service.rs`
- Test: `apps/workbench-api/tests/change_intake_files.rs`

- [ ] **Step 1: Write failing lifecycle and file tests**

Cover:

- only immutable `change_requested` Acceptance records can start Intake;
- bindings to project/demand/task/run/contract/snapshot/evidence are revalidated;
- active run, active intake, completed record, stale acceptance projection or missing dual acknowledgement fail closed;
- concurrent run start and Intake start are serialized so exactly one succeeds;
- cancelled/policy-violation history restarts with link;
- six required clarification answers are append-only interactions;
- `draft.md` is deterministic, Chinese and rewritable; `record.md` does not exist before completion;
- active Intake locks run start for the demand.

- [ ] **Step 2: Run tests and verify RED**

```bash
cd apps/workbench-api
cargo test --test change_intake_service --test change_intake_files -- --nocapture
```

- [ ] **Step 3: Implement secure paths and deterministic draft rendering**

Use:

```text
.ai-dev/change-intake/<demand-id>/<intake-id>/draft.md
.ai-dev/change-intake/<demand-id>/<intake-id>/record.md
```

Reuse `path_security` and `file_transaction`; reject symlinks and path escape.

- [ ] **Step 4: Implement `ChangeIntakeService::start` and interaction recording**

Compute `context_hash` from exact policy/presentation references, immutable bindings, sanitized evidence summaries and current demand state. In one `BEGIN IMMEDIATE` transaction, revalidate no active run/intake/completed record and insert the Session; never split the check and insert across transactions. Do not call Codex during start.

- [ ] **Step 5: Add task-run lock validation**

Extend Task Guard and the repository transaction that prepares/creates a run so any active Change Intake for the demand returns a typed conflict. Both run creation and Intake creation use immediate transactions over the same database connection, so concurrent start tests prove only one operation commits; existing accepted/authorized paths remain unchanged.

- [ ] **Step 6: Run tests and commit**

```bash
cd apps/workbench-api
cargo test --test change_intake_service --test change_intake_files --test run_api -- --nocapture
```

```bash
git add apps/workbench-api/src/ai_dev_fs apps/workbench-api/src/services apps/workbench-api/src/error.rs apps/workbench-api/src/orchestration/task_guard.rs apps/workbench-api/src/db/repositories/runs.rs apps/workbench-api/tests/change_intake_service.rs apps/workbench-api/tests/change_intake_files.rs apps/workbench-api/tests/run_api.rs
git commit -m "feat: start controlled change intake sessions"
```

### Task 6: Implement `ChangeIntakeAdvisor` And Codex CLI Read-Only Analysis

**Files:**

- Create: `apps/workbench-api/src/agent/change_intake_advisor.rs`
- Create: `apps/workbench-api/src/agent/codex_change_intake.rs`
- Modify: `apps/workbench-api/src/agent/mod.rs`
- Modify: `apps/workbench-api/src/agent/process.rs`
- Modify: `apps/workbench-api/src/agent/codex_runtime.rs`
- Test: `apps/workbench-api/tests/change_intake_advisor.rs`
- Test: `apps/workbench-api/tests/codex_change_intake.rs`

- [ ] **Step 1: Write failing trait, schema and process tests**

Define:

```rust
pub trait ChangeIntakeAdvisor: Send + Sync {
    fn analyze(&self, input: ChangeIntakeAdvisorInput)
        -> Result<ChangeIntakeAdvisorOutput, ChangeIntakeAdvisorError>;
}
```

Test:

- scripted advisor returns deterministic all-route output;
- output must cover all six impact domains and all four route blueprints;
- current-demand-change available route covers all 11 Discovery domains;
- unavailable route has reason and null blueprint;
- backlog/new-demand correction blueprint is fully expanded;
- Codex receives only a bounded sanitized control packet;
- environment is cleared, `.env`/secrets are excluded, no project workspace write path is supplied;
- model-visible web/search/MCP/tool access is disabled; any external-tool or network-tool event is a policy violation;
- timeout, output cap, malformed JSON, command/tool event and non-zero exit fail closed.

- [ ] **Step 2: Run tests and verify RED**

```bash
cd apps/workbench-api
cargo test --test change_intake_advisor --test codex_change_intake -- --nocapture
```

- [ ] **Step 3: Implement strict advisor DTO validation**

Use serde deny-unknown-fields DTOs and explicit semantic validation. All user-facing output fields must be non-empty Chinese text; identifiers/enums remain English machine values.

- [ ] **Step 4: Implement fresh Codex CLI invocation**

Follow `codex_reviewer.rs` process isolation patterns:

- fresh process, never resume Maker/Checker sessions;
- temporary control directory only;
- no product source mutation path;
- cleared ambient environment with only required executable path variables;
- read-only sandbox arguments;
- disable web search, MCP/plugin/app/browser tools and model-invoked network-capable commands; only the Codex CLI's own API transport is permitted by the host process;
- fixed English system prompt that requires Chinese user-facing fields;
- one strict JSON result.

- [ ] **Step 5: Run advisor tests and commit**

```bash
cd apps/workbench-api
cargo test --test change_intake_advisor --test codex_change_intake -- --nocapture
```

```bash
git add apps/workbench-api/src/agent apps/workbench-api/tests/change_intake_advisor.rs apps/workbench-api/tests/codex_change_intake.rs
git commit -m "feat: add readonly codex change advisor"
```

### Task 7: Add Analysis, Route Confirmation, Pause/Resume/Cancel APIs

**Files:**

- Modify: `apps/workbench-api/src/services/change_intake_service.rs`
- Create: `apps/workbench-api/src/routes/change_intake.rs`
- Modify: `apps/workbench-api/src/routes/mod.rs`
- Modify: `apps/workbench-api/src/app.rs`
- Modify: `apps/workbench-api/src/lib.rs`
- Modify: `apps/workbench-api/src/error.rs`
- Test: `apps/workbench-api/tests/change_intake_api.rs`
- Test: `apps/workbench-api/tests/change_intake_state_machine.rs`

- [ ] **Step 1: Write failing API/state tests**

Cover every endpoint:

```text
POST /api/acceptance-records/:acceptance_id/change-intakes
GET  /api/acceptance-records/:acceptance_id/change-intakes
GET  /api/change-intakes/:intake_id
POST /api/change-intakes/:intake_id/interactions
POST /api/change-intakes/:intake_id/analyze
POST /api/change-intakes/:intake_id/manual-proposals
POST /api/change-intakes/:intake_id/confirm-route
POST /api/change-intakes/:intake_id/pause
POST /api/change-intakes/:intake_id/resume
POST /api/change-intakes/:intake_id/cancel
```

Assert proposal/context staleness, override reason, disposition, unavailable routes, idempotent same confirmation, conflicting confirmation, pause/resume CAS, stale resume reset to clarifying and materializing pause/cancel rejection.

Also cover:

- invalid/unavailable Advisor output enters `blocked` without writing a default proposal;
- user can submit a complete `advisor_kind = user` manual proposal with the same four-route schema and semantic validation;
- implementation correction rejects `material_change`, requires at least one `implementation_gap`, forbids permission/boundary expansion and only accepts registered verification commands;
- current demand change requires at least one `material_change` plus all 11 inherit/reopen domain entries with valid reasons/deltas;
- backlog/new demand require a non-current-demand rationale, title/raw text and disposition; `requires_correction` requires a fully expanded correction blueprint;
- malformed or semantically incomplete manual proposals remain blocked and cannot be confirmed.

- [ ] **Step 2: Run tests and verify RED**

```bash
cd apps/workbench-api
cargo test --test change_intake_api --test change_intake_state_machine -- --nocapture
```

- [ ] **Step 3: Implement proposal hashing and semantic route validation**

`proposal_hash` binds the normalized full advisor output. `subject_hash` binds machine policy, Chinese presentation, context, proposal, selected route, override reason, disposition and selected expanded blueprint.

`POST .../manual-proposals` accepts only `blocked`, `clarifying` or `awaiting_route_confirmation`, runs the exact same DTO and route semantic validation as Advisor output, persists a new immutable proposal with `advisor_kind = user`, and moves to `awaiting_route_confirmation`. It never weakens schema requirements.

- [ ] **Step 4: Implement state transitions and aggregate view**

The GET response supplies session, fixed questions, interactions, current proposal, confirmation, materialization status, final record and integrity state. Do not expose unlocalized backend messages as product UI strings.

- [ ] **Step 5: Add authenticated Axum routes**

Reuse existing global Origin/token middleware. Extend `AppError`/`ErrorResponse` with a stable machine `code` plus optional diagnostic message/details; map Change Intake conflicts to stable codes for Chinese frontend mapping.

- [ ] **Step 6: Run tests and commit**

```bash
cd apps/workbench-api
cargo test --test change_intake_api --test change_intake_state_machine --test run_api -- --nocapture
```

```bash
git add apps/workbench-api/src/services/change_intake_service.rs apps/workbench-api/src/routes apps/workbench-api/src/app.rs apps/workbench-api/src/lib.rs apps/workbench-api/src/error.rs apps/workbench-api/tests/change_intake_api.rs apps/workbench-api/tests/change_intake_state_machine.rs
git commit -m "feat: add change intake analysis api"
```

### Chunk 2 Verification

- [ ] Run:

```bash
cd apps/workbench-api
cargo test --tests -- --nocapture
cargo fmt --check
```

Expected: all backend tests PASS.

---

## Chunk 3: Deterministic Materialization, Recovery, And Replacement Authority

### Task 8: Build Lease-Owned Materialization And Startup Recovery

**Files:**

- Create: `apps/workbench-api/src/services/change_intake_materializer.rs`
- Modify: `apps/workbench-api/src/services/mod.rs`
- Modify: `apps/workbench-api/src/ai_dev_fs/change_intake.rs`
- Modify: `apps/workbench-api/src/routes/change_intake.rs`
- Modify: `apps/workbench-api/src/db/repositories/change_intake.rs`
- Modify: `apps/workbench-api/src/orchestration/runtime_recovery.rs`
- Modify: `apps/workbench-api/src/main.rs`
- Test: `apps/workbench-api/tests/change_intake_materialization.rs`
- Test: `apps/workbench-api/tests/change_intake_recovery.rs`

- [ ] **Step 1: Write failing lease/concurrency/recovery tests**

Cover:

- one lease owner across concurrent materialize API and startup recovery;
- lease renew, stale revision rejection and expired lease takeover;
- deterministic output IDs and owned paths;
- prepared -> files_installed -> committed;
- crash after partial files, all files and DB commit-before-intent-update;
- mismatched existing file enters failed without deleting it;
- valid record bytes exclude the `record_hash` field, and SQLite/output refs/hash round-trip exactly;
- failed retry reuses IDs and only lease owner cleans intent-owned uncommitted paths;
- committed result is idempotent;
- historic acceptance/run/evidence/snapshot paths are never owned or deleted.

- [ ] **Step 2: Run tests and verify RED**

```bash
cd apps/workbench-api
cargo test --test change_intake_materialization --test change_intake_recovery -- --nocapture
```

- [ ] **Step 3: Implement prepared intent and lease claim**

Generate all IDs, expected rows, projection bytes and hashes before filesystem writes. Claim/renew/transition with `owner_token + state_revision` CAS. Persist exact `owned_paths_json`; it may include only new deterministic paths and never parent snapshot/history paths.

- [ ] **Step 4: Implement atomic file install and DB commit**

Use same-directory temp files, fsync and rename. Compute `record_hash` over deterministic `record.md` bytes that omit the self hash. The final SQLite transaction creates every route output row, status transition, immutable record and committed intent atomically.

- [ ] **Step 5: Add retry and startup reconciliation**

Implement:

```text
POST /api/change-intakes/:intake_id/materialize
POST /api/change-intakes/:intake_id/retry-materialization
```

Extend `RuntimeRecoveryReport` with Change Intake counts and integrity issues.

- [ ] **Step 6: Run tests and commit**

```bash
cd apps/workbench-api
cargo test --test change_intake_materialization --test change_intake_recovery --test runtime_recovery -- --nocapture
```

```bash
git add apps/workbench-api/src/services/change_intake_materializer.rs apps/workbench-api/src/ai_dev_fs/change_intake.rs apps/workbench-api/src/routes/change_intake.rs apps/workbench-api/src/db/repositories/change_intake.rs apps/workbench-api/src/orchestration/runtime_recovery.rs apps/workbench-api/src/main.rs apps/workbench-api/tests/change_intake_materialization.rs apps/workbench-api/tests/change_intake_recovery.rs
git commit -m "feat: add recoverable change materialization"
```

### Task 9: Materialize Implementation Corrections And Replacement Contracts

**Files:**

- Modify: `apps/workbench-api/src/services/change_intake_materializer.rs`
- Modify: `apps/workbench-api/src/db/repositories/delivery_plans.rs`
- Modify: `apps/workbench-api/src/db/repositories/loop_contracts.rs`
- Modify: `apps/workbench-api/src/services/contract_service.rs`
- Modify: `apps/workbench-api/src/orchestration/task_guard.rs`
- Modify: `apps/workbench-api/src/ai_dev_fs/execution_context.rs`
- Test: `apps/workbench-api/tests/change_intake_implementation_correction.rs`
- Test: `apps/workbench-api/tests/contract_binding_invariants.rs`

- [x] **Step 1: Write failing replacement-chain tests**

Assert materialization creates exactly one replacement plan/story/task/draft contract with:

```text
replaces_delivery_plan_id
replaces_story_id
replaces_task_id
replaces_contract_id
origin_change_intake_id
same current Source of Truth snapshot
```

Before new contract confirmation, run API remains locked and old objects remain immutable. Contract confirmation atomically supersedes old contract, confirms new contract, makes new task ready and demand planned.

- [x] **Step 2: Run tests and verify RED**

```bash
cd apps/workbench-api
cargo test --test change_intake_implementation_correction --test contract_binding_invariants -- --nocapture
```

- [x] **Step 3: Implement replacement plan materialization**

Derive plan content hash only from the confirmed expanded blueprint. Verification commands must parse through the existing command registry.

- [x] **Step 4: Extend controlled-plan validation in `ContractService`**

Accept either completed Discovery origin or completed/integrity-valid Change Intake replacement origin. Revalidate record file hash, output refs, current snapshot and old task `change_requested` status.

- [x] **Step 5: Implement atomic replacement contract confirmation**

Use one SQLite transaction and expected statuses. Never allow a confirmed historical contract alone to start a non-ready old task.

- [x] **Step 6: Run tests and commit**

```bash
cd apps/workbench-api
cargo test --test change_intake_implementation_correction --test contract_binding_invariants --test run_api -- --nocapture
```

```bash
git add apps/workbench-api/src/services apps/workbench-api/src/db/repositories apps/workbench-api/src/orchestration/task_guard.rs apps/workbench-api/src/ai_dev_fs/execution_context.rs apps/workbench-api/tests/change_intake_implementation_correction.rs apps/workbench-api/tests/contract_binding_invariants.rs
git commit -m "feat: materialize replacement task authority"
```

### Task 10: Materialize Current Demand Change, Backlog, And New Demand Routes

**Files:**

- Modify: `apps/workbench-api/src/services/change_intake_materializer.rs`
- Modify: `apps/workbench-api/src/services/discovery_service.rs`
- Modify: `apps/workbench-api/src/db/repositories/discovery_sessions.rs`
- Modify: `apps/workbench-api/src/db/repositories/source_of_truth.rs`
- Modify: `apps/workbench-api/src/db/repositories/demands.rs`
- Modify: `apps/workbench-api/src/ai_dev_fs/discovery.rs`
- Test: `apps/workbench-api/tests/change_intake_demand_change.rs`
- Test: `apps/workbench-api/tests/change_intake_deferred_routes.rs`

- [x] **Step 1: Write failing route materialization tests**

Current demand change:

- creates one parent-based Discovery Session and draft;
- initializes all 11 domains exactly from confirmed `domain_plan`;
- inherited domains preserve source status/reason/origin, reopened domains become unresolved with draft delta;
- no automatic freeze, plan, contract or run;
- new snapshot freeze supersedes old snapshot and every draft/confirmed old-snapshot contract in one transaction.

Backlog/new demand:

- create only deterministic draft demand plus record for `close_unaccepted`;
- preserve original change_requested acceptance/task/demand;
- never auto-start Discovery;
- `requires_correction` additionally creates the replacement chain from the embedded full blueprint.

- [x] **Step 2: Run tests and verify RED**

```bash
cd apps/workbench-api
cargo test --test change_intake_demand_change --test change_intake_deferred_routes -- --nocapture
```

- [x] **Step 3: Add `DiscoveryService::prepare_from_change_intake`**

This internal method only accepts immutable confirmation + matching prepared intent. Public Discovery continuation requires the completed Change Intake record.

- [x] **Step 4: Implement backlog/new-demand draft creation**

Use existing demand layout and repository rules. Do not occupy the execution slot or set the draft as current/executing.

- [x] **Step 5: Implement snapshot/contract supersession transaction**

When replacement snapshot becomes current, supersede every `draft` or `confirmed` contract for that demand bound to the old snapshot. Preserve historical run bindings.

- [x] **Step 6: Run tests and commit**

```bash
cd apps/workbench-api
cargo test --test change_intake_demand_change --test change_intake_deferred_routes --test policy_and_snapshot_invariants -- --nocapture
```

```bash
git add apps/workbench-api/src/services apps/workbench-api/src/db/repositories apps/workbench-api/src/ai_dev_fs/discovery.rs apps/workbench-api/tests/change_intake_demand_change.rs apps/workbench-api/tests/change_intake_deferred_routes.rs apps/workbench-api/tests/policy_and_snapshot_invariants.rs
git commit -m "feat: materialize change intake routes"
```

### Task 11: Prove The Backend-Only Replacement Vertical Slice

**Files:**

- Create: `apps/workbench-api/tests/change_intake_vertical_slice.rs`
- Create: `apps/workbench-api/tests/support/change_intake.rs`
- Modify: `apps/workbench-api/tests/support/mod.rs`
- Modify: `docs/product/MVP_VERTICAL_SLICE.md`

- [x] **Step 1: Write the full failing smoke test**

Deterministic flow:

```text
seed passed run + immutable change_requested acceptance
-> acknowledge machine policy + zh-CN presentation
-> start Change Intake
-> answer all fixed questions
-> scripted advisor recommends implementation_correction
-> confirm exact route/subject
-> materialize replacement chain + immutable record
-> reload database and audit projections
-> confirm replacement contract
-> old contract superseded, new task ready
-> run existing fake-backed task loop
-> new run passes and returns to Acceptance
```

Assert every old acceptance/run/evidence row and hash remains unchanged.

Add two independent backend smokes in the same test file:

```text
current_demand_change
-> confirm full 11-domain plan
-> materialize parent-based Discovery Session and draft
-> assert no automatic freeze, delivery plan, contract or run

backlog + close_unaccepted
-> materialize linked draft demand and immutable record
-> assert original acceptance/task/demand remain change_requested
-> assert no task, contract, Discovery Session or run is created
```

Run the deferred-route smoke for both `backlog` and `new_demand` through a table-driven case.

- [x] **Step 2: Run smoke and verify RED**

```bash
cd apps/workbench-api
cargo test --test change_intake_vertical_slice -- --nocapture
```

- [x] **Step 3: Add only missing integration glue**

Do not add new abstractions unless required by the failing smoke. Keep production service boundaries intact.

- [x] **Step 4: Run smoke plus backend regression**

```bash
cd apps/workbench-api
cargo test --test change_intake_vertical_slice -- --nocapture
cargo test --tests -- --nocapture
cargo fmt --check
```

Expected: PASS.

- [x] **Step 5: Update the documented MVP scenario and commit**

```bash
git add apps/workbench-api/tests/change_intake_vertical_slice.rs apps/workbench-api/tests/support docs/product/MVP_VERTICAL_SLICE.md
git commit -m "test: prove change intake replacement loop"
```

---

## Chunk 4: Chinese Workbench Integration On The Original Three-Column UI

### Task 12: Add Stable Change Intake Error Mapping And Typed Client

**Files:**

- Modify: `apps/workbench-web/src/api/client.ts`
- Modify: `apps/workbench-web/src/api/client.test.ts`

- [x] **Step 1: Write failing localization and API tests**

Cover:

- all persisted Change Intake statuses and routes map through the existing Chinese localization module;
- stable backend error codes map to Chinese, while unknown raw technical detail is shown in a secondary diagnostic field;
- policy response includes Chinese presentation and dual acknowledgement status;
- typed functions cover every Change Intake endpoint;
- command requests send token header and never place it in URL;
- stale demand switch responses are discardable by caller.

- [x] **Step 2: Run tests and verify RED**

```bash
cd apps/workbench-web
npm test -- src/api/client.test.ts
```

- [x] **Step 3: Extend the existing Chinese labels and status maps**

Keep code/paths/IDs/hashes unmodified. Do not add a general i18n dependency.

- [x] **Step 4: Add Change Intake DTOs and client methods**

Include session, questions, interactions, impact matrix, all route blueprints, confirmation subject, materialization state, record and integrity fields.

- [x] **Step 5: Run tests/typecheck and commit**

```bash
cd apps/workbench-web
npm test -- src/api/client.test.ts
npm run typecheck
```

```bash
git add apps/workbench-web/src/api apps/workbench-web/src/localization
git commit -m "feat: add typed change intake client"
```

### Task 13: Build The Embedded Change Intake Workspace And Inspector

**Files:**

- Create: `apps/workbench-web/src/features/change-intake/ChangeIntakeWorkspace.tsx`
- Create: `apps/workbench-web/src/features/change-intake/ChangeIntakeStageStrip.tsx`
- Create: `apps/workbench-web/src/features/change-intake/ChangeRequestContext.tsx`
- Create: `apps/workbench-web/src/features/change-intake/ChangeClarificationForm.tsx`
- Create: `apps/workbench-web/src/features/change-intake/ChangeRouteSelector.tsx`
- Create: `apps/workbench-web/src/features/change-intake/ChangeImpactMatrix.tsx`
- Create: `apps/workbench-web/src/features/change-intake/ChangeRouteConfirmation.tsx`
- Create: `apps/workbench-web/src/features/change-intake/ChangeIntakeRecordView.tsx`
- Create: `apps/workbench-web/src/features/change-intake/ChangeIntakeInspector.tsx`
- Create: `apps/workbench-web/src/features/change-intake/useChangeIntake.ts`
- Create: `apps/workbench-web/src/features/change-intake/ChangeIntakeWorkspace.test.tsx`
- Modify: `apps/workbench-web/src/styles/app.css`
- Modify: `apps/workbench-web/src/styles/tokens.css`

- [x] **Step 1: Write failing component tests**

Test:

- seven Chinese stages and current state;
- fixed questions block analysis until complete;
- AI recommendation and user selection are separate;
- unavailable route disabled with reason;
- overriding recommendation requires reason;
- backlog/new-demand requires current delivery disposition;
- confirmation shows exact selected blueprint before enabling action;
- materializing/failed/retry/completed states;
- immutable record view cannot edit;
- no component renders a topbar or project sidebar.

- [x] **Step 2: Run tests and verify RED**

```bash
cd apps/workbench-web
npm test -- src/features/change-intake/ChangeIntakeWorkspace.test.tsx
```

- [x] **Step 3: Build focused components and hook**

`useChangeIntake` owns request sequencing/abort and ignores responses for a no-longer-selected demand. Components receive typed state and callbacks only.

- [x] **Step 4: Match the original Workbench visual language**

Use existing tokens, 6-7px radii, compact typography, border-led grouping, Lucide icons and the original prototype density. The newer Change Intake HTML contributes only center-detail content order.

- [x] **Step 5: Run tests/typecheck and commit**

```bash
cd apps/workbench-web
npm test -- src/features/change-intake/ChangeIntakeWorkspace.test.tsx
npm run typecheck
```

```bash
git add apps/workbench-web/src/features/change-intake apps/workbench-web/src/styles
git commit -m "feat: build embedded change intake workspace"
```

### Task 14: Integrate Acceptance Entry, Original AppShell, And Inspector

**Files:**

- Modify: `apps/workbench-web/src/layout/AppShell.tsx`
- Modify: `apps/workbench-web/src/layout/AppShell.test.tsx`
- Modify: `apps/workbench-web/src/layout/ProjectSidebar.tsx`
- Modify: `apps/workbench-web/src/layout/InspectorPanel.tsx`
- Modify: `apps/workbench-web/src/features/acceptance/AcceptanceBar.tsx`
- Modify: `apps/workbench-web/src/features/acceptance/AcceptancePolicyGate.tsx`
- Modify: `apps/workbench-web/src/features/policy/PolicyGate.tsx`
- Modify when regression requires: every existing user-visible component under `apps/workbench-web/src/features/`
- Test: `apps/workbench-web/src/localization/userVisibleChinese.test.tsx`
- Modify: `apps/workbench-web/src/styles/app.css`

- [ ] **Step 1: Write failing shell integration tests**

Cover:

- change_requested Acceptance shows “启动变更受理” or “继续变更受理”;
- opening Intake keeps the same topbar, ProjectSidebar and InspectorPanel instances;
- center workspace switches without new window/navigation shell;
- Inspector tabs become 准备度/前后差异/审计 for Intake and restore for other workflows;
- changing project/demand cancels stale Intake requests and restores correct view;
- active Intake shows execution lock;
- Change Intake visible static product labels are Chinese and existing pages remain Chinese;
- the full render matrix from Task 4 still finds no visible English product copy across all Workbench workflows;
- strategy authorization sections come from backend presentation, not local duplicate strings.

- [ ] **Step 2: Run integration tests and verify RED**

```bash
cd apps/workbench-web
npm test -- src/layout/AppShell.test.tsx src/features/acceptance/AcceptanceBar.test.tsx
```

- [ ] **Step 3: Add explicit workspace mode to `AppShell`**

Use a discriminated state such as:

```ts
type WorkspaceMode =
  | { kind: "demand" }
  | { kind: "run"; taskId: string }
  | { kind: "change_intake"; intakeId: string };
```

Do not introduce React Router for this local MVP unless tests prove browser-history behavior is required.

- [ ] **Step 4: Embed Intake in the existing shell**

Pass Intake inspector content into the existing `InspectorPanel`. `ProjectSidebar` remains the only left nav and displays Chinese project/demand/loop status.

- [ ] **Step 5: Verify Change Intake preserves the existing Chinese shell**

Run the existing localization coverage and confirm the integration adds no visible English product copy. Preserve raw command output and IDs.

- [ ] **Step 6: Run frontend tests/typecheck/build and commit**

```bash
cd apps/workbench-web
npm test -- src/localization/userVisibleChinese.test.tsx
npm test
npm run typecheck
npm run build
```

Expected: PASS.

```bash
git add apps/workbench-web/src
git commit -m "feat: integrate chinese change intake workbench"
```

### Task 15: Verify The Full Local UI Flow Against The Original Prototype Baseline

**Files:**

- Create: `docs/reviews/CHANGE_INTAKE_WORKBENCH_VERIFICATION_2026-07-14.md`
- Modify: `docs/design/WORKBENCH_UI_DIRECTION.md`
- Modify: `README.md` only if the local start flow changed

- [x] **Step 1: Run all automated verification**

```bash
cd apps/workbench-api
cargo test --tests -- --nocapture
cargo fmt --check

cd ../workbench-web
npm test
npm run typecheck
npm run build
```

Expected: all PASS.

- [x] **Step 2: Start the real local API and Vite app**

Use existing startup commands and token flow. Do not print or persist the Workbench token in docs or fixtures.

- [x] **Step 3: Verify desktop UI in the browser**

At 1440px confirm:

- the outer layout matches `prototypes/demand-discovery-workbench.html` information architecture;
- no second sidebar/topbar appears in Change Intake;
- all product UI is Chinese;
- no text overlap or horizontal overflow;
- route selection, override reason, disposition, confirmation and retry states work;
- console has no errors.

- [x] **Step 4: Verify narrow viewport behavior**

At 390px confirm the main workspace appears before Inspector, stages scroll horizontally, cards become one column and buttons/text do not overflow.

- [x] **Step 5: Verify the real implementation-correction UI smoke**

Use seeded local fixture/fake advisor:

```text
Acceptance 请求变更
-> 启动变更受理
-> 完成固定澄清
-> 查看 AI 推荐和完整影响
-> 用户确认实现修正
-> 生成替代任务/合同草稿/不可变记录
-> 确认新合同
-> 执行按钮解锁
```

- [x] **Step 6: Record evidence and commit**

Document exact commands, viewport checks, screenshots/paths if created, console result, remaining out-of-scope browser automation, and the fact that the original prototype remains the UI baseline.

```bash
git add docs/reviews/CHANGE_INTAKE_WORKBENCH_VERIFICATION_2026-07-14.md docs/design/WORKBENCH_UI_DIRECTION.md README.md
git commit -m "docs: verify change intake workbench"
```

---

## Final Verification

- [x] Backend:

```bash
cd apps/workbench-api
cargo test --tests -- --nocapture
cargo fmt --check
```

- [x] Frontend:

```bash
cd apps/workbench-web
npm test
npm run typecheck
npm run build
```

- [x] Repository:

```bash
git diff --check
git status --short
```

- [x] Confirm no secrets, `.env` contents, Workbench token or Codex credentials were added to tracked files.
- [x] Confirm Change Intake never executes project commands and never confirms a route/contract on behalf of the user.
- [x] Confirm the outer UI still uses the original three-column Workbench shell.

Task 15 verification result: backend formatting, check, clippy, and all-target tests passed; frontend 15 test files / 120 tests, typecheck, and production build passed. Real desktop and 390px browser flows passed, including replacement-contract confirmation and historical evidence integrity after supersession. Detailed evidence is recorded in `docs/reviews/CHANGE_INTAKE_WORKBENCH_VERIFICATION_2026-07-14.md`.
