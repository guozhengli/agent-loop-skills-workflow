# Agentic Execution Model

Date: 2026-07-10

## Purpose

The Workbench is intended to support bounded agentic software development, not a scripted sequence of prompts and not unrestricted autonomous coding.

The target behavior is:

```text
the human defines outcomes, boundaries, evidence, and escalation rules
-> the agent decides ordinary implementation details and next actions
-> the workbench independently governs authority, progress, verification, and stopping
```

The agent is the decision maker inside the contract. The Workbench is the governor of the loop.

## MVP Autonomy Level

The MVP targets **bounded task autonomy**:

- the agent may decompose the confirmed task into iteration-sized steps;
- choose implementation details covered by the Decision Boundary;
- inspect relevant non-sensitive project context;
- edit files within the allowed scope;
- run allowed verification commands;
- diagnose and repair routine failures;
- reorder internal implementation steps when dependencies are respected;
- continue without asking the user while measurable progress remains and budgets permit.

The MVP does not target unrestricted project autonomy. The agent may not redefine product scope, architecture boundaries, security posture, permissions, acceptance criteria, or deployment behavior.

## Separation of Responsibilities

### LoopCoordinator

The backend `LoopCoordinator` owns the durable outer loop:

- load current task, snapshot, contract, run, budgets, and evidence;
- assemble a fresh iteration context;
- request an agent proposal;
- validate proposed action classes against the contract;
- authorize or reject execution without human involvement when the decision is already inside the boundary;
- run the approved iteration through `AgentAdapter`;
- invoke verification and independent review;
- measure progress and update budgets;
- decide continue, retry, pass, pause, fail, or escalate;
- persist all state before the next iteration.

The coordinator is deterministic application logic. It does not use model confidence as permission.

### AgentAdapter

`AgentAdapter` translates the coordinator protocol to a specific agent runtime such as Codex CLI. It owns:

- availability and capability discovery;
- planning and execution command invocation;
- event streaming;
- cancellation;
- structured result parsing;
- runtime usage and exit metadata.

It does not own contract confirmation, success declaration, retry policy, or human escalation.

### Task Guard

`TaskGuard` validates before every planning or execution iteration:

- confirmed contract and non-superseded status;
- matching Source of Truth snapshot id and hash;
- matching task-context hash;
- authorized project root and workspace baseline;
- remaining retry, time, output, and turn budgets;
- allowed file, command, network, dependency, and secret policies;
- absence of unresolved blocking decisions;
- current demand still owns the project's execution slot.

### Verification Runner

The Verification Runner executes deterministic evidence checks defined by the confirmed contract. The coordinator supplies only exact Task Guard-authorized registry entries; the runner does not infer commands from maker-agent prose. Agent statements such as "tests pass" are never evidence by themselves. Frontend changes remain incomplete while browser verification is pending.

### Change Reviewer

The Change Reviewer receives a fresh checker context containing the frozen snapshot, contract, task, file changes, and verification evidence. It evaluates requirement compliance and boundary adherence independently from the maker context.

## Iteration Protocol

Each autonomous task iteration follows this protocol:

```text
1. Observe
   load immutable requirements, current code state, prior evidence, failures, and budgets

2. Propose
   agent returns a structured next-step proposal with rationale and intended action classes

3. Guard
   Workbench checks the proposal against contract, permissions, hashes, and budgets

4. Act
   AgentAdapter executes only the authorized iteration

5. Inspect
   collect file changes, command results, runtime events, and workspace state

6. Verify
   run contract-defined tests and browser checks

7. Review
   independent checker compares changes and evidence with Source of Truth

8. Decide
   coordinator selects continue, retry, pass, pause, fail, or escalate

9. Persist
   append iteration, decision, evidence, and progress records before continuing
```

An iteration must be recoverable after backend restart. No critical state may exist only in model context or process memory.

## Structured Agent Proposal

Before mutation, the adapter should obtain a structured proposal containing:

```text
iteration goal
current understanding
planned steps
expected files/modules
requested action classes
verification intent
known uncertainty
contract clauses relied upon
```

The proposal is not a user approval request. The Task Guard automatically authorizes it when every requested action is inside the confirmed boundary.

If the first Codex CLI integration cannot reliably separate planning and execution in one process, MVP should use two adapter calls:

1. read-only planning call producing the structured proposal;
2. execution call receiving the guard-approved proposal.

This cost is acceptable for the first vertical slice because it makes autonomy auditable and prevents the runtime from treating a free-form agent process as the control loop.

## Decision Classes

Every material decision belongs to one class:

| Class | Behavior |
|---|---|
| `autonomous` | Agent decides and records rationale; loop continues automatically |
| `delegated` | User explicitly delegated this category; agent decides and records the delegation source |
| `approval_required` | Create a blocking decision and pause for the user |
| `forbidden` | Reject the action and record a policy violation |

Examples of autonomous decisions:

- internal function and module names;
- component decomposition within approved architecture;
- test organization;
- routine bug repair;
- choosing among already-approved libraries or local patterns;
- implementation order inside one task.

Examples requiring approval:

- changing a public product behavior or acceptance criterion;
- changing architecture or persistent schema outside the contract;
- adding a new external service or dependency class;
- reading secrets or expanding filesystem/network authority;
- destructive recovery;
- changing the frozen Source of Truth or Task Loop Contract.

## Progress and No-Progress Detection

The coordinator must measure progress using observable deltas, not agent prose.

Progress signals include:

- changed authorized file hashes;
- newly passing verification criteria;
- reduced failing test set;
- resolved reviewer findings;
- newly produced required evidence;
- task state advancing through the normative state machine.

No-progress signals include:

- repeated same-class failure with no relevant state delta;
- identical proposal repeated after failure;
- repeated edits reverted by the same verification failure;
- verification and reviewer state unchanged across the contract threshold;
- iteration exits without an authorized change or new evidence.

No-progress thresholds come from the Task Loop Contract. Reaching a threshold pauses the task and creates a decision containing attempts, evidence, hypotheses tried, and the smallest unresolved question.

## Completion Rule

A task passes only when all are true:

- every task acceptance criterion is satisfied;
- required deterministic verification passes;
- required browser evidence exists when applicable;
- the independent reviewer reports no blocking finding;
- no contract violation remains unresolved;
- required change summary and evidence records exist;
- the final snapshot and task-context bindings still match;
- the coordinator, not the maker agent, transitions the task to `passed`.

The agent can recommend completion but cannot mark itself complete.

## Retry and Recovery

- retry creates a new immutable iteration/attempt record;
- routine failures inside the contract retry automatically while budgets remain;
- restart resumes from the latest persisted coordinator decision;
- cancelled or orphaned child processes are detected and reconciled;
- user changes are never discarded as a recovery mechanism;
- stale or superseded context pauses execution instead of attempting automatic migration;
- a new user decision creates a new context/contract version before execution resumes.

## Human Escalation Packet

When user input is required, the decision queue must contain:

- why the issue is outside the autonomous boundary;
- exact affected requirement, contract clause, or permission;
- evidence and attempts already made;
- two or three concrete options with consequences;
- the agent's recommendation;
- what will resume after the user decides.

The user should not receive raw implementation uncertainty when the agent can decide inside the contract.

## Required Runtime Records

The data model should include append-only records for:

- task run;
- autonomous iteration;
- agent proposal;
- guard decision;
- material agent decision and rationale;
- action and file-change summary;
- verification result;
- reviewer result;
- progress/no-progress evaluation;
- coordinator disposition;
- human escalation and resolution.

These records make the loop resumable, reviewable, and suitable for future knowledge extraction.

## MVP Success Test

The runtime proves bounded agentic behavior when one confirmed task can:

1. produce and execute multiple implementation iterations without routine user prompts;
2. repair at least one injected or naturally occurring verification failure inside its boundary;
3. stop automatically only after independent evidence passes;
4. pause with a structured decision when a required action is outside its boundary;
5. resume after that decision without losing context or repeating completed work.
