# ADR-001: Codex-First MVP Execution Strategy

Date: 2026-07-10
Status: Accepted

## Context

The Workbench needs a real coding agent for the first vertical slice. Building a model API runtime, code search, patch tools, shell/browser tools, context management, repair loop, and coding-specific safety harness would duplicate capabilities already available in mature coding agents.

The product's differentiating responsibility is the outer loop: requirements discovery, Source of Truth, contracts, permissions, state, evidence, retries, stopping, and human escalation.

## Decision

- Use Codex CLI as the first real Coding Agent through `AgentAdapter`.
- Keep the Workbench `LoopCoordinator` as the owner of the durable outer loop and completion decision.
- Use a minimal Fake Adapter only to test coordinator state transitions and guard behavior.
- Add Claude Code after the Codex vertical slice proves the adapter boundary.
- Defer a custom coding-agent harness, raw model API runtime, and local-model runtime.

## Consequences

Positive:

- the MVP reuses production-grade code understanding, editing, command execution, and routine repair behavior;
- implementation effort remains focused on loop governance and evidence;
- the adapter boundary can later be tested with another coding agent.

Constraints:

- Codex output and cancellation capabilities must be measured rather than assumed;
- the Workbench must not treat Codex's completion claim as authoritative;
- contracts, Task Guard, verification, review, budgets, and escalation remain runtime-owned;
- Codex-specific behavior must not leak into domain models or contract definitions.

## Implementation Order

1. State, policy acknowledgement, immutable snapshot, and contract-binding invariants.
2. Fixed Demand Discovery Contract Engine.
3. Minimal LoopCoordinator proof with Fake Adapter.
4. Codex CLI adapter and the first real task loop.
5. Claude Code adapter after the Codex slice is accepted.
