use rusqlite::params;

use crate::db::{Database, DbError};
use crate::domain::ids::{DemandId, StoryId};
use crate::domain::story::{StoryStatus, UserStory};

#[derive(Clone)]
pub struct UserStoryRepository {
    db: Database,
}

impl UserStoryRepository {
    pub fn new(db: Database) -> Self {
        Self { db }
    }

    pub fn create(
        &self,
        demand_id: &DemandId,
        title: &str,
        body: &str,
    ) -> Result<UserStory, DbError> {
        let story = UserStory {
            id: StoryId::generate(),
            demand_id: demand_id.clone(),
            title: title.to_string(),
            body: body.to_string(),
            status: StoryStatus::Draft,
        };

        self.db.with_connection(|connection| {
            connection.execute(
                "INSERT INTO user_stories (id, demand_id, title, body, status)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    story.id.as_str(),
                    story.demand_id.as_str(),
                    story.title,
                    story.body,
                    "draft"
                ],
            )?;
            Ok(())
        })?;

        Ok(story)
    }
}
