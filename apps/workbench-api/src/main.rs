use std::error::Error;
use tokio::net::TcpListener;
use workbench_api::app::build_router;
use workbench_api::config::WorkbenchConfig;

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

    axum::serve(listener, build_router()).await?;

    Ok(())
}
