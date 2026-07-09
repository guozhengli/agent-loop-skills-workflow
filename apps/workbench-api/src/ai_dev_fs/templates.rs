#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkdownTemplate {
    pub file_name: &'static str,
    pub contents: &'static str,
}

pub fn source_of_truth_templates() -> Vec<MarkdownTemplate> {
    vec![
        MarkdownTemplate {
            file_name: "PROJECT_SOURCE_OF_TRUTH.md",
            contents: project_source_of_truth(),
        },
        MarkdownTemplate {
            file_name: "PRD.md",
            contents: prd(),
        },
        MarkdownTemplate {
            file_name: "ARCHITECTURE.md",
            contents: architecture(),
        },
        MarkdownTemplate {
            file_name: "UI_SPEC.md",
            contents: ui_spec(),
        },
        MarkdownTemplate {
            file_name: "TEST_PLAN.md",
            contents: test_plan(),
        },
        MarkdownTemplate {
            file_name: "ACCEPTANCE.md",
            contents: acceptance(),
        },
    ]
}

fn gate() -> &'static str {
    "No confirmed Loop Contract means no automated task execution."
}

fn project_source_of_truth() -> &'static str {
    "# Project Source of Truth\n\nNo confirmed Loop Contract means no automated task execution.\n\n## Project\n\nTBD\n\n## Current Active Demand\n\nNone.\n"
}

fn prd() -> &'static str {
    "# PRD\n\nNo confirmed Loop Contract means no automated task execution.\n\n## Problem\n\nTBD\n\n## Users\n\nTBD\n\n## Non-Goals\n\nTBD\n"
}

fn architecture() -> &'static str {
    "# Architecture\n\nNo confirmed Loop Contract means no automated task execution.\n\n## System Shape\n\nTBD\n\n## Boundaries\n\nTBD\n"
}

fn ui_spec() -> &'static str {
    "# UI Spec\n\nNo confirmed Loop Contract means no automated task execution.\n\n## Screens\n\nTBD\n\n## Interaction States\n\nTBD\n"
}

fn test_plan() -> &'static str {
    "# Test Plan\n\nNo confirmed Loop Contract means no automated task execution.\n\n## Unit\n\nTBD\n\n## Integration\n\nTBD\n\n## Browser Verification\n\nTBD\n"
}

fn acceptance() -> &'static str {
    "# Acceptance\n\nNo confirmed Loop Contract means no automated task execution.\n\n## Criteria\n\nTBD\n\n## Evidence Required\n\nTBD\n"
}

#[allow(dead_code)]
fn _keep_gate_text_obvious() -> &'static str {
    gate()
}
