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
