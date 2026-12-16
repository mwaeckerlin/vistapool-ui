//! Publishes completed reads of the pool controller and its configured control sources.

use crate::app::{AppState, current_body, session_peek};
use crate::error::ApiError;
use axum::extract::{State, WebSocketUpgrade, ws::WebSocket};
use axum::http::{HeaderMap, Uri};
use axum::response::Response;
use serde_json::json;
use std::sync::Arc;

const PROTOCOL: &str = "vistapool-live";

#[derive(Clone, Copy, Default)]
pub(crate) struct Revisions {
    current: u64,
    sources: u64,
}

/// Separate counters preserve both notifications when the watch channel coalesces updates.
pub(crate) fn publish(state: &AppState, current: bool, sources: bool) {
    state.live.send_modify(|revisions| {
        if current { revisions.current = revisions.current.wrapping_add(1); }
        if sources { revisions.sources = revisions.sources.wrapping_add(1); }
    });
}

pub(crate) async fn connect(State(state): State<Arc<AppState>>, uri: Uri, headers: HeaderMap, upgrade: WebSocketUpgrade) -> Result<Response, ApiError> {
    if !live_server::same_origin(&uri, &headers, state.settings.public_url.as_deref()) { return Err(ApiError::csrf()); }
    let active = session_peek(&state, &headers)?;
    if !live_server::csrf_protocol(&headers, PROTOCOL, &active.csrf) { return Err(ApiError::csrf()); }
    Ok(live_server::configure_upgrade(upgrade, PROTOCOL)
        .on_upgrade(move |socket| updates(socket, state, active.id)))
}

async fn updates(socket: WebSocket, state: Arc<AppState>, session: String) {
    let valid = || state.sessions.peek(&session).is_ok();
    let mut previous: Option<Revisions> = None;
    live_server::serve(socket, state.live.subscribe(), valid, |revisions| {
        let current = previous.is_none_or(|old| old.current != revisions.current);
        let sources = previous.is_none_or(|old| old.sources != revisions.sources);
        previous = Some(*revisions);
        (current || sources).then(|| json!({
            "current": current.then(|| current_body(&state)),
            "sources": sources,
        }).to_string())
    }).await;
}
