# Evidence and Acceptance Vertical Slice Design

Date: 2026-07-11
Status: Reviewed and approved for implementation planning

## Purpose

Complete the first executable MVP loop after Task 14 by connecting the confirmed Task Loop Contract to a real Codex-backed background run, durable run events, evidence review, explicit human acceptance, and one feedback-bearing knowledge candidate.

This slice proves the shortest trustworthy chain:

```text
confirmed Task Loop Contract
-> Codex Maker executes inside the contract
-> deterministic verification produces evidence
-> independent read-only Codex Checker reviews the result
-> Workbench streams and persists the run
-> user accepts or requests changes
-> Workbench writes an immutable acceptance record
-> accepted work produces one knowledge candidate
```

The slice does not implement a general workflow engine. It adds only the runtime and UI needed to close one local, personal, single-demand task loop.

## Product Decisions

### Acceptance vocabulary

The user has exactly two final actions:

- `Accept`: approve the evidence-backed result.
- `Request changes`: return the demand for more work with a required reason.

There is no irreversible `Reject` action. A requested change is part of the continuing product loop, not a terminal rejection of the demand.

### Completion authority

The Codex Maker may recommend completion but cannot mark a task passed. The coordinator may mark a task passed only after:

- current contract, snapshot, and task-context bindings remain valid;
- deterministic verification passes;
- every required evidence item exists;
- the independent Checker returns `approved` with complete per-criterion and per-evidence results;
- required change-summary and evidence records have been persisted.

The user, not either model process, is the only authority that may accept the demand.

### Checker independence

The MVP uses the same Codex CLI product for Maker and Checker, but treats them as independent runtime roles:

- separate process invocation;
- fresh, non-resumed context;
- different system instructions and strict output schema;
- Checker receives a sanitized read-only review workspace;
- Checker cannot edit the target project or execute project commands;
- Maker conversation, rationale, and self-assessment are not included unless they are part of durable evidence;
- the backend performs deterministic completeness checks before invoking the Checker.

This is process, context, and authority independence, not model-provider diversity. A future adapter may replace the Checker without changing coordinator or UI contracts.

### Fixed acceptance loop

Final acceptance runs under a product-owned `system.acceptance@1` System Loop Contract. Its boundaries are fixed:

- required inputs: passed run, current immutable bindings, change summary, reviewer result, and required evidence;
- required presentation: criterion status, verification evidence, changed files, reviewer findings, and unresolved limitations;
- allowed writes: acceptance and audit files under `.ai-dev/`, SQLite acceptance records, feedback, and knowledge-candidate metadata;
- forbidden actions: product-file mutation, task execution, command execution, contract weakening, inferred user approval, or hidden evidence omission;
- required confirmations: an explicit user `Accept`, or explicit `Request changes` with a non-empty reason;
- outputs: immutable acceptance record; accepted flows also create one suggested knowledge candidate;
- stop conditions: decision recorded, stale binding detected, evidence incomplete, or conflicting prior decision;
- violation behavior: block the action and preserve the passed run for inspection.

The demand cannot weaken these acceptance rules.

Task 15 must package the fixed contract as:

```text
docs/contracts/ACCEPTANCE_LOOP_CONTRACT_V1.md
docs/contracts/ACCEPTANCE_LOOP_CONTRACT_V1.json
```

The machine identity is `system.acceptance` version `1.0.0`; `system.acceptance@1` is the product shorthand. The backend canonicalizes and hashes the JSON exactly as it does for Demand Discovery, validates it against runtime constants, and registers it in `system_loop_policies` at startup.

The machine contract fixes at least these fields: authority, required inputs, required presentation sections, allowed operations, forbidden operations, allowed decisions, required output files, success requirements, stop conditions, and violation conditions. Runtime validation compares all security- and authority-relevant lists with compiled constants so editing packaged JSON cannot silently expand permission.

The user acknowledges this exact policy id, version, and hash once per project and again after a policy version changes. That acknowledgement authorizes the fixed acceptance workflow, but it never substitutes for the explicit `Accept` or `Request changes` decision required for each passed run.

## Scope

### In scope

- start one confirmed task through an authenticated API;
- package, register, present, and acknowledge `system.acceptance@1`;
- execute the synchronous coordinator in a managed Tokio background runtime;
- enforce one active executing demand per project;
- invoke the existing Codex Maker adapter and verification runner;
- add an independent read-only Codex Checker;
- persist and stream run events through authenticated SSE over `fetch`;
- expose a run timeline, evidence inspector, and change-summary thread;
- record `Accept` or `Request changes` transactionally;
- write acceptance Markdown bound to immutable hashes;
- create one suggested knowledge candidate after acceptance;
- record one `+1` or `-1` feedback decision;
- request durable cancellation during any active run phase;
- resume the UI from SQLite after browser or backend restart.

### Out of scope

- automatic implementation restart after `Request changes`;
- full `system.change-intake@1` implementation;
- parallel task execution;
- Claude Code integration;
- model-provider diversity for Checker;
- general event broker infrastructure;
- hosted execution, CI/CD, deployment, multi-user auth, or mobile UI;
- line-level diff review;
- real browser automation for UI-changing tasks;
- OS-level filesystem or network sandboxing beyond the documented personal-local threat model.

The first real end-to-end demonstration should use a backend-only task because Task 14 deliberately blocks UI-changing tasks until browser verification is implemented.

## Architecture

```mermaid
flowchart LR
    UI["React Workbench"] -->|"authenticated commands"| API["Axum API"]
    UI -->|"authenticated fetch SSE"| EVENTS["Run event endpoint"]
    API --> RUNTIME["TaskExecutionRuntime"]
    RUNTIME --> COORD["LoopCoordinator"]
    COORD --> MAKER["Codex Maker"]
    COORD --> VERIFY["Verification Runner"]
    COORD --> CHECKER["Read-only Codex Checker"]
    COORD --> DB["SQLite source of truth"]
    VERIFY --> FILES[".ai-dev evidence files"]
    CHECKER --> DB
    EVENTS --> DB
    API --> ACCEPT["AcceptanceService"]
    ACCEPT --> DB
    ACCEPT --> FILES
```

SQLite remains the runtime source of truth. SSE reads persisted events from SQLite rather than depending on an in-memory broadcast channel. In-memory runtime state owns only currently running process handles and cancellation signals; losing it must not lose completed events, evidence, decisions, or acceptance state.

The slice has several modules, but they are not independent products: runtime events feed evidence, Checker output gates pass, pass gates acceptance, and acceptance creates the knowledge candidate. They are implemented as sequential chunks in one vertical-slice plan so every chunk has a testable consumer.

## Backend Components

### TaskExecutionRuntime

Add a cloneable runtime service to `AppState`. It owns a small registry of active local runs and delegates blocking coordinator work to `tokio::task::spawn_blocking`.

Command endpoints:

- `POST /api/tasks/:task_id/runs` with no adapter-selection body; production MVP always uses the configured Codex runtime and returns `202 Accepted` with the prepared run;
- `POST /api/runs/:run_id/cancel`; repeated requests are idempotent and return the current cancellation/run state.

Responsibilities:

- validate that the production Maker, Checker, and verification dependencies are available before creating a run;
- synchronously prepare a durable run and return its id to the HTTP caller;
- register one durable cancellation request plus in-memory handles for Maker, verification, and Checker processes;
- spawn the coordinator loop without holding an Axum request open;
- translate unhandled runtime failures into persisted terminal run events and state;
- reject a second active run for the same project/demand;
- reconcile a prepared/running run after restart using persisted coordinator state.

The coordinator lifecycle should be split without duplicating guard logic:

```text
prepare_run(task_id, adapter_kind)
-> capability check and Task Guard preflight
-> one SQLite transaction claims the project execution slot
-> durable preparing Run returned to caller

execute_prepared_run(run_id, task_id, maker, verifier, checker)
-> existing iteration protocol until terminal disposition
```

`run_task` remains a convenience wrapper for tests and non-HTTP callers. Both paths must reuse the same guarded iteration implementation.

User confirmation of a Loop Contract is the sole authority for the Task fixed edge `not_started -> ready`. The repository performs the contract `draft -> confirmed` update and the bound task promotion in one SQLite transaction after validating discovery completion, readiness, the verification registry, assignment, and current binding. `ready` grants execution eligibility only; it does not start work. `prepare_execution` later claims the task, demand, and new run atomically, using an SQLite `IMMEDIATE` transaction before its slot checks. Concurrent connections that obtain the write lock within the local wait window serialize into one winner and one workflow conflict; exhausting that window returns the typed transient `ExecutionSlotBusy` error for retry rather than `ActiveRunExists`. Production retains the five-second wait. Historical `confirmed + not_started` pairs rerun the same validation before reconciliation; a stale historical binding is not promoted, draft/rejected contracts are unaffected, and later task states never regress.

Run and task stages are changed with conditional repository transitions, for example `preparing -> running -> verifying -> reviewing -> passed`. Public transition APIs reject `reviewing -> running` and `verifying -> running`; only the coordinator-owned disposition transaction may perform both after proving that the exact iteration belongs to the run/task and has a durable `Retry` or `Continue` disposition. These back-edges grant no new execution authority: the next iteration begins at planning and passes through a fresh guard decision, execution, verification, and review. `Passed` and all terminal states cannot loop back. Failure and recovery helpers use expected active states, so a stale or duplicate transition cannot overwrite a newer terminal state. User resolution alone owns Task `blocked -> ready` and Demand `blocked -> planned`; it must identify the latest blocked Run with a durable `run_blocked` event, require exactly one open recovery-category Decision bound to that Run, and revalidate the confirmed/current binding in the same transaction. Unknown persisted Run, Task, Demand, or coordinator-disposition values fail closed with `InvalidPersistedState` instead of being mapped to a valid fallback.

At startup, reconciliation classifies every active run:

- `preparing` with no prepared iteration: resume automatically after capabilities and bindings are revalidated;
- active run whose latest iteration and disposition are fully persisted: resume from the next coordinator step;
- a prepared mutating iteration without a persisted result: use the existing interrupted-iteration rule and block for human recovery instead of replaying mutation; after blocking, only an open recovery-category Decision bound to that Run keeps the iteration interrupted, so resolving it permits a fresh attempt even if unrelated Decisions remain open;
- stale bindings, unavailable capabilities, or an unresolved cancellation request: persist a blocked or cancelled terminal result and release the execution slot.

`POST /api/runs/:run_id/cancel` sets `cancellation_requested_at` first, appends `run_cancellation_requested`, and then signals every live process handle. Coordinator phase boundaries also inspect the durable flag, so a request survives backend restart. Cancellation never deletes evidence or restores project files.

### Runtime dependency factory

Introduce a narrow factory boundary so Axum integration tests do not invoke a real Codex executable. Trait objects crossing into `spawn_blocking` are `Send + 'static`:

```text
TaskRuntimeFactory
  check_capabilities() -> capability report
  create_bundle(run_id) -> {
    maker: AgentAdapter,
    verifier: VerificationRunner,
    checker: ChangeReviewer,
    cancellation: RunCancellation
  }
```

Production uses Codex CLI plus `LocalVerificationRunner`. Tests use scripted implementations. The factory does not decide workflow state.

The bundle shares a cancellation token while each process-owning component retains its cloneable `ProcessSupervisor`. `RunCancellation` requests cancellation across all three phases without granting the runtime authority to decide the final run status.

### Codex Checker

Add a `CodexCliReviewer` implementation of `ChangeReviewer`.

Its input contains only:

- frozen Source of Truth documents and hashes;
- confirmed Task Loop Contract;
- task title and body;
- actual changed-file summary;
- deterministic verification result and evidence manifest;
- current iteration state hash;
- prior unresolved Checker findings, if this is a repair iteration.

Its structured output is exact and closed:

```json
{
  "status": "approved | changes_requested | blocked",
  "summary": "string",
  "findings": [
    {
      "severity": "blocking | warning",
      "criterion": "exact criterion or boundary identifier",
      "message": "string",
      "evidence_refs": ["evidence id or changed path"]
    }
  ],
  "criterion_results": [
    {
      "criterion": "exact success criterion",
      "satisfied": true,
      "evidence_refs": ["evidence id or changed path"]
    }
  ],
  "evidence_results": [
    {
      "requirement": "exact required evidence entry",
      "satisfied": true,
      "evidence_refs": ["evidence id"]
    }
  ]
}
```

Backend validation rejects missing, duplicate, or unknown criterion/evidence keys. `approved` is invalid if any required item is false or a blocking finding exists.

The Checker gets a newly created sanitized mirror, but the model does not receive shell, unified-exec, browser, computer-use, MCP/plugin/app, workspace-dependency, or fan-out tools. The Rust backend verifies the mirror still matches the execution-bound workspace hash, reads only the coordinator-observed changed files from that mirror, and builds a bounded UTF-8 review packet outside the mirrored project content. Codex receives the frozen inputs, verification evidence, and that backend-mediated packet under `read-only` sandboxing with a cleared ambient environment, bounded output, timeout, redaction, and no project write-back path. Any command or external-tool event is therefore a runtime-policy violation and fails closed. The backend also validates that every returned evidence reference names an actual changed path or verification evidence reference. Checker events use the same durable `run_events` sink with Checker-specific event types. `ChangeReviewer` gains a streaming default method parallel to `AgentAdapter`; scripted reviewers keep the non-streaming implementation while `CodexCliReviewer` emits redacted events.

### Completion evidence finalizer

After verification and Checker approval, but before the coordinator transitions the task or run to `passed`, an `EvidenceService` finalizes the run evidence:

- projects the structured Checker result to `reviewer.md`;
- writes `change-summary.md` from persisted iteration change summaries;
- writes `file-changes.md` from coordinator-observed paths, never Maker-only claims;
- creates one `change_summaries` row;
- creates or updates the final evidence-manifest record and writes `manifest.json`;
- verifies every manifest path and content hash after writing.

The finalizer is idempotent for `(run_id, final_iteration_id)`. It follows the existing Task 14 file-snapshot/restore pattern for ordinary errors. Startup integrity checks detect a missing or mismatched final artifact; such a run cannot be accepted even if its historical status is `passed`.

### Run event stream

Add two query surfaces:

- `GET /api/runs/:run_id`: current run summary and durable stage state;
- `GET /api/runs/:run_id/events/stream?after_seq=<n>`: SSE stream of persisted events.

The stream uses `fetch`, not browser `EventSource`, so it can send `X-Workbench-Token`. This endpoint requires both the approved browser origin and the write token even though ordinary read-only GET routes remain token-free in the current local model.

Because the current global middleware exempts GET requests, the SSE handler must call a shared route-level browser-write authorization helper before opening the stream. CORS alone is not authentication.

The server polls SQLite for events after the cursor, emits ordered records with `id: <seq>`, and sends a heartbeat while the run is nonterminal. Reconnection resumes from the last sequence without duplicating UI entries. The stream closes after all terminal events are delivered.

A focused `RunEventRepository` is the only sequence allocator. A unique `(run_id, seq)` index protects ordering if process callbacks and coordinator stage events arrive concurrently. The repository emits both model-runtime rows and the following coordinator-owned stage rows:

Event families are stable UI contracts:

```text
run_prepared
planning_started / maker_event / planning_completed
guard_authorized / guard_blocked
execution_started / maker_event / execution_completed
verification_started / verification_completed
review_started / checker_event / review_completed
iteration_disposition
run_passed / run_failed / run_blocked / run_cancelled
```

`run_passed`, `run_failed`, and `run_blocked` are authoritative terminal events.
They commit in the same transaction as the terminal Run/Task/Demand state and
carry `sequence`, `disposition`, and `reason` where applicable for SSE consumers.

Raw payloads remain redacted before persistence. The frontend may render a friendly label but must retain the original event type, sequence, and timestamp for audit inspection.

### Acceptance policy API

The existing policy routes become registry-backed instead of being hard-coded to Demand Discovery:

- `GET /api/system-loop-policies/system.acceptance/versions/1.0.0` returns the fixed policy reference and presentation data;
- `GET /api/projects/:project_id/policy-acknowledgements?policy_id=system.acceptance&version=1.0.0` returns acknowledgement state;
- `POST /api/projects/:project_id/policy-acknowledgements` accepts the exact policy reference and rejects a stale or unknown hash.

The Discovery UI continues to request and acknowledge `system.demand-discovery` through the same generic registry without changing its behavior.

### Evidence query service

Add an aggregate endpoint:

- `GET /api/tasks/:task_id/evidence`

It returns the latest task/run chain:

- task, demand, contract, snapshot, and task-context bindings;
- run and iteration status;
- verification evidence items;
- browser verification status;
- reviewer result and findings;
- actual changed files;
- iteration and final change summaries;
- acceptance record, when present;
- acceptance policy reference and acknowledgement status;
- knowledge candidate and latest feedback, when present.

Artifact content is read only from canonical stored paths beneath `.ai-dev/evidence/`, `.ai-dev/changes/`, `.ai-dev/acceptance/`, or `.ai-dev/knowledge/`. Arbitrary path input is never accepted. The response marks missing or hash-mismatched artifacts as invalid instead of silently omitting them.

### AcceptanceService

The authenticated endpoint is:

- `POST /api/runs/:run_id/acceptance`

Request:

```json
{
  "decision": "accepted | change_requested",
  "reason": "required for change_requested"
}
```

Preconditions:

- the bundled `system.acceptance@1` policy exists, passes runtime validation, and is registered;
- the project has acknowledged the exact policy id, version, and hash;
- the run is the latest passed run for the task;
- the task is `passed`;
- the demand is `awaiting_acceptance`;
- snapshot, task-context, and contract bindings are still current;
- deterministic evidence and Checker approval remain complete;
- there is no conflicting prior acceptance decision.

SQLite and the filesystem cannot share a real atomic transaction. The service uses a durable write-intent protocol:

1. Render every deterministic projection and write it to a same-filesystem temporary path.
2. Open one SQLite transaction, revalidate every acceptance precondition, and insert one `acceptance_write_intents` row containing generated ids, decision payload, target paths, hashes, and expected pre-transition states. Commit without changing demand/task status.
3. Atomically rename prepared files into their final canonical paths.
4. Open a second SQLite transaction, revalidate the intent and installed hashes, insert final acceptance/candidate rows, apply workflow transitions, and delete the write intent.
5. If installation fails, retain or mark the intent failed while workflow statuses remain unchanged; a retry reuses the same generated ids.
6. On startup, reconcile every intent: finish a matching prepared/installed intent, or mark it failed and remove only its uncommitted per-record projections. A committed final row with a missing or mismatched file is an integrity blocker and is never silently accepted.

This protocol makes crash recovery explicit without claiming impossible cross-resource atomicity.

`accepted` behavior:

- append immutable acceptance record;
- transition demand `awaiting_acceptance -> accepted`;
- leave task and run as `passed`;
- create one `suggested` knowledge candidate from the accepted task, final change summary, and evidence references;
- write matching acceptance and knowledge-candidate projections.

`change_requested` behavior:

- require a trimmed non-empty reason;
- append immutable acceptance record;
- transition demand `awaiting_acceptance -> change_requested`;
- transition task `passed -> change_requested`;
- preserve the passed run and all evidence unchanged;
- do not start another run;
- do not automatically supersede the contract until Change Intake determines whether requirements or execution bindings materially changed;
- write acceptance Markdown containing the reason and next required control-plane step.

Repeated identical requests return the existing record. A later conflicting decision returns `409 Conflict`.

The aggregate evidence response exposes `acceptance_policy_acknowledged: false` before the one-time policy acknowledgement. In that state the evidence remains readable, but both decision commands are locked.

### Knowledge feedback

The authenticated endpoint is:

- `POST /api/knowledge-candidates/:candidate_id/feedback`

Request:

```json
{
  "value": 1,
  "note": "optional short reason"
}
```

`value` must be `1` or `-1`. The first feedback is append-only and updates candidate status transactionally:

- `+1`: `suggested -> trusted`;
- `-1`: `suggested -> rejected`.

MVP permits one final feedback decision per candidate. A repeated identical request is idempotent; a conflicting second value returns `409 Conflict`.

## SQLite Model

Add a new migration rather than rewriting prior migrations.

### acceptance_records

```text
id
project_id
demand_id
task_id
run_id
policy_id
policy_version
policy_hash
policy_acknowledgement_id
decision                 accepted | change_requested
reason                   nullable only for accepted
source_snapshot_id
source_snapshot_hash
task_context_hash
loop_contract_id
loop_contract_hash
evidence_manifest_hash
change_summary_hash
reviewer_result_hash
knowledge_candidate_id   nullable for change_requested
record_path
record_hash
created_at
```

Constraints:

- one acceptance record per run;
- all ids reference the exact reviewed chain;
- accepted records require a null or informational reason;
- change-requested records require a non-empty reason at the service boundary;
- rows are append-only.

### acceptance_write_intents

```text
id
acceptance_id
knowledge_candidate_id   nullable
run_id
decision_json
expected_state_json
projection_json
status                    prepared | failed
failure_reason            nullable
created_at
updated_at
```

Write intents are recovery metadata, not acceptance decisions. Only a committed `acceptance_records` row authorizes a final workflow transition.

### Existing tables

Use existing tables rather than introducing parallel stores:

- `run_events`: SSE source;
- `evidence_items`: verification and summary evidence;
- `change_summaries`: one final task-level summary for the passed run;
- `knowledge_candidates`: one candidate created after acceptance;
- `feedback`: one `+1/-1` record;
- `reviewer_results` and `iteration_results`: Checker and per-iteration source data.

Migration `0004_evidence_acceptance.sql` also adds:

- `runs.cancellation_requested_at` for durable cancellation;
- unique `(run_id, seq)` on `run_events`;
- unique `run_id` on `acceptance_records`;
- unique `knowledge_candidate_id` on `feedback` for the one-decision MVP rule;
- indexes for latest run by task and acceptance by demand.

The conditional column additions and all of migration `0004` run in one SQLite transaction, so any failure rolls back schema and data cleanup together. Before adding uniqueness, legacy duplicate `run_events`, `feedback`, and `change_summaries` groups are reduced deterministically to their smallest `id` or `rowid` row.

The service computes `loop_contract_hash`, `reviewer_result_hash`, and manifest hashes from canonical JSON or exact file bytes using SHA-256. Confirmed contracts are immutable; a hash mismatch is a stale-binding failure, not a value to overwrite.

## File Projections

The following files become part of the audit chain:

```text
.ai-dev/
  evidence/
    <task-id>/
      <run-id>/
        evidence.md
        test-output.md
        browser-check.md
        reviewer.md
        manifest.json
  changes/
    <task-id>/
      <run-id>/
        change-summary.md
        file-changes.md
  acceptance/
    <demand-id>/
      <acceptance-id>.md
  knowledge/
    candidates/
      <candidate-id>.md
```

Task 14's existing `evidence.md`, `test-output.md`, and `browser-check.md` remain canonical. Task 15 adds `reviewer.md` and `manifest.json` to the same run directory rather than creating a second evidence layout.

`manifest.json` is machine-readable and contains artifact paths, content hashes, evidence ids, run id, task id, snapshot binding, contract binding, and generation timestamps. Acceptance records store the manifest hash so later file drift is visible.

`reviewer.md` is a deterministic projection of structured Checker output, not free-form model prose.

Acceptance Markdown contains:

- fixed acceptance policy identity and hash;
- explicit user decision and reason;
- project/demand/task/run ids;
- Source of Truth, task-context, and contract bindings;
- evidence manifest, change summary, and reviewer-result hashes;
- knowledge candidate id for accepted decisions;
- creation timestamp.

The files are audit projections. Runtime transitions are authorized by validated SQLite state plus verified file hashes, never by Markdown text alone.

Each knowledge candidate has its own immutable base projection. The first feedback appends a timestamped feedback section using file snapshot/restore semantics; SQLite owns its current status. Per-candidate files let write-intent recovery remove only an uncommitted projection without affecting earlier accepted knowledge.

## Frontend Information Architecture

The existing Codex-like shell remains. Task execution replaces the contract-review center pane after a run starts.

### Main execution workspace

The main pane contains:

1. A compact stage strip: `Planning`, `Execution`, `Verification`, `Review`, `Evidence`.
2. A run header with task title, attempt, current status, elapsed time, and cancellation control.
3. A chronological event timeline using persisted sequence numbers.
4. A change-summary thread that groups iteration summaries and the final summary.
5. A bottom acceptance bar shown only when the run is passed and evidence is complete.

The event timeline is the operational focus. It shows high-signal stage events by default and allows individual Maker/Checker event rows to expand. It does not attempt line-level diff review.

### Inspector

Add an `Evidence` tab to the existing inspector. It shows:

- binding integrity;
- verification command results;
- browser status;
- Checker criterion and evidence matrix;
- changed-file list;
- evidence artifacts with valid/missing/hash-mismatch state;
- acceptance record after a decision;
- knowledge candidate and feedback controls after acceptance.

Selecting an artifact opens its Markdown or JSON content within the inspector. No arbitrary filesystem browser is added.

### Acceptance interaction

When the run passes:

- if `system.acceptance@1` is not acknowledged for the project, show its fixed identity and an explicit one-time acknowledgement gate before decision controls;
- `Accept` is a primary action with a check icon;
- `Request changes` opens an inline reason composer;
- submission is disabled if evidence becomes stale or incomplete;
- the UI re-fetches the aggregate evidence chain before posting the decision;
- after success, controls are replaced by the immutable decision record.

`Request changes` never immediately starts Codex. The UI displays the recorded reason and a locked state awaiting the future Change Intake loop.

### Knowledge candidate

After acceptance, the Evidence inspector displays one compact candidate with source references and icon-only thumbs-up/thumbs-down controls with tooltips and accessible labels. After feedback, the choice is immutable in MVP and its resulting `trusted` or `rejected` state is shown.

### Reload and responsive behavior

- On demand selection or reload, fetch latest contracts, latest run, and aggregate evidence.
- If a run is active, reconnect the event stream from the last persisted sequence.
- Desktop preserves project navigation, main workspace, and inspector.
- Narrow screens place execution first and inspector content below it; persistent sidebars do not create squeezed columns.
- Fixed control dimensions prevent stage labels, status text, or loading states from shifting the layout.

## State Transitions

```text
Task
ready -> running -> verifying -> passed
verifying -> running (same-run Retry | Continue only)
passed -> change_requested

Run
queued -> preparing -> running -> verifying -> reviewing -> passed
reviewing -> running (same-run Retry | Continue only)
queued/preparing/running/verifying/reviewing -> cancelled | failed | blocked | policy_violation

Demand
planned -> executing -> awaiting_acceptance
awaiting_acceptance -> accepted | change_requested

Knowledge candidate
suggested -> trusted | rejected
```

The Retry/Continue back-edges are coordinator-owned persistence effects, not general shortcuts. They are valid only after the current iteration has completed review and its nonterminal disposition is written atomically. Every following iteration emits a new planning stage and repeats the full planning/guard/execution/verification/review sequence; prior authorization cannot be carried forward. Passed or terminal workflow records are never reopened by these edges.

The frontend never invents these states optimistically. It may show a submitting indicator, but authoritative status comes back from the backend.

## Error Handling and Recovery

### Start failures

- missing or unavailable Codex capability: return a typed conflict before creating a run;
- stale or unconfirmed contract: return the existing domain error;
- another active demand/run for the project: return `409` with the active ids;
- missing verification registry: block before runtime creation.

### Runtime failures

- Maker or Checker timeout/cancellation: persist terminal event and coordinator disposition;
- cancellation during deterministic verification terminates the active verification child process and records `cancelled`, not a verification failure;
- backend restart during mutation: existing interrupted-iteration recovery creates a blocking decision rather than replaying mutation;
- SSE disconnect: execution continues; reconnect reads from SQLite cursor;
- malformed Checker output: classify as Checker runtime failure, never approval;
- evidence file write failure: task cannot pass;
- stale source/contract hash during execution or acceptance: block and require user-visible resolution.

### Acceptance failures

- incomplete evidence or non-passed run: `409` with failed preconditions;
- missing change-request reason: `422`;
- conflicting existing decision: `409`;
- missing acceptance-policy acknowledgement: `409` with the exact required policy reference;
- file/DB transaction failure: no workflow status transition;
- duplicate identical request: return the existing immutable record.

## Security Boundaries

- Never read `.env` or credential files into Maker/Checker context.
- Both Codex roles use sanitized mirrors and allowlisted environment variable names only.
- Checker has no write-back path.
- SSE requires browser origin and workbench token.
- Evidence artifact reads use stored canonical paths and root containment checks.
- Logs and model output are redacted before persistence and streaming.
- Acceptance writes are limited to known `.ai-dev` directories.
- The Workbench continues to document that local verification commands are not OS-level sandboxed and are suitable only for trusted personal projects in MVP.

## Testing Strategy

### Backend unit tests

- strict Checker schema parsing and exact criterion/evidence coverage;
- packaged Acceptance policy hash and runtime-constant validation;
- Checker approval rejection when any required item is false or missing;
- acceptance precondition and transition matrix;
- immutable/idempotent acceptance decisions;
- one-feedback candidate transition rules;
- canonical artifact path and hash validation;
- event cursor ordering and terminal detection;
- startup orphan-file reconciliation and durable cancellation classification.

### Backend integration tests

- confirmed task starts in background and returns a run id before completion;
- scripted Maker repair cycle streams persisted events in order;
- second run for the same project is rejected;
- independent Checker receives no Maker-only context and cannot write project files;
- passed run exposes complete aggregate evidence;
- `Accept` writes matching SQLite and Markdown records plus a candidate;
- `Request changes` records a reason and changes demand/task state without starting a run;
- backend restart resumes UI-readable state from SQLite;
- backend restart resumes safe active runs and blocks interrupted mutating iterations;
- cancel during Maker, verification, and Checker phases records one durable terminal result;
- authenticated SSE rejects missing token or wrong origin.

### Frontend tests

- Run button remains disabled without confirmed execution authority;
- starting a task switches from contract review to execution workspace;
- SSE parser handles partial chunks, reconnect cursor, duplicate events, and terminal close;
- timeline renders stage and expandable Maker/Checker rows;
- Evidence inspector shows pass, missing, and hash-mismatch states;
- acceptance controls appear only for a complete passed run;
- an unacknowledged Acceptance policy shows the fixed policy gate and locks both decisions;
- change request requires a reason;
- accepted record replaces mutable controls;
- knowledge feedback is submitted once and becomes immutable;
- reload attaches to an active run and restores a completed acceptance view.

### Vertical-slice verification

Use a backend-only fixture task and a fake Codex executable for deterministic automated coverage. The manual proof may additionally use the installed Codex CLI when available, but automated tests must not require credentials, network access, or a real model call.

The slice is complete when one confirmed backend-only task can run through at least one Maker iteration, verification, independent Checker approval, passed state, explicit user acceptance, acceptance-file creation, knowledge-candidate creation, and `+1/-1` feedback, with the full chain recoverable from SQLite and `.ai-dev` files after reload.

## Planned Module Boundaries

Backend modules to create or extend:

```text
docs/contracts/
  ACCEPTANCE_LOOP_CONTRACT_V1.md
  ACCEPTANCE_LOOP_CONTRACT_V1.json
apps/workbench-api/src/
  agent/
    codex_reviewer.rs
  policies/
    acceptance.rs
  orchestration/
    runtime.rs
  services/
    evidence_service.rs
    acceptance_service.rs
    knowledge_service.rs
  routes/
    runs.rs
    evidence.rs
    acceptance.rs
    knowledge.rs
  ai_dev_fs/
    completion_evidence.rs
    acceptance.rs
    knowledge.rs
  domain/
    acceptance.rs
apps/workbench-api/migrations/
  0004_evidence_acceptance.sql
```

Frontend modules to create or extend:

```text
apps/workbench-web/src/
  features/
    runs/
      RunWorkspace.tsx
      RunStageStrip.tsx
      RunEventTimeline.tsx
      useRunEventStream.ts
    evidence/
      EvidenceInspector.tsx
      EvidenceArtifactViewer.tsx
      ChangeSummaryThread.tsx
    acceptance/
      AcceptanceBar.tsx
      AcceptancePolicyGate.tsx
      AcceptanceRecordView.tsx
    knowledge/
      KnowledgeCandidateCard.tsx
```

Existing `AppShell`, `InspectorPanel`, API client, coordinator, reviewer protocol, domain status types, router, and application state are extended only where required to connect these focused units.

## Follow-on Work

After this slice, the next design should cover real browser verification for UI tasks and `system.change-intake@1` so a recorded change request can be classified, re-frozen when necessary, rebound to a new contract, and returned to autonomous execution without weakening prior audit history.
