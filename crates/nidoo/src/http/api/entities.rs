//! Entities: the snapshot, commands, overrides, areas, pictures, virtual entities and alerts.

use axum::Json;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::StatusCode;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use nidoo_api::{
    AlertView, AreaView, CommandResponse, EntityView, HealthQuery, HealthReport, IgnoredView,
    OverridePatch, Snapshot, VirtualSpec,
};
use nidoo_core::model::{AreasDocument, Command};

use super::{Body, HttpError, HubState, optional_limit, parse_query};

/// The picture of a camera or image entity: stored bytes, or the URL fetched now.
pub(super) async fn entity_picture(
    State(hub): HubState,
    Path(id): Path<String>,
) -> Result<Response, HttpError> {
    use crate::pictures::Picture;
    let picture = hub.pictures().get(&id).ok_or_else(|| HttpError {
        status: StatusCode::NOT_FOUND,
        error: "no picture for this entity".to_owned(),
    })?;
    match picture {
        Picture::Bytes { content_type, body } => Ok(picture_response(&content_type, body)),
        Picture::Url(url) => {
            let media = hub.media();
            let frigate_origin = media.as_deref().map(|m| m.origin());
            let fetched = crate::picture_fetch::fetch(&url, frigate_origin).await;
            let (content_type, body) = fetched.map_err(|err| {
                tracing::warn!(%id, %err, "could not fetch picture URL");
                HttpError {
                    status: StatusCode::BAD_GATEWAY,
                    error: "could not fetch picture URL".to_owned(),
                }
            })?;
            Ok(picture_response(&content_type, body))
        }
    }
}

/// A picture reply that can only be shown as an image: anything that is not `image/*` is
/// served as an opaque download, sniffing is off, and the sandbox policy keeps a script
/// in an SVG opened on its own from running, so a broker-supplied page cannot run from
/// the hub's origin.
fn picture_response(content_type: &str, body: impl Into<axum::body::Body>) -> Response {
    let content_type = if crate::picture_fetch::is_image(content_type) {
        content_type
    } else {
        "application/octet-stream"
    };
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CONTENT_SECURITY_POLICY, "sandbox"),
        ],
        body.into(),
    )
        .into_response()
}

pub(super) async fn snapshot(State(hub): HubState) -> Json<Snapshot> {
    Json(hub.snapshot())
}

/// The device health digest (`200`): the devices with a low battery, no message for days, a weak
/// link or offline. `battery_pct`, `silent_days` and `weak_link` override the limits.
pub(super) async fn device_health(
    State(hub): HubState,
    Query(query): Query<HealthQuery>,
) -> Json<HealthReport> {
    Json(hub.device_health(query.thresholds()))
}

pub(super) async fn command(
    State(hub): HubState,
    Path(id): Path<String>,
    body: Body<Command>,
) -> Result<Json<CommandResponse>, HttpError> {
    let Json(cmd) = body?;
    Ok(Json(hub.send_command(&id, cmd).await?))
}

pub(super) async fn set_override(
    State(hub): HubState,
    Path(id): Path<String>,
    body: Body<OverridePatch>,
) -> Result<Json<EntityView>, HttpError> {
    let Json(patch) = body?;
    Ok(Json(hub.set_override(&id, &patch).await?))
}

pub(super) async fn clear_override(
    State(hub): HubState,
    Path(id): Path<String>,
) -> Result<StatusCode, HttpError> {
    hub.clear_override(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn set_areas(
    State(hub): HubState,
    body: Body<AreasDocument>,
) -> Result<Json<Vec<AreaView>>, HttpError> {
    let Json(doc) = body?;
    Ok(Json(hub.set_areas(doc).await?))
}

/// The `PATCH /areas/{id}` body.
#[derive(serde::Deserialize)]
pub(super) struct RenameArea {
    name: String,
}

/// The `POST /areas` body.
#[derive(serde::Deserialize)]
pub(super) struct NewArea {
    name: String,
}

/// Declares a room; `201` with its view.
pub(super) async fn create_area(
    State(hub): HubState,
    body: Body<NewArea>,
) -> Result<(StatusCode, Json<AreaView>), HttpError> {
    let Json(NewArea { name }) = body?;
    Ok((StatusCode::CREATED, Json(hub.create_area(&name).await?)))
}

pub(super) async fn rename_area(
    State(hub): HubState,
    Path(id): Path<String>,
    body: Body<RenameArea>,
) -> Result<Json<Vec<AreaView>>, HttpError> {
    let Json(RenameArea { name }) = body?;
    Ok(Json(hub.rename_area(&id, &name).await?))
}

/// Deletes an empty room; returns the area list.
pub(super) async fn delete_area(
    State(hub): HubState,
    Path(id): Path<String>,
) -> Result<Json<Vec<AreaView>>, HttpError> {
    Ok(Json(hub.delete_area(&id).await?))
}

/// The `POST /areas/order` body: room ids in their new order.
#[derive(serde::Deserialize)]
pub(super) struct AreaOrder {
    order: Vec<String>,
}

/// Puts the rooms in the order given; returns the area list.
pub(super) async fn reorder_areas(
    State(hub): HubState,
    body: Body<AreaOrder>,
) -> Result<Json<Vec<AreaView>>, HttpError> {
    let Json(AreaOrder { order }) = body?;
    Ok(Json(hub.reorder_areas(&order).await?))
}

pub(super) async fn ignored(State(hub): HubState) -> Json<Vec<IgnoredView>> {
    Json(hub.ignored())
}

/// Whether push sends (`off` without credentials, `syncing`, `ready`), the registered installs
/// and the alerts waiting in the retry queue.
pub(super) async fn push_status(State(hub): HubState) -> Json<nidoo_push::PushStatus> {
    Json(hub.push().status())
}

/// `GET /alerts?limit=` — the retained alert history, newest first; an optional `limit` keeps
/// the first ones (`400` when it is not a number).
pub(super) async fn alerts(
    State(hub): HubState,
    RawQuery(q): RawQuery,
) -> Result<Json<Vec<AlertView>>, HttpError> {
    let limit = optional_limit(&parse_query(q.as_deref()))?;
    let mut list = hub.alerts();
    if let Some(n) = limit {
        list.truncate(n);
    }
    Ok(Json(list))
}

/// Publishes the reply for a tapped alert button; `202` once it is handed to the broker task.
pub(super) async fn alert_action(
    State(hub): HubState,
    Path((id, action)): Path<(String, String)>,
) -> Result<StatusCode, HttpError> {
    hub.reply(&id, &action)?;
    Ok(StatusCode::ACCEPTED)
}

/// Creates or replaces a virtual switch, number or button (`200` with the entity); `422` for
/// a bad id or spec, `503` while the broker link is down.
pub(super) async fn put_virtual(
    State(hub): HubState,
    Path(id): Path<String>,
    body: Body<VirtualSpec>,
) -> Result<Json<EntityView>, HttpError> {
    let Json(spec) = body?;
    Ok(Json(hub.set_virtual(&id, spec).await?))
}

/// Removes a virtual entity (204); `404` for an id that is not one.
pub(super) async fn delete_virtual(
    State(hub): HubState,
    Path(id): Path<String>,
) -> Result<StatusCode, HttpError> {
    hub.delete_virtual(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}
