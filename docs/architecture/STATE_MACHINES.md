# Workflow State Machines

Date: 2026-07-10

## Demand State

`is_current` is a UI selection and is separate from execution state. Multiple draft or backlog demands may coexist, but one project may have at most one demand in `executing` state.

```text
draft
-> discovering
-> review_ready
-> frozen
-> planned
-> executing
-> awaiting_acceptance
-> accepted
```

Alternate transitions:

```text
draft/discovering/review_ready -> cancelled
frozen/planned/executing -> change_requested -> discovering
executing -> blocked -> executing
awaiting_acceptance -> change_requested
any nonterminal state -> paused
paused -> previous state
```

Rules:

- only `executing` consumes the per-project active-execution slot;
- creating or selecting another draft demand never deactivates the executing demand;
- a demand reaches `frozen` only after a Source of Truth snapshot is confirmed;
- a demand reaches `planned` only after stories/tasks are confirmed;
- a demand reaches `executing` only after at least one Task Loop Contract is confirmed and a run starts.

## Discovery Session State

```text
policy acknowledgement (project-level precondition)
-> created
-> clarifying
-> drafting
-> review_ready
-> awaiting_freeze_confirmation
-> frozen
-> planning_tasks
-> awaiting_plan_confirmation
-> completed
```

`awaiting_policy_acknowledgement` is a project-level UI state, not a persisted Discovery Session state. The backend creates a Session only after the project has acknowledged the exact packaged policy id, version, and content hash.

Side states:

```text
clarifying/drafting/review_ready -> blocked
any active state -> paused
any active state -> cancelled
any active state -> policy_violation
```

Only the user may resolve a blocking decision, confirm freeze, or confirm the delivery plan.

## Source of Truth Snapshot State

```text
draft -> frozen -> current
current -> superseded
```

Frozen content is immutable. A correction creates another snapshot; it never edits the frozen snapshot in place.

## Task State

```text
draft
-> awaiting_contract
-> ready
-> running
-> verifying
-> passed
```

Alternate transitions:

```text
running/verifying -> warning
running/verifying -> blocked
running/verifying -> failed
blocked -> ready
failed -> ready          when retry remains inside contract
passed -> change_requested
```

## Task Loop Contract State

```text
draft -> review_ready -> confirmed -> superseded
draft/review_ready -> rejected
```

A confirmed contract becomes superseded when its Source of Truth snapshot, task context, permissions, success criteria, verification requirements, or decision boundary materially changes.

## Run State

```text
queued -> preparing -> running -> verifying -> reviewing -> passed
```

Terminal alternatives:

```text
cancelled
failed
blocked
policy_violation
```

Run records are append-only. Retry creates a new run/attempt record instead of rewriting the prior result.
