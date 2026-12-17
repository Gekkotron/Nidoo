//! The system view and its notifications, the supervisor and the network watches.

use axum::Json;
use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use nidoo_api::{
    LogLevel, LogsView, NetworkWatchSpec, NetworkWatchView, NotifyInput, ReleaseCheckInput,
    ReleaseView, SupervisorSettings, SupervisorView, SystemView,
};

use super::{Body, HttpError, HubState, bad_request, get_one, optional_limit, parse_query};
use crate::logging;

/// The stored network watches (`200`); `503` while `[network] enabled` is false.
pub(super) async fn list_network_watches(
    State(hub): HubState,
) -> Result<Json<Vec<NetworkWatchView>>, HttpError> {
    Ok(Json(hub.list_network_watches()?))
}

/// Creates or replaces a network watch (`200` with its view); `422` for a bad id or spec, `503`
/// while network presence is off or the broker link is down.
pub(super) async fn put_network_watch(
    State(hub): HubState,
    Path(id): Path<String>,
    body: Body<NetworkWatchSpec>,
) -> Result<Json<NetworkWatchView>, HttpError> {
    let Json(spec) = body?;
    Ok(Json(hub.set_network_watch(&id, spec).await?))
}

/// Removes a network watch (204); `404` for an id that is not one.
pub(super) async fn delete_network_watch(
    State(hub): HubState,
    Path(id): Path<String>,
) -> Result<StatusCode, HttpError> {
    hub.delete_network_watch(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The system health view (`200`), read from memory.
pub(super) async fn system_view(State(hub): HubState) -> Json<SystemView> {
    Json(hub.system_view())
}

/// Switches outage pushes (`200` with the saved value); `422` for a bad body, `503` while the
/// database cannot save it.
pub(super) async fn put_system_notify(
    State(hub): HubState,
    body: Body<NotifyInput>,
) -> Result<Json<NotifyInput>, HttpError> {
    let Json(input) = body?;
    let notify = hub.set_system_notify(input.notify).await?;
    Ok(Json(NotifyInput { notify }))
}

/// The running version and the newest release the hub has heard of (`200`), read from memory.
pub(super) async fn release_view(State(hub): HubState) -> Json<ReleaseView> {
    Json(hub.release_view())
}

/// Switches the release check (`200` with the view); `422` for a bad body, `503` while the
/// database cannot save it.
pub(super) async fn put_update_check(
    State(hub): HubState,
    body: Body<ReleaseCheckInput>,
) -> Result<Json<ReleaseView>, HttpError> {
    let Json(input) = body?;
    Ok(Json(hub.set_update_check(input.enabled).await?))
}

/// The sensor supervisor (`200`): settings, open problems, sensors still learning.
pub(super) async fn supervisor_view(State(hub): HubState) -> Json<SupervisorView> {
    Json(hub.supervisor_view())
}

/// Saves the supervisor settings live (`200` with the view); `422` for a bad body, `503`
/// while the database cannot save them.
pub(super) async fn put_supervisor(
    State(hub): HubState,
    body: Body<SupervisorSettings>,
) -> Result<Json<SupervisorView>, HttpError> {
    let Json(settings) = body?;
    Ok(Json(hub.set_supervisor(settings).await?))
}

/// The hub's recent log lines (`200`), oldest first, from memory. `level` (default `info`) is
/// the least severe level to show, `limit` (default and cap: the buffer size) how many of the
/// newest lines to keep; `400` for a level that is not one or a limit that is not a number.
pub(super) async fn logs_view(RawQuery(q): RawQuery) -> Result<Json<LogsView>, HttpError> {
    let params = parse_query(q.as_deref());
    let floor = match get_one(&params, "level") {
        None => LogLevel::Info,
        Some(text) => LogLevel::parse(text).ok_or_else(bad_request)?,
    };
    let limit =
        optional_limit(&params)?.map_or(logging::BUFFER_LINES, |n| n.min(logging::BUFFER_LINES));
    Ok(Json(LogsView {
        entries: logging::recent(floor, limit),
    }))
}
