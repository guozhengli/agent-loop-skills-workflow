# MVP Vertical Slice

Date: 2026-07-09

## Goal

Prove the loop engineering model with one local project, one fixed and acknowledged discovery policy, one executing demand, one confirmed task contract, one Codex-backed task loop, and one evidence-backed acceptance record.

## Scenario

```text
create project
-> enter vague demand
-> show and acknowledge system.demand-discovery@1
-> generate clarification questions
-> record user answers
-> complete every required discovery domain
-> generate and validate all required demand and Source of Truth drafts
-> user confirms scope and material design decisions
-> user confirms Source of Truth freeze
-> create immutable snapshot id and content hash
-> split demand into user stories
-> select one user story
-> create one internal task
-> user confirms delivery plan
-> generate a Task Loop Contract bound to the snapshot
-> user separately confirms the Task Loop Contract
-> run Codex-backed task loop
-> run verification
-> show evidence and change summary
-> user accepts or sends changes back
-> record one knowledge candidate with +1/-1 feedback
```

## 已证明的交付后变更闭环

当一次运行已经通过并进入验收后，用户可以提交“需要修改”。系统不会改写旧 Acceptance、Run、Evidence、Source of Truth 或合同，而是进入受固定问题约束的 Change Intake。

```text
旧运行通过并生成不可变证据
-> 用户提交 change_requested 验收记录
-> 确认 Change Intake machine policy 与中文展示
-> 回答固定的六项变更澄清问题
-> Advisor 只读分析并给出四条路线之一
-> 用户确认精确路线与完整 blueprint
-> Materializer 写入不可变 Change Intake Record
```

第一版支持四条确定性路线：

- `implementation_correction`：生成 replacement plan/story/task 与 draft contract；用户再次确认合同后，旧合同 superseded、新任务 ready，随后可以运行新的 fake/Codex-backed task loop，并重新回到验收。
- `current_demand_change`：创建基于当前 snapshot 的 Change Discovery Session，复制当前 Source of Truth 作为可编辑草稿，并按已确认 domain plan 初始化全部 11 个领域；不自动 freeze、规划、生成合同或执行。
- `backlog`：创建关联原需求的非 current backlog demand；不启动 Discovery 或执行。
- `new_demand`：创建关联原需求的独立 draft demand；不启动 Discovery 或执行。

Backlog 和新需求在 `close_unaccepted` 下只关闭当前未接受交付并生成草稿；在 `requires_correction` 下会额外生成受锁定的 replacement task/contract，但仍必须由用户单独确认合同。

后端 smoke 已验证：

- replacement contract 确认会原子 supersede 旧合同并解锁新任务；
- 新 fake-backed task loop 通过后，demand 回到 `awaiting_acceptance`；
- 原 Acceptance、Run、Evidence 行与 acceptance record 文件逐字保持不变；
- current-demand-change 不自动新增 snapshot、plan、task、contract 或 run；
- backlog/new-demand 不占用执行槽，也不会把草稿设置为 current。

## Demand Rule

One project may have many draft or backlog demands, but only one demand in the `executing` state at a time. The demand currently selected in the UI is tracked separately from execution state.

If the user adds a new idea while a demand is executing, the workbench must classify it as:

- a change to the current demand;
- a later backlog demand;
- unrelated to the project;
- or rejected as out of scope.

## Contract Rules

Every loop requires an applicable contract.

Demand Discovery uses the fixed, product-owned `system.demand-discovery@1` System Loop Contract. The user acknowledges its version for the project. The demand cannot weaken its required discussion domains, files, readiness gates, forbidden actions, or confirmation points.

Project mutation and command execution require a task-specific Loop Contract that is bound to an immutable Source of Truth snapshot and separately confirmed by the user.

No applicable acknowledged or confirmed contract means no loop.

Before execution, the user must confirm:

- loop type;
- goal;
- inputs;
- allowed actions;
- forbidden actions;
- success criteria;
- stop conditions;
- violation conditions;
- retry policy;
- human decision points;
- evidence required;
- downstream effects;
- decision boundary.
- Source of Truth snapshot id and content hash;
- task-context hash;
- execution budgets and timeouts.

## Fixed Discovery Outputs

The discovery loop must create:

```text
.ai-dev/demands/DEMAND-0001/
  policy-reference.md
  demand.md
  discovery.md
  assumptions.md
  decisions.md
  readiness.md
  source-of-truth-draft/
    PROJECT_SOURCE_OF_TRUTH.md
    PRD.md
    ARCHITECTURE.md
    UI_SPEC.md
    TEST_PLAN.md
    ACCEPTANCE.md
    DECISION_BOUNDARY.md
```

The normative discovery goals, allowed actions, forbidden actions, readiness gates, user confirmation points, stop conditions, violation conditions, and evidence are defined in `docs/contracts/DEMAND_DISCOVERY_LOOP_CONTRACT_V1.md`; the backend-enforced definition is `docs/contracts/DEMAND_DISCOVERY_LOOP_CONTRACT_V1.json`.

## Decision Boundary

Before execution, the discovery AI must complete the fixed policy domains for product, scope, flows, functional behavior, architecture, UI, testing, security, execution boundaries, delivery planning, risks, and assumptions.

During execution, AI should decide routine implementation details inside the confirmed contract. It should ask the user only when it hits:

- missing boundaries;
- contract violations;
- repeated same-class failures;
- no-progress thresholds;
- architecture or product uncertainty;
- security or permission risk;
- user-initiated scope changes.

## Minimal Evidence

The first vertical slice must produce:

- Source of Truth files;
- a confirmed Loop Contract file;
- task context;
- run event log;
- verification command results;
- browser verification result when UI is involved;
- change summary;
- final acceptance record;
- one knowledge candidate with feedback.
- discovery policy id, version, hash, and acknowledgement record;
- discovery readiness and checkpoint confirmation records;
- frozen Source of Truth snapshot id and content hash.

## Non-Goals

The vertical slice does not include:

- CI/CD;
- K8s, VM, or remote deployment;
- multi-user SaaS;
- mobile app generation;
- line-level diff comments;
- default parallel task execution;
- automatic execution without confirmed user approval.
