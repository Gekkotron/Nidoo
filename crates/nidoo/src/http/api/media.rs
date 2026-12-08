//! Frigate media and the cameras: snapshots, clips, frames and streams through the hub.

use axum::Json;
use axum::body::Body as HttpBody;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::Response;
use nidoo_api::{CameraInfo, CamerasView};

use crate::hub::Hub;
use crate::media::{CameraFile, MediaError, Upstream, is_camera_id};

use super::{HttpError, HubState};

#[derive(serde::Deserialize)]
pub(super) struct MediaQuery {
    url: Option<String>,
}

/// Serves a Frigate snapshot or clip through the hub: the upstream status, the headers a
/// `<img>` or `<video>` needs and the streamed body. `400` without a valid absolute `url`,
/// `403` off the Frigate origin or without a `[frigate]` section, `502` when Frigate is out
/// of reach or refuses the login. On Frigate's `404` for a snapshot, Frigate is asked whether
/// the event is gone; see [`Hub::gone_event_candidate`].
pub(super) async fn media(
    State(hub): HubState,
    Query(query): Query<MediaQuery>,
    headers: HeaderMap,
) -> Result<Response, HttpError> {
    let url = query
        .url
        .filter(|u| crate::media::origin_of(u).is_some())
        .ok_or(HttpError {
            status: StatusCode::BAD_REQUEST,
            error: "missing or invalid `url`".to_owned(),
        })?;
    let proxy = hub.media().ok_or(HttpError {
        status: StatusCode::FORBIDDEN,
        error: "no Frigate configured".to_owned(),
    })?;
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let upstream = proxy.fetch(&url, range).await.map_err(media_error)?;
    if upstream.status == StatusCode::NOT_FOUND.as_u16()
        && let Some(event) = hub.gone_event_candidate(&url, proxy.origin())
        && proxy.event_gone(&event).await
    {
        hub.remove_gone_event(&url, proxy.origin());
    }
    Ok(upstream_response(upstream))
}

fn media_error(err: MediaError) -> HttpError {
    HttpError {
        status: match err {
            MediaError::Forbidden => StatusCode::FORBIDDEN,
            MediaError::Unavailable(_) => StatusCode::BAD_GATEWAY,
        },
        error: err.to_string(),
    }
}

/// Frigate's status, the headers an `<img>` or `<video>` needs and the streamed body.
fn upstream_response(upstream: Upstream) -> Response {
    let mut response = Response::new(HttpBody::empty());
    *response.status_mut() =
        StatusCode::from_u16(upstream.status).unwrap_or(StatusCode::BAD_GATEWAY);
    let pairs = [
        (header::CONTENT_TYPE, upstream.content_type),
        (header::CONTENT_LENGTH, upstream.content_length),
        (header::CONTENT_RANGE, upstream.content_range),
        (header::ACCEPT_RANGES, upstream.accept_ranges),
    ];
    for (name, value) in pairs {
        if let Some(value) = value.as_deref().and_then(|v| HeaderValue::from_str(v).ok()) {
            response.headers_mut().insert(name, value);
        }
    }
    *response.body_mut() = upstream.body;
    response
}

/// The Frigate cameras (names from the bridge's `pretty` rule) and the `[frigate] live`
/// switch. An empty list without a `[frigate]` section or when Frigate is out of reach.
pub(super) async fn cameras(State(hub): HubState) -> Json<CamerasView> {
    let Some(proxy) = hub.media() else {
        return Json(CamerasView::default());
    };
    let cameras = proxy
        .camera_ids()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|id| CameraInfo {
            name: nidoo_frigate::pretty(&id),
            id,
        })
        .collect();
    Json(CamerasView {
        live: proxy.live(),
        cameras,
    })
}

#[derive(serde::Deserialize)]
pub(super) struct FrameQuery {
    h: Option<u32>,
}

/// The frame height when the browser names none.
const DEFAULT_FRAME_HEIGHT: u32 = 360;

const MAX_FRAME_HEIGHT: u32 = 1080;

/// One live frame of camera `id`; see [`camera_frame`].
pub(super) async fn camera_latest(
    State(hub): HubState,
    Path(id): Path<String>,
    Query(query): Query<FrameQuery>,
) -> Result<Response, HttpError> {
    camera_frame(&hub, &id, CameraFile::Latest, query.h).await
}

/// The MJPEG stream of camera `id`, with no total timeout; see [`camera_frame`].
pub(super) async fn camera_stream(
    State(hub): HubState,
    Path(id): Path<String>,
    Query(query): Query<FrameQuery>,
) -> Result<Response, HttpError> {
    camera_frame(&hub, &id, CameraFile::Stream, query.h).await
}

/// `403` while `[frigate] live` is off or without Frigate, `404` for an id that is not one of
/// Frigate's enabled cameras (nothing is fetched for it), `502` when Frigate is out of reach,
/// otherwise Frigate's reply, never cached. `h` is clamped to `1..=1080`.
async fn camera_frame(
    hub: &Hub,
    id: &str,
    file: CameraFile,
    height: Option<u32>,
) -> Result<Response, HttpError> {
    let proxy = hub.media().filter(|proxy| proxy.live()).ok_or(HttpError {
        status: StatusCode::FORBIDDEN,
        error: "live camera frames are off".to_owned(),
    })?;
    let not_found = || HttpError {
        status: StatusCode::NOT_FOUND,
        error: format!("no camera {id}"),
    };
    if !is_camera_id(id) {
        return Err(not_found());
    }
    let known = proxy.has_camera(id).await.map_err(|err| HttpError {
        status: StatusCode::BAD_GATEWAY,
        error: err.to_string(),
    })?;
    if !known {
        return Err(not_found());
    }
    let height = height
        .unwrap_or(DEFAULT_FRAME_HEIGHT)
        .clamp(1, MAX_FRAME_HEIGHT);
    let upstream = proxy
        .fetch_camera(id, file, height)
        .await
        .map_err(media_error)?;
    let mut response = upstream_response(upstream);
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}
