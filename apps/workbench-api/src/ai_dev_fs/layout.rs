use std::path::{Path, PathBuf};

pub const SOURCE_OF_TRUTH_FILES: [&str; 7] = [
    "PROJECT_SOURCE_OF_TRUTH.md",
    "PRD.md",
    "ARCHITECTURE.md",
    "UI_SPEC.md",
    "TEST_PLAN.md",
    "ACCEPTANCE.md",
    "DECISION_BOUNDARY.md",
];

pub const DEMAND_DISCOVERY_FILES: [&str; 6] = [
    "policy-reference.md",
    "demand.md",
    "discovery.md",
    "assumptions.md",
    "decisions.md",
    "readiness.md",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiDevLayout {
    project_root: PathBuf,
}

impl AiDevLayout {
    pub fn new(project_root: &Path) -> Self {
        Self {
            project_root: project_root.to_path_buf(),
        }
    }

    pub fn ai_dev_dir(&self) -> PathBuf {
        self.project_root.join(".ai-dev")
    }

    pub fn source_of_truth_dir(&self) -> PathBuf {
        self.ai_dev_dir().join("source-of-truth")
    }

    pub fn source_of_truth_files(&self) -> Vec<PathBuf> {
        SOURCE_OF_TRUTH_FILES
            .iter()
            .map(|file_name| self.source_of_truth_dir().join(file_name))
            .collect()
    }

    pub fn demand_dir(&self, demand_id: &str) -> PathBuf {
        self.ai_dev_dir().join("demands").join(demand_id)
    }

    pub fn demand_source_of_truth_draft_dir(&self, demand_id: &str) -> PathBuf {
        self.demand_dir(demand_id).join("source-of-truth-draft")
    }

    pub fn change_discovery_dir(&self, demand_id: &str, session_id: &str) -> PathBuf {
        self.demand_dir(demand_id)
            .join("discovery-sessions")
            .join(session_id)
    }

    pub fn change_discovery_source_of_truth_draft_dir(
        &self,
        demand_id: &str,
        session_id: &str,
    ) -> PathBuf {
        self.change_discovery_dir(demand_id, session_id)
            .join("source-of-truth-draft")
    }

    pub fn demand_discovery_files(&self, demand_id: &str) -> Vec<PathBuf> {
        DEMAND_DISCOVERY_FILES
            .iter()
            .map(|file_name| self.demand_dir(demand_id).join(file_name))
            .collect()
    }

    pub fn demand_snapshot_dir(&self, demand_id: &str, snapshot_id: &str) -> PathBuf {
        self.demand_dir(demand_id)
            .join("source-of-truth-snapshots")
            .join(snapshot_id)
    }

    pub fn change_intake_dir(&self, demand_id: &str, intake_id: &str) -> PathBuf {
        self.ai_dev_dir()
            .join("change-intake")
            .join(demand_id)
            .join(intake_id)
    }

    pub fn change_intake_draft_path(&self, demand_id: &str, intake_id: &str) -> PathBuf {
        self.change_intake_dir(demand_id, intake_id)
            .join("draft.md")
    }

    pub fn change_intake_record_path(&self, demand_id: &str, intake_id: &str) -> PathBuf {
        self.change_intake_dir(demand_id, intake_id)
            .join("record.md")
    }
}
