//! The speech input routes under `/api/v1/assist/stt`.

use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::StatusCode;
use axum::routing::{delete, get, post, put};
use nidoo_api::{DownloadView, NewSttKey, SttKey, SttSettings, SttStatus};

use super::api::HttpError;
use crate::assist::stt::Stt;
use crate::hub::Hub;

type HubState = State<Arc<Hub>>;

pub(super) fn routes() -> Router<Arc<Hub>> {
    Router::new()
        .route("/assist/stt/status", get(status))
        .route("/assist/stt/settings", put(set_settings))
        .route(
            "/assist/stt/download",
            delete(cancel_download).post(start_download),
        )
        .route("/assist/stt/model", delete(remove_model))
        // No GET: the key is shown once, when it is made. Anyone on the network can call
        // this API, and a key read back would let any device greet the boards. For the same
        // reason, replacing a key needs the current one.
        .route("/assist/stt/key", post(new_key))
}

fn stt(hub: &Hub) -> Result<Arc<Stt>, HttpError> {
    hub.stt().cloned().ok_or_else(|| {
        HttpError::new(
            StatusCode::CONFLICT,
            "speech input is not set up on this hub",
        )
    })
}

async fn status(State(hub): HubState) -> Result<Json<SttStatus>, HttpError> {
    Ok(Json(stt(&hub)?.status()))
}

async fn set_settings(
    State(hub): HubState,
    body: Result<Json<SttSettings>, JsonRejection>,
) -> Result<Json<SttStatus>, HttpError> {
    let Json(settings) = body?;
    Ok(Json(stt(&hub)?.set_settings(settings)?))
}

async fn start_download(
    State(hub): HubState,
) -> Result<(StatusCode, Json<DownloadView>), HttpError> {
    let view = stt(&hub)?.start_download()?;
    Ok((StatusCode::ACCEPTED, Json(view)))
}

async fn cancel_download(State(hub): HubState) -> Result<StatusCode, HttpError> {
    stt(&hub)?.cancel_download()?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_model(State(hub): HubState) -> Result<StatusCode, HttpError> {
    stt(&hub)?.remove_model()?;
    Ok(StatusCode::NO_CONTENT)
}

/// The body is optional: none (or `{}`) makes the first key; replacing one takes
/// `{"current": "<64 hex>"}`.
async fn new_key(State(hub): HubState, body: Bytes) -> Result<Json<SttKey>, HttpError> {
    let request = if body.iter().all(u8::is_ascii_whitespace) {
        NewSttKey::default()
    } else {
        serde_json::from_slice::<NewSttKey>(&body).map_err(|e| {
            let status = if e.is_data() {
                StatusCode::UNPROCESSABLE_ENTITY
            } else {
                StatusCode::BAD_REQUEST
            };
            HttpError::new(status, format!("invalid body: {e}"))
        })?
    };
    let key = stt(&hub)?.new_key(request.current.as_deref())?;
    Ok(Json(SttKey { key: key.to_hex() }))
}
