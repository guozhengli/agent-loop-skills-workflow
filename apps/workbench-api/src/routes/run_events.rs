use std::convert::Infallible;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::routing::get;
use axum::Router;
use serde::Deserialize;
use tokio::sync::mpsc;

use crate::app::AppState;
use crate::db::repositories::RunEventRepository;
use crate::domain::ids::RunId;
use crate::error::AppError;

pub fn router() -> Router<AppState> {
    Router::new().route("/api/runs/:run_id/events/stream", get(stream_run_events))
}

#[derive(Debug, Deserialize)]
struct StreamQuery {
    #[serde(default)]
    after_seq: i64,
}

async fn stream_run_events(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
    Query(query): Query<StreamQuery>,
    headers: HeaderMap,
) -> Result<Sse<impl futures_core::Stream<Item = Result<Event, Infallible>>>, AppError> {
    state.authorize_browser_command(&headers)?;
    let run_id = RunId::new(run_id);
    crate::routes::runs::load_summary(&state, &run_id)?;
    let (sender, receiver) = mpsc::channel(32);
    let stream_state = state.clone();
    tokio::spawn(async move {
        let events = RunEventRepository::new(stream_state.db.clone());
        let mut cursor = query.after_seq.max(0);
        loop {
            let batch = match events.list_after(&run_id, cursor, 200) {
                Ok(batch) => batch,
                Err(error) => {
                    let _ = sender.send(Ok(runtime_error_event(&error))).await;
                    return;
                }
            };
            let mut terminal = false;
            for record in batch {
                cursor = record.seq;
                terminal |= is_terminal_event(&record.event_type);
                let data =
                    serde_json::to_string(&record.payload).unwrap_or_else(|_| "{}".to_string());
                if sender
                    .send(Ok(Event::default()
                        .id(record.seq.to_string())
                        .event(record.event_type)
                        .data(data)))
                    .await
                    .is_err()
                {
                    return;
                }
            }
            let persisted_terminal = match run_is_terminal(&stream_state, &run_id) {
                Ok(terminal) => terminal,
                Err(error) => {
                    let _ = sender.send(Ok(runtime_error_event(&error))).await;
                    return;
                }
            };
            if terminal || persisted_terminal {
                let remaining = match events.list_after(&run_id, cursor, 200) {
                    Ok(remaining) => remaining,
                    Err(error) => {
                        let _ = sender.send(Ok(runtime_error_event(&error))).await;
                        return;
                    }
                };
                if remaining.is_empty() {
                    break;
                }
                continue;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    });
    Ok(Sse::new(MpscEventStream { receiver }).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(2))
            .text("heartbeat"),
    ))
}

struct MpscEventStream {
    receiver: mpsc::Receiver<Result<Event, Infallible>>,
}

impl futures_core::Stream for MpscEventStream {
    type Item = Result<Event, Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.receiver.poll_recv(context)
    }
}

fn run_is_terminal(state: &AppState, run_id: &RunId) -> Result<bool, AppError> {
    crate::routes::runs::load_summary(state, run_id).map(|summary| {
        matches!(
            summary.status.as_str(),
            "passed" | "failed" | "cancelled" | "blocked" | "policy_violation"
        )
    })
}

fn runtime_error_event(error: &dyn std::fmt::Display) -> Event {
    let data = serde_json::to_string(&serde_json::json!({
        "error": "run event stream storage failure",
        "detail": error.to_string(),
    }))
    .unwrap_or_else(|_| "{}".to_string());
    Event::default().event("runtime_error").data(data)
}

fn is_terminal_event(event_type: &str) -> bool {
    matches!(
        event_type,
        "run_passed" | "run_failed" | "run_blocked" | "run_cancelled"
    )
}
