//! The event stream: a snapshot first, then every hub event as a JSON text frame.

use std::sync::Arc;

use axum::Extension;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::header::{HOST, ORIGIN};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use futures_util::stream::SplitSink;
use futures_util::{SinkExt, StreamExt};
use nidoo_api::WsEvent;
use tokio::sync::OwnedSemaphorePermit;
use tokio::sync::Semaphore;
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

use crate::hub::Hub;

/// The biggest frame a client may send; they only ever send pings and a close.
const MAX_FRAME_BYTES: usize = 64 * 1024;

/// Opens the stream for a same-origin page or a client that sends no `Origin` (an app, a
/// script); a page from another site is refused (`403`), and so is any client past the cap
/// on open sockets (`503`).
pub(super) async fn upgrade(
    State(hub): State<Arc<Hub>>,
    Extension(slots): Extension<Arc<Semaphore>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !same_origin(&headers) {
        return (StatusCode::FORBIDDEN, "cross-origin websocket refused").into_response();
    }
    let Ok(permit) = slots.try_acquire_owned() else {
        return (StatusCode::SERVICE_UNAVAILABLE, super::limits::BUSY).into_response();
    };
    ws.max_message_size(MAX_FRAME_BYTES)
        .max_frame_size(MAX_FRAME_BYTES)
        .on_upgrade(move |socket| run(socket, hub, permit))
}

/// The header a reverse proxy that rewrites `Host` keeps the page's own host in.
const X_FORWARDED_HOST: &str = "x-forwarded-host";

/// True when there is no `Origin`, or its host (and port) is the one the request was sent to:
/// the `Host` header, or one of the hosts in `X-Forwarded-Host` for a reverse proxy that
/// rewrites `Host` to the hub's address. A browser page cannot set `X-Forwarded-Host` on a
/// WebSocket handshake, so accepting it lets no cross-origin page in.
fn same_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(ORIGIN) else {
        return true;
    };
    let Some((_, authority)) = origin.to_str().ok().and_then(|o| o.split_once("://")) else {
        return false;
    };
    let host = headers.get(HOST).and_then(|h| h.to_str().ok());
    let forwarded = headers
        .get_all(X_FORWARDED_HOST)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|h| h.split(','))
        .map(str::trim);
    host.into_iter()
        .chain(forwarded)
        .any(|host| authority.eq_ignore_ascii_case(host))
}

/// Subscribes before taking the snapshot so no event falls between the two; a client that
/// lags behind the broadcast gets a fresh snapshot instead of being dropped, with the events
/// still queued (all older than that snapshot) discarded first. Incoming frames are ignored
/// (axum answers pings by itself); a close or a transport error ends the stream.
async fn run(socket: WebSocket, hub: Arc<Hub>, _permit: OwnedSemaphorePermit) {
    let mut events = hub.subscribe();
    let (mut sink, mut stream) = socket.split();
    if send(&mut sink, &WsEvent::Snapshot(hub.snapshot()))
        .await
        .is_err()
    {
        return;
    }
    loop {
        tokio::select! {
            event = events.recv() => {
                let event = match event {
                    Ok(event) => event,
                    Err(RecvError::Lagged(missed)) => {
                        let stale = drain(&mut events);
                        tracing::debug!(missed, stale, "websocket client lagged; resending the snapshot");
                        WsEvent::Snapshot(hub.snapshot())
                    }
                    Err(RecvError::Closed) => return,
                };
                if send(&mut sink, &event).await.is_err() {
                    return;
                }
            }
            incoming = stream.next() => match incoming {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => return,
                Some(Ok(_)) => {}
            }
        }
    }
}

/// Discards every event already queued for `events`, returning how many; what is queued
/// when a client lagged is older than the snapshot about to be taken and would replay stale
/// state after it.
fn drain(events: &mut Receiver<WsEvent>) -> u64 {
    let mut stale = 0;
    loop {
        match events.try_recv() {
            Ok(_) => stale += 1,
            Err(TryRecvError::Lagged(missed)) => stale += missed,
            Err(TryRecvError::Empty | TryRecvError::Closed) => return stale,
        }
    }
}

async fn send(sink: &mut SplitSink<WebSocket, Message>, event: &WsEvent) -> Result<(), ()> {
    let json = match serde_json::to_string(event) {
        Ok(json) => json,
        Err(err) => {
            tracing::error!(error = %err, "could not encode a websocket event");
            return Ok(());
        }
    };
    sink.send(Message::Text(json.into())).await.map_err(|err| {
        tracing::debug!(error = %err, "websocket client gone");
    })
}
