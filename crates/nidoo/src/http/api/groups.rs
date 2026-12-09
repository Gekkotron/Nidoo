//! Groups of entities.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use nidoo_api::{GroupSpec, GroupView};

use super::{Body, HttpError, HubState};

/// The stored groups (`200`); `503` while `[groups] enabled` is false.
pub(super) async fn list_groups(State(hub): HubState) -> Result<Json<Vec<GroupView>>, HttpError> {
    Ok(Json(hub.list_groups()?))
}

/// Creates or replaces a group (`200` with its view); `422` for a bad id or spec, `503` while
/// groups are off or the broker link is down.
pub(super) async fn put_group(
    State(hub): HubState,
    Path(id): Path<String>,
    body: Body<GroupSpec>,
) -> Result<Json<GroupView>, HttpError> {
    let Json(spec) = body?;
    Ok(Json(hub.set_group(&id, spec).await?))
}

/// Removes a group (204); `404` for an id that is not one.
pub(super) async fn delete_group(
    State(hub): HubState,
    Path(id): Path<String>,
) -> Result<StatusCode, HttpError> {
    hub.delete_group(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}
