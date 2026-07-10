# Agentic Direction Review

Date: 2026-07-10
Status: Architecture direction accepted; runtime not yet implemented

## Conclusion

The project is developing in the correct direction for bounded agentic AI.

Its design now establishes the most important precondition for useful autonomy: the human defines outcomes, boundaries, evidence, and escalation rules before execution, while the execution agent is expected to make ordinary implementation decisions without repeatedly asking the user.

The current implementation is not yet an agentic runtime. It contains the local app shell, initial domain/schema foundations, contract gating, and Source of Truth initialization. It does not yet contain the durable multi-iteration coordinator, per-iteration guard, progress evaluation, independent review, recovery, or structured autonomous-decision records required by the accepted architecture.

## Direction Assessment

| Dimension | Direction | Current implementation | Assessment |
|---|---|---|---|
| Goal definition | Fixed Discovery policy produces explicit requirements and acceptance | Policy is documented but not enforced by backend | Correct direction, implementation pending |
| Decision authority | Task contract separates autonomous, approval-required, and forbidden decisions | Current `DecisionBoundary` is only a coarse placeholder | Must be expanded before execution |
| Context stability | Immutable Source of Truth snapshots and hashes bind tasks/runs | Current files are initialized but immutable snapshots are not implemented | Critical next foundation |
| Autonomous iteration | Agent observes, proposes, acts, verifies, repairs, and continues | No coordinator or iteration model exists | Not implemented |
| Guardrails | Task Guard validates contract, hashes, permissions, budgets, blockers | Current run creation only checks confirmed contract status | Substantially incomplete |
| Evidence-based completion | Verification and independent review control completion | Verification/reviewer runtime is not implemented | Not implemented |
| Human escalation | Only boundary crossings and unresolved decisions reach the user | Decision queue is designed but escalation packet is not implemented | Correct direction, implementation pending |
| Resumability | Every iteration is persisted and can resume after restart | Only initial run records exist | Not implemented |
| Change handling | New demand changes create replacement snapshots/contracts | Documented, no Change Intake engine yet | Later MVP work |
| UI support | Conversation, fixed domains, gates, Source, policy, board, evidence | Accepted HTML prototype demonstrates the direction | Suitable baseline |

## Why This Is Agentic Rather Than Scripted

The intended runtime does not prescribe every coding step in advance. It defines a decision space and lets the agent select the next implementation action based on current code, evidence, failures, and remaining budgets.

The Workbench should automatically approve actions already covered by the confirmed boundary. It should not ask the user which function name, component decomposition, test organization, routine repair, or implementation order to choose.

The runtime becomes agentic when the same confirmed task can execute several observe/propose/act/verify iterations, repair a routine failure, and converge on evidence without additional user prompts.

## What Would Pull It Away From the Agentic Direction

Avoid these implementation shortcuts:

- treating `AgentAdapter.run()` as the entire loop;
- using one large prompt and waiting for the agent to announce completion;
- requiring user approval for every proposed edit;
- encoding a fixed implementation script for every task;
- letting the maker agent decide its own success without deterministic verification;
- retrying the same prompt without observable progress detection;
- storing progress only in model context or terminal output;
- allowing free-form shell or filesystem authority because the contract contains natural-language permission;
- silently changing Source of Truth or contracts when implementation becomes difficult.

## Accepted Product Decisions

- Discovery is itself a governed loop under the fixed `system.demand-discovery@1` System Loop Contract.
- Task execution receives autonomy only through a separately confirmed task-specific Loop Contract.
- The Workbench, not the agent runtime, owns the outer loop and completion decision.
- The initial autonomy target is one task at a time with multiple autonomous repair iterations.
- The user is involved in definition, boundary confirmation, exceptions, change intake, and final acceptance.
- The user is not normally involved in routine implementation and repair decisions.
- The accepted UI baseline is `prototypes/demand-discovery-workbench.html`, governed by `docs/design/WORKBENCH_UI_DIRECTION.md`.

## Next Implementation Sequence

### 1. Repair the State and Persistence Foundation

Implement the revised state model before adding more routes or UI:

- replace `demands.active` with independent `is_current` and single-`executing` semantics;
- add System Loop Policy registry and project acknowledgement;
- add Discovery session, domain status, interaction, and confirmation records;
- implement immutable Source of Truth snapshot manifests and SHA-256 hashes;
- bind stories, tasks, contracts, and runs to snapshot id/hash;
- expand Task Loop Contract fields and machine validation.

Exit condition: invalid or stale state is rejected by tests and cannot be represented as executable.

### 2. Implement the Fixed Discovery Contract Engine

Implement `system.demand-discovery@1` from its machine-readable JSON policy:

- policy load, canonicalization, version, and hash;
- acknowledgement gate;
- normative session state machine;
- 11 required domains and no-progress limits;
- five user confirmation checkpoints;
- required demand and Source of Truth files;
- planning-only operation enforcement;
- snapshot freeze and delivery-plan generation.

Exit condition: a vague demand can complete Discovery only through the fixed policy, and negative tests prove required domains/checkpoints cannot be bypassed.

### 3. Implement the Agentic Coordinator with a Fake Adapter

Before invoking Codex CLI, prove the outer loop independently:

- structured agent proposal;
- Task Guard authorization;
- append-only iteration records;
- progress/no-progress evaluation;
- deterministic verification fixture;
- independent reviewer fixture;
- coordinator dispositions;
- structured human escalation;
- restart/resume behavior.

The fake adapter test scenario must automatically:

1. propose an in-boundary implementation;
2. execute an iteration;
3. fail verification;
4. diagnose and repair the failure without user input;
5. pass verification and review;
6. be marked passed by the coordinator;
7. separately demonstrate a forbidden action being rejected and escalated.

Exit condition: the Workbench proves bounded autonomous convergence without relying on Codex-specific behavior.

### 4. Connect Codex CLI Through the Adapter

After the coordinator protocol works:

- test Codex CLI availability and structured output capability;
- choose a one-call or planning-call-plus-execution-call adapter strategy;
- stream events into the current coordinator iteration;
- enforce process-group cancellation and output limits;
- collect changes and usage without trusting agent completion claims;
- run the coordinator integration scenario against Codex in a controlled fixture project.

Exit condition: Codex can complete the same bounded loop while the Workbench retains authority over permissions, retries, evidence, and completion.

### 5. Implement the Accepted UI Against Real State

Translate the accepted prototype into React only after the backend contract engine is stable:

- project/demand navigation;
- fixed domain Discovery workspace;
- Source/Gates/Policy inspector;
- confirmation records;
- selected versus executing demand state;
- Engineering Board;
- run console, evidence, and decision queue.

Exit condition: the UI cannot manufacture state or bypass backend gates; every displayed confirmation and execution state comes from persisted records.

## Immediate Next Task

The immediate next implementation task is **State and Persistence Foundation Migration**, starting with tests for:

1. multiple draft demands can coexist;
2. only one demand per project may be `executing`;
3. UI selection does not alter execution ownership;
4. Discovery session creation requires a matching policy acknowledgement;
5. frozen Source of Truth snapshots are immutable and hash-verifiable;
6. stale snapshot or task-context bindings reject Task Loop Contract confirmation and run creation.

Do not implement the Codex adapter before these tests and data invariants pass.
