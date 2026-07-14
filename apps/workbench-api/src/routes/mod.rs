use axum::Router;

use crate::app::AppState;

pub mod change_intake;
pub mod contracts;
pub mod demands;
pub mod discovery;
pub mod evidence;
pub mod health;
pub mod knowledge;
pub mod policies;
pub mod projects;
pub mod run_events;
pub mod runs;
pub mod source_of_truth;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(acceptance::router())
        .merge(change_intake::router())
        .merge(health::router())
        .merge(knowledge::router())
        .merge(policies::router())
        .merge(projects::router())
        .merge(evidence::router())
        .merge(run_events::router())
        .merge(runs::router())
        .merge(demands::router())
        .merge(discovery::router())
        .merge(source_of_truth::router())
        .merge(contracts::router())
}
pub mod acceptance;
