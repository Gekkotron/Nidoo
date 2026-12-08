//! The alarm: its view, its settings and the test chirp.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use nidoo_alarm::doc::AlarmSettings;
use nidoo_alarm::view::AlarmView;

use super::{Body, HttpError, HubState};

/// The alarm as one document (`200`): settings, state and warnings.
pub(super) async fn alarm(State(hub): HubState) -> Json<AlarmView> {
    Json(hub.alarm_view())
}

/// Replaces the alarm settings (204); `422` when they do not validate or name an entity the
/// house does not have, `503` while the broker link is down.
pub(super) async fn put_alarm_settings(
    State(hub): HubState,
    body: Body<AlarmSettings>,
) -> Result<StatusCode, HttpError> {
    let Json(settings) = body?;
    hub.set_alarm_settings(settings).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Which siren of the saved settings to chirp.
#[derive(serde::Deserialize)]
pub(super) struct TestChirp {
    siren: usize,
}

/// Sounds one siren's chirp (204); `422` when there is no such siren, it has no chirp or the alarm rings.
pub(super) async fn alarm_test_chirp(
    State(hub): HubState,
    body: Body<TestChirp>,
) -> Result<StatusCode, HttpError> {
    let Json(request) = body?;
    hub.alarm_test_chirp(request.siren)?;
    Ok(StatusCode::NO_CONTENT)
}
