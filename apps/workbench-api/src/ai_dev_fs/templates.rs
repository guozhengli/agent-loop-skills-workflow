#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkdownTemplate {
    pub file_name: &'static str,
    pub contents: &'static str,
}

pub fn source_of_truth_templates() -> Vec<MarkdownTemplate> {
    vec![
        MarkdownTemplate {
            file_name: "PROJECT_SOURCE_OF_TRUTH.md",
            contents: "# Project Source of Truth\n\nNo confirmed Loop Contract means no automated task execution.\n\n## Stable Project Facts\n\nTBD\n\n## Existing Constraints\n\nTBD\n\n## Glossary\n\nTBD\n\n## Demand Relationship\n\nTBD\n",
        },
        MarkdownTemplate {
            file_name: "PRD.md",
            contents: "# PRD\n\nNo confirmed Loop Contract means no automated task execution.\n\n## Problem\n\nTBD\n\n## Users\n\nTBD\n\n## Use Cases\n\nTBD\n\n## Scope\n\nTBD\n\n## Non-Goals\n\nTBD\n\n## Functional Requirements\n\nTBD\n\n## States\n\nTBD\n\n## Edge Cases\n\nTBD\n\n## Acceptance Outcomes\n\nTBD\n",
        },
        MarkdownTemplate {
            file_name: "ARCHITECTURE.md",
            contents: "# Architecture\n\nNo confirmed Loop Contract means no automated task execution.\n\n## System Shape\n\nTBD\n\n## Module Boundaries\n\nTBD\n\n## Data Ownership\n\nTBD\n\n## APIs\n\nTBD\n\n## Integrations\n\nTBD\n\n## Persistence\n\nTBD\n\n## Permissions\n\nTBD\n\n## Failure Handling\n\nTBD\n\n## Deferred Architecture\n\nTBD\n",
        },
        MarkdownTemplate {
            file_name: "UI_SPEC.md",
            contents: "# UI Spec\n\nNo confirmed Loop Contract means no automated task execution.\n\n## Information Architecture\n\nTBD\n\n## Screens\n\nTBD\n\n## Components\n\nTBD\n\n## Interaction States\n\nTBD\n\n## Empty State\n\nTBD\n\n## Loading State\n\nTBD\n\n## Error State\n\nTBD\n\n## Responsive Behavior\n\nTBD\n\n## Accessibility\n\nTBD\n",
        },
        MarkdownTemplate {
            file_name: "TEST_PLAN.md",
            contents: "# Test Plan\n\nNo confirmed Loop Contract means no automated task execution.\n\n## Requirement Mapping\n\nTBD\n\n## Unit\n\nTBD\n\n## Integration\n\nTBD\n\n## End-to-End\n\nTBD\n\n## Browser Verification\n\nTBD\n\n## Console Verification\n\nTBD\n\n## Evidence\n\nTBD\n\n## Verification Commands\n\nTBD\n",
        },
        MarkdownTemplate {
            file_name: "ACCEPTANCE.md",
            contents: "# Acceptance\n\nNo confirmed Loop Contract means no automated task execution.\n\n## Criteria\n\nTBD\n\n## Evidence Required\n\nTBD\n\n## Warning Policy\n\nTBD\n\n## Final Human Gate\n\nTBD\n",
        },
        MarkdownTemplate {
            file_name: "DECISION_BOUNDARY.md",
            contents: "# Decision Boundary\n\nNo confirmed Loop Contract means no automated task execution.\n\n## Autonomous Decisions\n\nTBD\n\n## User Decisions\n\nTBD\n\n## Forbidden Actions\n\nTBD\n\n## Per-Action Confirmations\n\nTBD\n\n## Retry and Timeout Defaults\n\nTBD\n\n## Escalation\n\nTBD\n\n## New Ideas During Execution\n\nTBD\n",
        },
    ]
}
