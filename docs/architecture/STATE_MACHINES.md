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
-> not_started
-> ready
-> running
-> verifying
-> passed
```

`not_started -> ready` is a fixed authorization edge. It is performed only by the
same SQLite transaction that records the user's Loop Contract confirmation. The
`ready` state means the task is eligible to execute; it does not start a run or
claim a demand execution slot. `prepare_execution` is the only runtime operation
that claims the task, demand, and new run together. It starts an SQLite
`IMMEDIATE` transaction before checking the execution slot, so competing
connections that acquire the write lock within the local wait window serialize
into one winner and one workflow conflict. If the write lock remains unavailable
for the full window, `prepare_execution` returns the transient
`ExecutionSlotBusy` error instead of misclassifying the timeout as
`ActiveRunExists`; callers may retry it. Production connections keep a five-second
wait window.

Databases created before this invariant may contain a `confirmed` contract bound
to a `not_started` task. Reconfirming that contract deterministically reconciles
only that exact pair with an atomic `not_started -> ready` update after rerunning
the full discovery, readiness, verification-registry, assigned-contract, and
current-binding checks. It never changes tasks bound to draft or rejected
contracts, promotes a stale binding, or moves a task backward from `ready`,
`running`, `verifying`, or a terminal state.

Alternate transitions:

```text
running/verifying -> warning
running/verifying -> blocked
running/verifying -> failed
blocked -> ready
passed -> change_requested
```

`blocked -> ready` and the paired Demand `blocked -> planned` transition are
user-resolution-owned recovery edges. They require the latest blocked Run with a
durable `run_blocked` event, exactly one open recovery-category Decision bound to
that Run, and a still confirmed, assigned, current contract binding in the same
transaction. Unbound, unrelated, missing, or ambiguous Decisions cannot recover
the task. Interrupted-iteration detection likewise considers only open
recovery-category Decisions bound to the same Run. Resolving that recovery
Decision releases the next attempt even if an unrelated Decision for the old Run
remains open. These are not autonomous agent retry edges.

## Task Loop Contract State

```text
draft -> review_ready -> confirmed -> superseded
draft/review_ready -> rejected
```

A confirmed contract becomes superseded when its Source of Truth snapshot, task context, permissions, success criteria, verification requirements, or decision boundary materially changes. User confirmation atomically records `draft -> confirmed` and promotes the bound task `not_started -> ready`; neither state may be visible without the other.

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

The public Run and Task transition APIs do not expose `reviewing -> running` or
`verifying -> running`. Those back-edges exist only inside the coordinator-owned
disposition transaction for the exact iteration whose durable disposition is
`retry` or `continue`. Missing, mismatched, or other dispositions reject the
rewind. A user-approved recovery after a blocked terminal run creates a new
run/attempt and preserves the prior run.

Persisted Run, Task, Demand, and coordinator-disposition states are parsed
fail-closed. An unknown stored value returns `InvalidPersistedState`; it is never
coerced to a valid default state.

Terminal state transitions and their durable run event commit in the same
transaction. The stable terminal event names are `run_passed`, `run_failed`, and
`run_blocked`; SSE consumers may treat these as authoritative completion
signals. Payloads include `sequence`, `disposition`, and `reason` where those
fields apply.
