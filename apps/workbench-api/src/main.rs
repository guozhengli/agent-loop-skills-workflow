use axum::http::HeaderValue;
use std::error::Error;
use std::io;
use tokio::net::TcpListener;
use uuid::Uuid;
use workbench_api::app::{build_router_with_state_and_static_web, AppState};
use workbench_api::config::WorkbenchConfig;
use workbench_api::db::Database;
use workbench_api::runtime::publish_startup_url;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "workbench_api=info,tower_http=info".into()),
        )
        .init();

    let config = WorkbenchConfig::from_environment()?;
    let listener = TcpListener::bind(config.bind_addr).await?;
    let write_token = Uuid::new_v4().simple().to_string();
    let web_origin = HeaderValue::from_str(&config.web_origin)?;
    let state = AppState::new_reconciled(
        Database::open(&config.database_path)?,
        write_token.clone(),
        web_origin,
    )?;
    tracing::info!(
        resumed_runs = state.recovery_report.resumed,
        blocked_runs = state.recovery_report.blocked,
        cancelled_runs = state.recovery_report.cancelled,
        evidence_integrity_issues = state.recovery_report.evidence_integrity_issues,
        pending_acceptance_intents = state.recovery_report.pending_acceptance_intents,
        acceptance_intent_integrity_issues =
            state.recovery_report.acceptance_intent_integrity_issues,
        acceptance_intents_completed = state.recovery_report.acceptance_intents_completed,
        acceptance_intents_failed = state.recovery_report.acceptance_intents_failed,
        acceptance_integrity_issues = state.recovery_report.acceptance_integrity_issues,
        change_intake_in_progress = state.recovery_report.change_intake_in_progress,
        change_intake_materializations_completed = state
            .recovery_report
            .change_intake_materializations_completed,
        change_intake_materializations_failed =
            state.recovery_report.change_intake_materializations_failed,
        change_intake_integrity_issues = state.recovery_report.change_intake_integrity_issues,
        orphan_processes_terminated = state.recovery_report.orphan_processes_terminated,
        orphan_processes_already_exited = state.recovery_report.orphan_processes_already_exited,
        recovery_errors = state.recovery_report.recovery_errors,
        "workbench startup reconciliation completed"
    );

    let startup_url = format!("{}#workbench_token={}", config.web_origin, write_token);
    publish_startup_url(
        config.startup_url_file.as_deref(),
        &startup_url,
        &mut io::stdout().lock(),
    )?;

    axum::serve(
        listener,
        build_router_with_state_and_static_web(state, config.static_web_dir),
    )
    .await?;

    Ok(())
}
