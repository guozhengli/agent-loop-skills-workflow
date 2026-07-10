use axum::http::HeaderValue;
use std::error::Error;
use tokio::net::TcpListener;
use uuid::Uuid;
use workbench_api::app::{build_router_with_state, AppState};
use workbench_api::config::WorkbenchConfig;
use workbench_api::db::Database;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "workbench_api=info,tower_http=info".into()),
        )
        .init();

    let config = WorkbenchConfig::default();
    let listener = TcpListener::bind(config.bind_addr).await?;
    let write_token = Uuid::new_v4().simple().to_string();
    let web_origin = HeaderValue::from_str(&config.web_origin)?;
    let state = AppState::new(
        Database::open(&config.database_path)?,
        write_token.clone(),
        web_origin,
    )?;

    println!(
        "Workbench URL: {}#workbench_token={}",
        config.web_origin, write_token
    );

    axum::serve(listener, build_router_with_state(state)).await?;

    Ok(())
}
