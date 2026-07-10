use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessUsage {
    pub exit_code: Option<i32>,
    pub output_bytes: i64,
    pub agent_turns: i64,
}
