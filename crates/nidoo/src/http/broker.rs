//! `GET /api/v1/setup/broker`: which clients still use the hub's broker login.

use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use nidoo_api::BrokerView;
use serde_json::json;

use crate::broker::rotate::{self, RotateError};
use crate::hub::Hub;

pub(super) fn routes() -> Router<Arc<Hub>> {
    Router::new()
        .route("/setup/broker", get(view))
        .route("/setup/broker/rotate", post(start).delete(cancel))
}

async fn view(State(hub): State<Arc<Hub>>) -> Json<BrokerView> {
    Json(current(&hub))
}

fn current(hub: &Hub) -> BrokerView {
    match hub.broker_clients() {
        Some(clients) => clients.view(),
        None => BrokerView {
            bundled: false,
            watching_since: None,
            log_seen: false,
            shared: Vec::new(),
            logins: Vec::new(),
            rotation: None,
        },
    }
}

fn refusal(e: &RotateError) -> Response {
    if let RotateError::Io(detail) = e {
        tracing::warn!(error = %detail, "broker password change failed");
    }
    let status = match e {
        RotateError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::CONFLICT,
    };
    (status, Json(json!({ "error": e.message() }))).into_response()
}

async fn start(State(hub): State<Arc<Hub>>) -> Response {
    let Some(ctx) = hub.setup.get().filter(|_| hub.broker_clients().is_some()) else {
        return refusal(&RotateError::NotBundled);
    };
    match rotate::start_rotation(ctx).await {
        Ok(()) => {
            rotate::spawn_watcher(Arc::clone(ctx));
            Json(current(&hub)).into_response()
        }
        Err(e) => refusal(&e),
    }
}

async fn cancel(State(hub): State<Arc<Hub>>) -> Response {
    let Some(ctx) = hub.setup.get().filter(|_| hub.broker_clients().is_some()) else {
        return refusal(&RotateError::NotBundled);
    };
    match rotate::cancel_rotation(ctx).await {
        Ok(()) => Json(current(&hub)).into_response(),
        Err(e) => refusal(&e),
    }
}
