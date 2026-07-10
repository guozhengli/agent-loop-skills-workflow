# Source of Truth Versioning

Date: 2026-07-10

## Purpose

Automated execution must consume immutable, identifiable context. A path to mutable Markdown is not sufficient to prove which requirements a run followed.

## Draft and Frozen Storage

Mutable discovery drafts:

```text
.ai-dev/demands/DEMAND-0001/source-of-truth-draft/
```

Immutable demand snapshots:

```text
.ai-dev/demands/DEMAND-0001/source-of-truth-snapshots/SOT-0001/
  manifest.json
  PROJECT_SOURCE_OF_TRUTH.md
  PRD.md
  ARCHITECTURE.md
  UI_SPEC.md
  TEST_PLAN.md
  ACCEPTANCE.md
  DECISION_BOUNDARY.md
```

Current project projection:

```text
.ai-dev/source-of-truth/
```

The current projection is convenient for agents and users, but it is not the identity of a snapshot. Runs must reference the immutable snapshot id and hash.

## Snapshot Manifest

Each snapshot manifest records:

- snapshot id;
- project id and demand id;
- parent snapshot id, if any;
- policy id, version, and hash used for discovery;
- ordered file list and SHA-256 hash for every file;
- combined content hash;
- creator session id;
- user confirmation id and timestamp;
- status: `frozen`, `current`, or `superseded`.

## Binding Rules

- every user story references one snapshot id;
- every internal task references one snapshot id;
- every Task Loop Contract references snapshot id, combined hash, and task-context hash;
- every run copies those bindings into its immutable run record;
- verification and reviewer records reference the run and snapshot;
- the backend rejects execution when current files do not match the contract binding;
- a Source of Truth change creates a new snapshot and supersedes affected unstarted contracts;
- an in-progress run pauses when a confirmed change invalidates its snapshot or contract.

## Project Facts and Demand Facts

`PROJECT_SOURCE_OF_TRUTH.md` is a cumulative projection of accepted project-wide facts. A demand snapshot includes the exact project facts visible when that demand was frozen.

After demand acceptance:

1. accepted stable facts may be promoted into the project-wide source;
2. demand-specific scope remains in the demand snapshot;
3. rejected or superseded facts stay in history and are not projected as current.

Promotion is explicit and auditable; accepting a task does not silently rewrite project-wide facts.

## Change Handling

Changes after freeze follow this sequence:

```text
create change request
-> classify current demand / backlog / unrelated
-> reopen discovery under the fixed Change Intake policy
-> update drafts
-> confirm replacement snapshot
-> recompute affected stories, tasks, and contracts
-> pause or supersede invalid execution records
```
