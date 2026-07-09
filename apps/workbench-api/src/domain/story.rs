use serde::{Deserialize, Serialize};

use super::ids::{DemandId, StoryId};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoryStatus {
    Draft,
    Ready,
    InProgress,
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserStory {
    pub id: StoryId,
    pub demand_id: DemandId,
    pub title: String,
    pub body: String,
    pub status: StoryStatus,
}
