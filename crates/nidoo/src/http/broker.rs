//! `GET /api/v1/setup/broker`: which clients still use the hub's broker login.

use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::routing::get;
use nidoo_api::BrokerView;

use crate::hub::Hub;

pub(super) fn routes() -> Router<Arc<Hub>> {
    Router::new().route("/setup/broker", get(view))
}

async fn view(State(hub): State<Arc<Hub>>) -> Json<BrokerView> {
    Json(match hub.broker_clients() {
        Some(clients) => clients.view(),
        None => BrokerView {
            bundled: false,
            watching_since: None,
            log_seen: false,
            shared: Vec::new(),
            logins: Vec::new(),
            rotation: None,
        },
    })
}
