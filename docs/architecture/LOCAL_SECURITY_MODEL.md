# Local Security Model

Date: 2026-07-10

## Security Boundary

The workbench is local, but its API can modify files and launch processes. Loopback networking alone is not an authorization mechanism.

## API Rules

- bind to `127.0.0.1` by default;
- allow only configured Workbench Web origins, never permissive CORS in a runnable release;
- generate a local session token at startup and require it for state-changing requests;
- reject browser requests with an invalid origin or missing token;
- do not expose the API on a LAN interface without a separate explicit design and confirmation.

Startup token handoff:

- the backend prints a loopback Workbench URL containing a `workbench_token` fragment parameter, which browsers do not transmit in HTTP requests or referrer headers;
- the Web app captures that token before rendering, stores it in `sessionStorage`, and immediately removes it from the visible URL;
- the token is sent only on state-changing requests in the `X-Workbench-Token` header;
- the token is not stored in `localStorage`, SQLite, project files, logs, or Source of Truth artifacts;
- restarting the backend invalidates the previous token and requires opening the newly printed URL.

## Project Authorization

- canonicalize the authorized project root before storing it;
- canonicalize every requested path before access;
- reject paths outside the authorized root;
- treat symlinks that resolve outside the root as out of scope;
- grant `.ai-dev` planning writes separately from product-file execution writes;
- require an applicable System Loop Contract or Task Loop Contract for each operation class.

## Command Execution

- represent commands as structured executable, argv, cwd, timeout, and environment policy;
- do not construct arbitrary shell strings from model output;
- apply command allow/deny checks from the Task Loop Contract;
- start child processes in a controllable process group;
- cancel the complete process group and record the reason;
- cap runtime and captured output;
- record exit code and redacted output summaries.

Verification runner MVP boundary:

- verification commands must be exact, canonical entries in the user-confirmed Task Loop Contract registry;
- the runner invokes executable plus argv directly, clears inherited environment variables, and uses a temporary isolated `HOME` and `TMPDIR`;
- toolchain locations may be passed through from an explicit allowlist so installed local runtimes remain usable;
- the runner currently has no OS-enforced host filesystem allowlist or network sandbox, so contract verification is limited to trusted personal-local projects;
- do not describe this boundary as protection against malicious project scripts; stronger process isolation is required before the trust model expands.

## Secrets and Environment

- never read `.env`, keys, token files, credential stores, or certificates without explicit per-action confirmation;
- pass only an allowlisted subset of environment variables to agents and verification commands;
- redact likely secrets from persisted logs and UI events;
- never include secret values in task context, evidence, or change summaries.

Codex CLI MVP boundary:

- task planning and execution run against a Workbench-created sanitized project mirror that omits known project secret paths;
- model-generated commands inherit no ambient environment variables, while the parent Codex process receives only the minimum allowlist needed for authentication and transport;
- the current non-interactive CLI sandbox is verified for read-only/workspace-write behavior and network denial, but it does not expose a verified host-wide read allowlist through `codex exec`;
- therefore the Codex CLI MVP is intended only for the confirmed personal-local trust model and must not claim complete isolation from unrelated host files;
- stronger host-secret isolation requires a separately verified permission-profile/app-server or external sandbox design before expanding the threat model, enabling explicit secret access, or shipping a runnable release beyond personal local use.

## Git and User Changes

- record git status and a file baseline before project execution;
- never discard user changes with reset, checkout, clean, or overwrite operations;
- prevent task agents from modifying `.git`, frozen Source of Truth snapshots, confirmed contracts, and historical evidence;
- when a target project is dirty, identify existing changes and ensure the task change summary distinguishes them from agent changes;
- non-git projects use a conservative filesystem manifest and hash baseline.

## Discovery-Specific Boundary

Demand Discovery runs in planning authority only. It may inspect non-sensitive project context and write demand drafts under `.ai-dev`; it cannot modify product files or execute project commands.

Where an AI adapter is used for discovery, it should operate in a workbench-controlled planning workspace. The backend mediates draft writes instead of granting the adapter direct project write access.
