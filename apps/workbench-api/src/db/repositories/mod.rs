use rusqlite::Row;

pub use demands::DemandRepository;
pub use loop_contracts::LoopContractRepository;
pub use projects::ProjectRepository;
pub use runs::RunRepository;
pub use stories::UserStoryRepository;
pub use tasks::InternalTaskRepository;

mod demands;
mod loop_contracts;
mod projects;
mod runs;
mod stories;
mod tasks;

fn text(row: &Row<'_>, name: &str) -> rusqlite::Result<String> {
    row.get(name)
}
