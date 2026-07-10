use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserVerificationStatus {
    NotApplicable,
    Pending,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserVerificationResult {
    pub status: BrowserVerificationStatus,
    pub required: bool,
    pub summary: String,
}

#[derive(Debug, Clone, Default)]
pub struct BrowserVerificationPlaceholder;

impl BrowserVerificationPlaceholder {
    pub fn verify(&self, changed_files: &[String]) -> BrowserVerificationResult {
        let required = changed_files.iter().any(|path| ui_path(path));
        if required {
            BrowserVerificationResult {
                status: BrowserVerificationStatus::Pending,
                required: true,
                summary: "Browser verification is required for UI changes but is not configured"
                    .to_string(),
            }
        } else {
            BrowserVerificationResult {
                status: BrowserVerificationStatus::NotApplicable,
                required: false,
                summary: "Browser verification is not applicable to this backend-only change"
                    .to_string(),
            }
        }
    }
}

fn ui_path(path: &str) -> bool {
    let normalized = path.replace('\\', "/").to_ascii_lowercase();
    normalized.split('/').any(|component| {
        matches!(component, "web" | "frontend" | "client")
            || component.ends_with("-web")
            || component.starts_with("web-")
    }) || matches!(
        normalized.rsplit('.').next(),
        Some("css" | "html" | "jsx" | "tsx" | "vue" | "svelte")
    )
}
