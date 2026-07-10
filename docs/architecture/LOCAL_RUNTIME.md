# Local Runtime

Date: 2026-07-09

## Purpose

The AI Loop Dev Workbench runs as a personal local control plane for one user. It coordinates project context, demand clarification, Loop Contract confirmation, task execution, and evidence capture on the user's machine.

It is not a hosted SaaS service and does not publish, deploy, push, or merge code in the MVP.

## Process Topology

```text
Browser
  -> Workbench Web
       React / TypeScript / Vite
       Local development server

Workbench Web
  -> Workbench API
       Rust / Axum
       JSON HTTP API
       Server-Sent Events for run logs

Workbench API
  -> SQLite
       Global local UI and workflow index

Workbench API
  -> Target Project
       Project files
       .ai-dev/ execution context

Workbench API
  -> AgentAdapter
       Codex CLI adapter in MVP
       Verification runner
```

## Local Storage

The workbench stores two kinds of state.

Global workbench state:

```text
data/
  workbench.db
```

This directory is local runtime state and is ignored by git.

Target project execution state:

```text
<target-project>/
  .ai-dev/
    source-of-truth/
    demands/
    loop-contracts/
    tasks/
    evidence/
    changes/
    decisions/
    knowledge/
```

SQLite stores indexes, statuses, comments, run events, and UI state. Markdown under `.ai-dev/` stores the execution-facing audit trail that agents read.

System Loop Contracts are versioned Workbench assets. Target projects store policy references, hashes, acknowledgements, and session evidence, but they cannot edit the policy definition inside a demand.

## Loop Gates

No loop may run without an applicable contract:

- Demand Discovery requires acknowledgement of the fixed `system.demand-discovery@1` System Loop Contract.
- Project mutation or command execution requires a confirmed task-specific Loop Contract bound to a frozen Source of Truth snapshot.

The API must reject task-run creation when:

- the task has no Loop Contract;
- the Loop Contract is still a draft;
- the Loop Contract was rejected or superseded;
- the task context no longer matches the confirmed contract.

The discovery API must reject planning actions when the policy version is not acknowledged. Discovery may write only draft and audit files under `.ai-dev`; it cannot modify product files or launch project commands.

## Local Permissions

After the user authorizes a target project directory, the MVP may:

- read and write files inside that project;
- create and update `.ai-dev/` files;
- run configured local test commands;
- start a local dev server when required for verification;
- run browser verification for local pages;
- inspect non-sensitive tool versions.

These broader actions apply only to confirmed task execution. System Discovery authority is limited to non-sensitive reads and `.ai-dev` planning writes.

The MVP must ask before:

- destructive deletes;
- git reset, checkout, or overwrite operations;
- modifying files outside the target project;
- reading secrets such as `.env`, keys, tokens, or certificates;
- installing system software;
- modifying global configuration;
- deployment, release, push, or merge actions;
- network actions that transmit private data;
- creating paid cloud or API resources.

## MVP Deferrals

The local runtime does not include:

- CI/CD;
- K8s or VM deployment;
- multi-user SaaS tenancy;
- mobile app generation;
- line-level diff comments;
- parallel task execution by default;
- a Claude Code adapter.

## Phase 0 Readiness

Phase 0 is ready when:

- the backend starts locally;
- the frontend starts locally;
- the frontend can call `/api/health`;
- the `.ai-dev/source-of-truth` fixture exists;
- there is still no agent execution path.
