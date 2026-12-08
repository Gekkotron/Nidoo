//! The house: its settings, the weather and the solar production.

use axum::Json;
use axum::extract::State;
use nidoo_api::{HomeSettings, WeatherView};

use super::{Body, HttpError, HubState};

/// The outdoor weather (`200`); `503` while `[weather]` is off or before the first fetch.
pub(super) async fn weather(State(hub): HubState) -> Result<Json<WeatherView>, HttpError> {
    Ok(Json(hub.weather_view()?))
}

/// The Solcast solar forecast (`200`); `503` while `[solcast]` is off or before the first fetch.
pub(super) async fn solar(State(hub): HubState) -> Result<Json<nidoo_api::SolarView>, HttpError> {
    Ok(Json(hub.solar_view_with_history().await?))
}

/// The home settings document (`200`), defaults until one is saved.
pub(super) async fn home_settings(State(hub): HubState) -> Json<HomeSettings> {
    Json(hub.home_settings())
}

/// Replaces the home settings (`200` with the stored document); `422` when they do not
/// validate, `503` while the broker link is down.
pub(super) async fn put_home_settings(
    State(hub): HubState,
    body: Body<HomeSettings>,
) -> Result<Json<HomeSettings>, HttpError> {
    let Json(settings) = body?;
    Ok(Json(hub.apply_home_settings(settings).await?))
}
