# AI Loop Dev Workbench MVP Spec

Date: 2026-07-09

## Product Intent

Build a personal local AI development workbench for turning vague product ideas into working Web projects through loop engineering.

The product is not a generic chatbot and not a SaaS platform in v1. It is a local Web control console that coordinates existing agents, initially Codex-first, with adapters reserved for Claude Code and future self-hosted/API runtimes.

The core product philosophy:

```text
Definition Before Autonomy.
Clarify deeply before execution; once execution starts, AI should decide autonomously inside agreed boundaries.
```

## MVP Success Criteria

The first successful MVP should complete one simple real Web project from end to end:

```text
vague demand
-> AI-guided clarification
-> PRD / architecture / UI / test plan
-> user freezes Source of Truth and Loop Contracts
-> system splits demand into user stories and internal tasks
-> user confirms plan
-> Codex-first task loops implement the project
-> unit / integration / E2E / browser verification pass
-> user reviews final evidence and accepts
```

CI/CD, K8s/VM deployment, multi-user SaaS, mobile app generation, and full self-hosted agent runtime are out of MVP scope.

## Key Concepts

### Project

A local software project managed by the workbench.

Different projects may execute concurrently. Within one project, only one demand may be actively executing at a time.

### Demand

A demand is one vague user request or product intent. One demand may produce multiple user stories.

One project can have many demands over time:

```text
Project
  Demand
    User Stories
      Internal Tasks
```

Rules:

- One project may have many draft/backlog demands.
- One project may have only one active executing demand.
- If the user adds a new idea while a demand is executing, the system must classify it as a current-demand change, a later demand, or unrelated.

### Source of Truth

The canonical project context that all agents must follow.

MVP files:

```text
.ai-dev/source-of-truth/
  PROJECT_SOURCE_OF_TRUTH.md
  PRD.md
  ARCHITECTURE.md
  UI_SPEC.md
  TEST_PLAN.md
  ACCEPTANCE.md
```

The Web UI may store comments and indexes in SQLite, but execution agents read synchronized Markdown.

### Loop Contract

Every automated loop must have a user-confirmed contract before it can execute.

No Loop Contract, no automation.

Required fields:

```text
Loop type
Goal
Inputs
Allowed actions
Forbidden actions
Success criteria
Stop conditions
Violation conditions
Retry policy
Human decision points
Evidence required
Downstream effects
```

### Decision Boundary

The explicit agreement about what AI may decide by itself and what must return to the user.

During execution, AI should not ask the user for ordinary implementation choices that are inside the contract. It should pause only when it hits missing boundaries, violations, repeated failures, architecture/product uncertainty, security issues, or user-initiated changes.

## Loop Types

### Demand Discovery Loop

Purpose: turn vague demand into clear Source of Truth.

AI asks questions until readiness is sufficient. It should not allow execution if key uncertainty remains.

Readiness gates:

```text
PRD readiness
Architecture readiness
UI readiness
Test readiness
Loop contract readiness
Decision boundary readiness
```

### Change Intake Loop

Purpose: handle new user ideas during execution.

Flow:

```text
user adds idea
-> draft change
-> Change Intake Agent asks why, when, scope, success criteria
-> recommends join current demand / backlog / split / reject
-> user confirms
-> update Source of Truth, tasks, or backlog
```

### Task Development Loop

Purpose: implement internal tasks autonomously.

Flow:

```text
read Task Context + Source of Truth + Loop Contract
-> Task Guard checks boundaries
-> AgentAdapter runs Codex CLI
-> Verification Runner executes tests and browser checks
-> Change Reviewer checks against Source of Truth
-> pass, retry, warn, or pause for decision
```

### Acceptance Loop

Purpose: summarize results for final human approval.

The system presents evidence, warnings, test summaries, browser verification, and change summaries. User approves or sends changes back into Change Intake / Task Development.

### Knowledge Loop

Purpose: extract reusable knowledge after successful tasks/projects.

Candidates:

```text
prompt / skill templates
task templates
validation strategies
engineering decision patterns
high-quality result examples
```

AI may suggest candidates, but users control promotion.

Each knowledge item supports:

```text
+1 / -1 feedback
trusted / suggested / experimental / rejected / project-only
source project/task
usage count
success/failure notes
applicable scenarios
```

## User Participation Model

User participates heavily in:

- demand clarification
- PRD / architecture / UI / test definition
- Loop Contract and Decision Boundary confirmation
- active change intake
- final acceptance
- optional knowledge review

User should not normally participate in:

- ordinary coding decisions inside a confirmed task
- routine test failure repair
- implementation details covered by Source of Truth

## UI Direction

The UI should feel closer to the Codex app than to a traditional admin dashboard.

It should be an engineering workbench:

- project sidebar
- active demand context
- engineering board
- user story cards
- internal task progress strips
- agent run state
- change summaries
- evidence and logs
- Source of Truth side panel
- decision queue only for exceptions

Task card progress strip:

```text
solid green: passed
flashing green: running
red: failed / blocked
orange: warning but not blocking
light gray: not started
```

## Commit-Style Change Conversation

Every meaningful AI development cycle produces a Change Summary:

```text
what changed
why it changed
affected files/modules
tests run
browser verification
warnings/risks
contract compliance
```

The user may comment like a git/PR message. AI can ask follow-up questions and produce a Final Change Intent.

MVP supports:

- task-level discussion thread
- change-summary discussion thread

Line-level diff comments are deferred.

## Execution Architecture

Recommended MVP approach:

```text
Local Web UI
  React / TypeScript / Vite

Local backend
  Rust / Axum
  SQLite

Agent execution
  AgentAdapter abstraction
  Codex CLI adapter first
  Claude Code adapter later

Project storage
  .ai-dev/ inside target project for execution context
  global local database for UI indexes and knowledge registry
```

AgentAdapter contract should support:

```text
prepare workspace
write task context
run agent command
stream output
collect file changes
stop/cancel
return run summary
```

## Project Storage Model

Target project:

```text
.ai-dev/
  source-of-truth/
  demands/
  tasks/
  loop-contracts/
  evidence/
  changes/
  decisions/
```

Workbench global storage:

```text
projects
demands
comments
runs
knowledge_registry
feedback
ui_state
agent_adapters
```

## Permissions Model

After the user authorizes a project directory once:

Allowed by default inside project scope:

- read/write project files
- create `.ai-dev/` files
- run tests
- start dev server
- run browser verification
- inspect logs
- create task workspaces/worktrees if configured

Allowed system reads:

- check tool availability
- inspect non-sensitive versions
- inspect ports/processes needed for dev server

Requires confirmation:

- destructive deletes
- git reset/checkout overwrites
- modifying files outside project
- reading secrets such as `.env`, keys, tokens
- installing system software
- modifying global config
- deployment/release/push/merge
- network actions that transmit private data
- paid cloud/API resource creation

## Verification Strategy

MVP should support:

```text
unit tests
integration tests
E2E tests
browser interaction verification
console error checks
screenshots as evidence
```

Visual regression is deferred.

Failure policy:

- retry automatically inside contract
- pause after repeated same-class failures
- pause if no progress is detected
- pause if a fix requires product, architecture, schema, permission, or security decisions

## Initial Project Types

MVP should support:

1. Frontend-first Web app:
   - React / TypeScript / Vite
   - mock data
   - E2E and browser verification

2. Full-stack Web app:
   - React / TypeScript / Vite
   - Rust / Axum backend
   - SQLite
   - API + integration tests

The system should choose based on demand, but offer user override.

Future:

- Tauri desktop shell
- mobile app direction
- cloud runners
- CI/CD

## Open Design Questions

- Exact schema for demands, user stories, internal tasks, and runs.
- Whether Codex CLI output is sufficiently structured or needs a wrapper protocol.
- How much of browser verification should be generated as Playwright tests vs direct browser driving.
- How to represent Source of Truth diffs in the UI.
- Whether task workspaces use git worktrees by default or only for parallel tasks.
- How to safely support Claude Code adapter.

## First Build Milestone

Build a vertical slice:

```text
create project
enter vague demand
AI generates clarification questions
freeze minimal Source of Truth
split one demand into 2-3 user stories
confirm one user story
generate Loop Contract
run one Codex-backed task loop
run tests/browser verification
show Change Summary and Evidence
extract one knowledge candidate with +1/-1
```

This milestone proves the loop engineering model before expanding breadth.
