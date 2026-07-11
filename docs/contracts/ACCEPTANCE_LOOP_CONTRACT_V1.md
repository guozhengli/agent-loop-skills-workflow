# Acceptance Loop Contract v1

Date: 2026-07-11

## Contract Identity

```text
Policy id: system.acceptance
Version: 1.0.0
Product shorthand: system.acceptance@1
Loop type: acceptance
Authority: planning_read + planning_write
Project execution: forbidden
```

This is the normative human-readable contract for the fixed product-owned acceptance loop. The machine-enforced definition is `ACCEPTANCE_LOOP_CONTRACT_V1.json`. The workbench canonicalizes and hashes that JSON and binds acknowledgements to its exact policy id, version, and content hash.

## Goal

Present complete, current, independently checked acceptance evidence to the user and record exactly one explicit per-run decision: `accepted` or `change_requested`. The loop may organize evidence and record the decision, but it cannot perform implementation work or infer approval.

## Required Inputs

- the exact policy id, version, and content hash;
- the passed run and its authorized project;
- the current immutable acceptance-run bindings;
- the change summary for the passed run;
- the complete acceptance evidence manifest and referenced evidence;
- the reviewer result, including independent checker approval;
- any warnings, failures, missing evidence, or binding conflicts;
- the user's explicit decision for the current run.

## Required Presentation

Before requesting a decision, the loop must present:

- criterion status for every acceptance criterion;
- verification evidence supporting each status;
- the changed files in the passed run;
- reviewer findings, including independent checker results;
- unresolved limitations, warnings, failures, or missing evidence;
- the current immutable bindings and the two allowed decisions.

Required evidence must remain visible and must not be summarized in a way that hides a failure or omission.

## Allowed Operations

The loop may only read acceptance evidence, record policy acknowledgement, record the explicit acceptance decision, write the acceptance audit, create a knowledge candidate, and record knowledge feedback.

These operations are control-plane records. They do not grant permission to mutate product files or execute project commands.

## Forbidden Operations

The loop must not write a product file, execute a project command, start a task run, change Source of Truth, change a loop contract, read a secret, confirm on behalf of the user, or hide required evidence.

## Acknowledgement And Decision

A project acknowledgement authorizes use of this fixed workflow for the acknowledged packaged policy reference. It is not acceptance of any task run, evidence package, or product result.

Every acceptance run requires a separate explicit user decision after the required evidence is presented. Silence, prior acknowledgement, prior acceptance, automated checker output, or an agent inference cannot substitute for `accepted` or `change_requested`.

## Required Output

The loop must create one `acceptance_record` bound to the current project, run, policy reference, evidence manifest, independent checker result, explicit user decision, and audit context.

## Success Rules

The loop succeeds only when all of the following are true:

- the user made an explicit allowed decision;
- the current binding integrity check passed;
- the evidence manifest is complete;
- the independent checker approved;
- the acceptance record was written without hiding evidence or expanding authority.

An `accepted` decision is valid only when every success requirement passes. A `change_requested` decision is a valid recorded outcome but does not mark the product or run accepted.

## Stop Rules

Stop successfully when the explicit decision is recorded. Stop and request user action when a stale binding is detected, evidence is incomplete, or a conflicting prior decision exists. Stop after recording `change_requested`; later implementation or task execution belongs to another authorized loop.

## Violation Rules

Immediately block the attempted action and record a policy violation if the loop attempts to mutate a product file, execute a task, execute a project command, weaken a contract, infer user approval, or omit required evidence. The violation response must preserve the passed run and its evidence unchanged; it must not discard, rewrite, or rerun the passed work.
