# MVP Vertical Slice

Date: 2026-07-09

## Goal

Prove the loop engineering model with one local project, one active demand, one confirmed task contract, one Codex-backed task loop, and one evidence-backed acceptance record.

## Scenario

```text
create project
-> enter vague demand
-> generate clarification questions
-> record user answers
-> produce minimal Source of Truth drafts
-> freeze Source of Truth
-> split demand into user stories
-> select one user story
-> create one internal task
-> generate Loop Contract
-> user confirms Loop Contract
-> run Codex-backed task loop
-> run verification
-> show evidence and change summary
-> user accepts or sends changes back
-> record one knowledge candidate with +1/-1 feedback
```

## Demand Rule

One project may have many draft or backlog demands, but only one active executing demand at a time.

If the user adds a new idea while a demand is executing, the workbench must classify it as:

- a change to the current demand;
- a later backlog demand;
- unrelated to the project;
- or rejected as out of scope.

## Contract Rule

No confirmed Loop Contract means no automated task execution.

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

## Decision Boundary

Before execution, AI must ask enough questions to make demand, architecture, UI, testing, and acceptance boundaries clear.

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

## Non-Goals

The vertical slice does not include:

- CI/CD;
- K8s, VM, or remote deployment;
- multi-user SaaS;
- mobile app generation;
- line-level diff comments;
- default parallel task execution;
- automatic execution without confirmed user approval.
