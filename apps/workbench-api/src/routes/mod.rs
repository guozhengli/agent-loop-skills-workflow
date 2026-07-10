use axum::Router;

use crate::app::AppState;

pub mod demands;
pub mod discovery;
pub mod health;
pub mod policies;
pub mod projects;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(health::router())
        .merge(policies::router())
        .merge(projects::router())
        .merge(demands::router())
        .merge(discovery::router())
}
