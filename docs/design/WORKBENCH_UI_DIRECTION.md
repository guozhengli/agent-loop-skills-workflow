# Workbench UI Direction

Date: 2026-07-10
Status: Accepted baseline

## Decision

Use `prototypes/demand-discovery-workbench.html` as the accepted baseline for the MVP Workbench UI direction.

The prototype is a product and interaction reference, not a pixel-final specification. Future implementation may refine spacing, typography, icons, and component details, but should preserve its information architecture and contract-centered interaction model unless a later explicit design decision supersedes this record.

## Product Character

The Workbench should feel closer to the Codex app than to a traditional administration dashboard:

- quiet, dense, and engineering-oriented;
- conversation and decision making remain central;
- workflow state is always visible without overwhelming the conversation;
- evidence, contracts, and boundaries are first-class UI objects;
- no marketing-style hero, decorative dashboard cards, or ornamental data visualization;
- user attention is reserved for unresolved decisions and required confirmations.

## Desktop Layout

The accepted desktop structure has three primary regions:

```text
Project and demand navigation
-> Active loop workspace
-> Source / confirmations / policy inspector
```

The Discovery workspace adds a fixed domain rail between project navigation and the active conversation. It shows all required policy domains, their current state, and the selected discussion context.

The main workspace contains:

- loop stage and confirmation progress;
- the current focused question;
- AI recommendation and alternatives where useful;
- user response composer;
- clear indication of the current authority level.

The inspector contains:

- readiness gates;
- Source of Truth drafts and previews;
- confirmation checkpoints;
- fixed policy identity and boundaries;
- execution lock state.

## Mobile Layout

On narrow screens:

- hide the persistent project sidebar;
- make policy domains horizontally scrollable;
- keep the conversation and response composer first;
- place Source, Gates, and Policy inspector content after the conversation;
- preserve the execution lock and confirmation state;
- do not compress the three-column desktop layout into unreadable columns.

## Contract-Centered Interaction Rules

- The UI must show the exact System Loop Contract id and version governing Discovery.
- Fixed required domains cannot be removed or silently skipped in the UI.
- Domain states are `confirmed`, `not applicable with reason`, `blocked`, or unresolved.
- Readiness percentages are navigational only; blocked hard gates remain visibly blocking.
- Scope, design, Source freeze, delivery plan, and Task Contract confirmations are separate explicit actions.
- The AI cannot render a user checkpoint as confirmed without a stored user confirmation record.
- Project execution controls remain disabled while authority is planning-only.
- Selected demand and executing demand are shown separately.
- The decision queue contains exceptions and boundary crossings, not routine implementation choices.

## Engineering Board Direction

After Discovery, the Workbench switches from domain-oriented clarification to story/task execution while retaining the same shell.

The Engineering Board should show:

- user stories and internal tasks;
- dependency and contract state;
- compact progress strips for planning, execution, verification, review, and evidence;
- current run and agent state;
- warnings, failures, and blocking decisions;
- Change Summary and Evidence access;
- an explicit lock when the delivery plan or Task Loop Contract is not confirmed.

The board is an execution control surface, not a project-management product. MVP should avoid unrelated scheduling, team assignment, sprint, velocity, and reporting features.

## Visual State Language

```text
green: confirmed or passed
flashing green: actively running
amber: in review, warning, or user attention required
red: failed, blocked, or policy violation
gray: not started, unavailable, or unresolved
```

Color must never be the only signal. Every state also needs text, an icon, or both.

## Prototype Verification

The accepted prototype was verified in desktop and mobile Chrome viewports for:

- fixed domain navigation;
- policy modal;
- option selection and readiness update;
- Source file selection;
- Source/Gates/Policy inspector tabs;
- Engineering Board transition;
- no horizontal overflow at 1440px or 390px;
- no page or console errors during the tested interactions.

## Deferred Design Decisions

- final icon set and typography;
- final Markdown editing experience;
- Source of Truth diff visualization;
- detailed run log filtering;
- final screenshot/evidence viewer;
- accessibility audit and keyboard-navigation completion;
- design of Change Intake and Acceptance loop screens.
