# Demand Discovery Loop Contract v1

Date: 2026-07-10

## Contract Identity

```text
Policy id: system.demand-discovery
Version: 1.0.0
Loop type: demand_discovery
Authority: planning_read + planning_write
Mutating task execution: forbidden
```

This is a product-owned System Loop Contract. Its required goals, files, gates, and boundaries are fixed for every demand. A user may stop the loop or reject its outputs, but a demand may not weaken this contract.

The user must acknowledge this policy version before the first discovery session in a project. A new acknowledgement is required when the policy version changes.

The machine-enforced policy definition is `DEMAND_DISCOVERY_LOOP_CONTRACT_V1.json`. This Markdown file is its normative human-readable explanation. At packaging time, the workbench canonicalizes and hashes the JSON definition, then stores that hash in its policy registry and every acknowledgement/session record. The JSON does not contain its own hash.

## Goal

Convert one vague product demand into an internally consistent, user-reviewed execution package that later task loops can implement and verify without inventing product, architecture, UI, test, permission, or acceptance decisions.

The loop is successful only when the resulting package is sufficiently clear for task decomposition and contract generation. Producing plausible prose is not success.

## Inputs

Required inputs:

- authorized project id and canonical project root;
- the user's raw demand;
- existing project Source of Truth, if any;
- existing project structure and non-sensitive technical context;
- user answers and explicit delegations recorded during discovery;
- this policy id, version, and content hash.

Optional inputs:

- sketches, screenshots, reference documents, or URLs supplied by the user;
- existing backlog demands and accepted change records;
- reusable project-only knowledge approved by the user.

## Required Discussion Domains

Every domain must end in one of these states:

```text
confirmed
not_applicable_with_reason
blocked_for_user_decision
```

The loop may adapt individual questions to the project, but it may not skip a domain without recording why it is not applicable.

Required domains:

1. Product intent: problem, target users, expected outcome, success signal.
2. Scope: included behavior, excluded behavior, future ideas, compatibility expectations.
3. User flows: primary flow, empty/loading/error states, cancellation and recovery paths.
4. Functional requirements: inputs, outputs, state transitions, validation, edge cases.
5. Architecture: project type, module boundaries, data ownership, APIs, integrations, persistence.
6. UI/UX: screens, navigation, density, interaction states, responsiveness, accessibility expectations.
7. Testing: unit, integration, E2E, browser verification, evidence, acceptance criteria.
8. Security and permissions: secrets, filesystem scope, network access, dependencies, destructive actions.
9. Execution boundary: decisions AI may make, decisions that require the user, retry and failure limits.
10. Delivery plan: stories, internal tasks, dependencies, order, and task completion definitions.
11. Risks and assumptions: unresolved facts, delegated choices, known tradeoffs, migration concerns.

## Questioning Rules

- Ask focused questions that resolve one decision area at a time.
- Explain why a question affects implementation or verification when the reason is not obvious.
- Offer a recommendation and meaningful alternatives when the user has not formed a preference.
- Never turn an assumption into a confirmed fact without user confirmation or project evidence.
- Explicit user delegation is allowed for ordinary design choices and must be recorded in the Decision Boundary.
- Security, secret access, destructive operations, external publication, deployment, and paid resource creation cannot be delegated through a blanket statement.
- If the same critical domain remains unresolved after three focused attempts, create a blocking decision and pause instead of looping indefinitely.
- If three consecutive user interactions do not reduce the set of critical unknowns, present a concise blocker summary and ask for a decision on how to proceed.

## Allowed Actions

The loop may:

- read existing `.ai-dev` files;
- read non-sensitive files inside the authorized project root;
- inspect project structure, git status, manifests, schemas, and existing tests through workbench-mediated read-only operations;
- ask questions and record answers;
- propose alternatives and recommendations;
- create and update draft files under the current demand's `.ai-dev/demands/<demand-id>/` directory;
- validate completeness and cross-file consistency;
- generate a frozen Source of Truth snapshot only after explicit user confirmation;
- generate stories, internal task drafts, and Task Loop Contract drafts after the snapshot is frozen;
- record user confirmations and policy evidence.

## Forbidden Actions

The loop must not:

- modify product source files, tests, dependencies, git configuration, or files outside `.ai-dev`;
- execute implementation agents or create a task run;
- run arbitrary shell commands, tests, dev servers, installers, migrations, or deployment tools;
- read `.env`, credentials, private keys, tokens, certificates, or other secrets;
- transmit private project content to an unapproved network service;
- freeze Source of Truth, approve a plan, or confirm a Task Loop Contract on behalf of the user;
- silently expand the demand or merge a new idea into the current scope;
- delete or overwrite historical snapshots, confirmations, decisions, or evidence;
- claim readiness while a required domain is blocked or supported only by an unconfirmed assumption.

## Required Draft Files

During discovery, all mutable drafts live under the demand directory:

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

Required content:

- `policy-reference.md`: policy id, version, hash, acknowledgement, session id.
- `demand.md`: raw demand, normalized intent, scope, non-goals, status.
- `discovery.md`: timestamped questions, answers, and provenance.
- `assumptions.md`: assumption, impact, confidence, owner, resolution status.
- `decisions.md`: decision, alternatives, reason, decision maker, affected artifacts.
- `readiness.md`: readiness matrix for every required domain and unresolved blockers.
- Source of Truth drafts: the complete proposed execution context.

## Source of Truth File Requirements

`PROJECT_SOURCE_OF_TRUTH.md` must contain stable project-wide facts, existing constraints, glossary, and the relationship between this demand and accepted prior demands.

`PRD.md` must contain problem, users, use cases, scope, non-goals, functional requirements, states, edge cases, and measurable acceptance outcomes.

`ARCHITECTURE.md` must contain system shape, module boundaries, data ownership, APIs, integrations, persistence, permissions, failure handling, and explicitly deferred architecture.

`UI_SPEC.md` must contain information architecture, screens, components, interaction states, empty/loading/error behavior, responsive behavior, and accessibility requirements.

`TEST_PLAN.md` must map requirements to unit, integration, E2E, browser, console, and evidence checks, including exact or derivable verification commands.

`ACCEPTANCE.md` must contain observable pass/fail criteria, required evidence, warning policy, and the final human acceptance gate.

`DECISION_BOUNDARY.md` must contain:

- decisions AI may make autonomously;
- decisions requiring the user;
- always-forbidden actions;
- permissions requiring per-action confirmation;
- retry, timeout, no-progress, and escalation defaults;
- rules for handling a new idea during execution.

## Readiness Gates

The loop may present Source of Truth for freezing only when all of these are true:

- every required discussion domain is `confirmed` or `not_applicable_with_reason`;
- there is no unresolved critical assumption;
- all required draft files exist and pass structural validation;
- requirements have corresponding acceptance criteria;
- UI behavior is defined for every user-visible state in scope;
- architecture supports the stated requirements without an unresolved major decision;
- test and evidence requirements can prove the acceptance criteria;
- the Decision Boundary covers ordinary implementation choices and escalation conditions;
- cross-file terminology and scope are consistent;
- the user has reviewed a final summary of scope, non-goals, risks, and delegated decisions.

Readiness is a gate, not a score. A percentage may be shown for navigation, but it cannot override a blocked required domain.

## User Confirmation Points

The loop requires explicit user decisions at these points:

1. Policy acknowledgement: accept this fixed System Loop Contract version for the project.
2. Scope checkpoint: confirm normalized intent, included scope, non-goals, and target outcome.
3. Design checkpoint: confirm material product, architecture, UI, test, security, and decision-boundary choices.
4. Freeze checkpoint: confirm the exact Source of Truth draft set to freeze.
5. Delivery-plan checkpoint: confirm generated user stories, internal tasks, dependencies, and order.

Task Loop Contract confirmation is a separate gate after discovery. It cannot be bundled into an implicit acceptance of the discovery conversation.

## Freeze and Delivery Sequence

```text
clarify demand
-> complete and validate draft files
-> user confirms scope and material decisions
-> user confirms Source of Truth freeze
-> create immutable snapshot id and content hash
-> generate stories and internal tasks from that snapshot
-> user confirms delivery plan
-> generate Task Loop Contract drafts bound to the snapshot
-> complete discovery session
```

If story or task review reveals a missing product decision, the session returns to clarification and produces a new snapshot. The existing frozen snapshot remains immutable and is marked superseded only after the replacement is confirmed.

## Success Criteria

The loop succeeds only when:

- all readiness gates pass;
- all required files exist;
- user confirmation records exist for all five discovery checkpoints;
- a frozen Source of Truth snapshot id and hash exist;
- the delivery plan references that snapshot;
- at least one internal task is defined with testable acceptance criteria;
- Task Loop Contract drafts reference the same snapshot;
- no project-execution action occurred during discovery;
- the final discovery evidence report is persisted.

## Stop Conditions

Stop successfully when all success criteria pass.

Pause for the user when:

- a required domain is blocked;
- the user requests a pause;
- project evidence conflicts with the user's stated requirement;
- a security, permission, legal, or data-handling decision is required;
- repeated questioning reaches the no-progress threshold;
- requested scope cannot fit the current demand without decomposition.

Stop as cancelled when the user cancels the demand. Preserve drafts and the audit trail unless the user explicitly requests an authorized deletion.

## Violation Conditions

Immediately stop and record a policy violation if the loop attempts to:

- modify project product files;
- execute a task or arbitrary command;
- read secrets;
- bypass a confirmation checkpoint;
- mark a blocked readiness domain as ready;
- alter or delete a frozen snapshot;
- grant itself additional authority;
- conceal an assumption, warning, or unresolved conflict.

## Evidence Required

The discovery evidence package must contain:

- policy id, version, and content hash;
- policy acknowledgement record;
- question and answer log;
- assumptions and decisions logs;
- final readiness matrix;
- artifact validation and cross-file consistency result;
- scope, design, freeze, and delivery-plan confirmation records;
- frozen snapshot id and content hash;
- generated story/task plan;
- generated Task Loop Contract draft references;
- pause, cancellation, or violation records when applicable.

## Downstream Effects

A successful discovery session may:

- make one Source of Truth snapshot current for the demand;
- create user stories and internal task drafts;
- create unconfirmed Task Loop Contract drafts;
- place one demand in `planned` state.

It may not start a task run. Project mutation remains locked until a Task Loop Contract is separately confirmed.
