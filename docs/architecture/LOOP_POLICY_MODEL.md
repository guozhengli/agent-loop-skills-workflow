# Loop Policy Model

Date: 2026-07-10

## Purpose

Every loop in the workbench must execute under an explicit contract. The MVP uses two contract layers because requirements discovery has a stable product-wide purpose, while implementation tasks need demand-specific permissions and success criteria.

```text
System Loop Contract
  fixed by the workbench product
  versioned and content-addressed
  acknowledged by the user
  used by repeatable control-plane loops

Task Loop Contract
  generated from one frozen Source of Truth snapshot
  specific to one internal task
  reviewed and confirmed by the user
  required before project mutation or command execution
```

No loop may run without one of these applicable contracts.

## System Loop Contracts

System Loop Contracts define workflows whose objectives and boundaries are the same for every project. They are shipped with the workbench and cannot be edited inside a demand.

MVP system contracts:

| Contract | Purpose | Project mutation |
|---|---|---|
| `system.demand-discovery@1` | Turn a vague demand into a frozen, reviewable execution package | `.ai-dev` draft and audit files only |
| `system.change-intake@1` | Classify a new idea during execution | No direct product-file mutation |
| `system.acceptance@1` | Present evidence and record the user's decision | Acceptance and audit files only |

The first implemented contract is `system.demand-discovery@1`.

System contract rules:

- the policy definition has an immutable semantic version and content hash;
- the backend enforces a machine-readable policy definition; Markdown provides the user-facing explanation;
- the user acknowledges the current version once per project and again after a policy version changes;
- every session records the exact policy id, version, and hash;
- a demand cannot override required outputs, forbidden actions, readiness gates, or confirmation points;
- policy upgrades never silently alter an in-progress session;
- a session started under one policy version finishes under that version or is explicitly migrated with user confirmation.

## Task Loop Contracts

A Task Loop Contract is generated only after:

1. a Source of Truth snapshot is frozen;
2. stories and internal tasks are generated from that snapshot;
3. the user confirms the delivery plan.

Each Task Loop Contract binds:

- project id;
- demand id;
- task id;
- Source of Truth snapshot id and content hash;
- task-context hash;
- allowed and forbidden actions;
- verification commands and evidence requirements;
- retry, timeout, no-progress, and escalation limits;
- decision boundary;
- user confirmation record.

Any material change to these inputs supersedes the contract. A superseded contract cannot start another run.

## Authority Order

When rules conflict, the most restrictive applicable rule wins:

```text
local security policy
-> system loop contract
-> frozen Source of Truth
-> task Loop Contract
-> task context
-> agent-generated plan
```

An agent may narrow its behavior further, but it may not grant itself more authority than an upstream rule.

## Execution Classes

The backend enforces three execution classes:

| Class | Examples | Required authority |
|---|---|---|
| `planning_read` | Read non-sensitive project files, inspect structure, ask questions | Acknowledged System Loop Contract |
| `planning_write` | Write demand drafts and audit records under `.ai-dev/` | Acknowledged System Loop Contract and authorized project root |
| `project_execute` | Modify product files, run commands, start servers | Confirmed Task Loop Contract bound to current snapshot |

Discovery never receives `project_execute` authority.
