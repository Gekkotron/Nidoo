//! Ambiances: the list, one ambiance and applying it.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use nidoo_api::{Ambiance, AmbianceView, ApplyReport};

use super::{Body, HttpError, HubState, id_mismatch};

/// The stored ambiances (`200`), the unreadable ones included with their reason.
pub(super) async fn list_ambiances(State(hub): HubState) -> Json<Vec<AmbianceView>> {
    Json(hub.ambiances())
}

/// Creates or replaces an ambiance (`200` with its view). An empty body id is taken from the
/// path; a different one is `422`, as is an ambiance the house refuses; `503` while the broker
/// link is down.
pub(super) async fn put_ambiance(
    State(hub): HubState,
    Path(id): Path<String>,
    body: Body<Ambiance>,
) -> Result<Json<AmbianceView>, HttpError> {
    let Json(mut ambiance) = body?;
    if ambiance.id.is_empty() {
        ambiance.id.clone_from(&id);
    } else if ambiance.id != id {
        return Err(id_mismatch(&id, &ambiance.id));
    }
    Ok(Json(hub.set_ambiance(ambiance).await?))
}

/// Removes an ambiance (204); `404` for an id that is not one.
pub(super) async fn delete_ambiance(
    State(hub): HubState,
    Path(id): Path<String>,
) -> Result<StatusCode, HttpError> {
    hub.delete_ambiance(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Runs an ambiance's actions once, in order, and returns the report (`200`); `404` for an
/// unknown id, `422` for an invalid or already running one, `503` while the broker is offline.
pub(super) async fn apply_ambiance(
    State(hub): HubState,
    Path(id): Path<String>,
) -> Result<Json<ApplyReport>, HttpError> {
    Ok(Json(hub.apply_ambiance(&id).await?))
}
