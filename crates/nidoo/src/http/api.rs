//! The JSON API: `/health` and the `/api/v1` routes, with hub errors mapped to status codes.

use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::rejection::JsonRejection;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use nidoo_api::{ApiError, ConnectionStatus};
use serde::Serialize;

use super::limits::{BODY_LIMIT, FLOW_FILE_LIMIT, Limits, guard, one_at_a_time};
use crate::history::HistoryError;
use crate::hub::{Hub, HubError};

mod alarm;
mod ambiances;
mod assist;
mod climate;
mod dashboards;
mod energy;
mod entities;
mod flows;
mod groups;
mod history;
mod home;
mod media;
mod system;

use alarm::{alarm, alarm_test_chirp, put_alarm_settings};
use ambiances::{apply_ambiance, delete_ambiance, list_ambiances, put_ambiance};
use assist::{
    assist, assist_shortcuts, assist_turns, assist_wrong, forget_shortcut, teach_shortcut,
};
use climate::{
    approve_climate, clear_climate_eco, clear_climate_override, climate, climate_decisions,
    learn_climate, put_climate_house, put_climate_zone, reject_climate, set_climate_eco,
    set_climate_override,
};
use dashboards::{
    delete_dashboard, get_dashboard, list_dashboards, put_dashboard, reorder_dashboards,
};
use energy::energy_cost_report;
use entities::{
    alert_action, alerts, clear_override, command, create_area, delete_area, delete_virtual,
    device_health, entity_picture, ignored, push_status, put_virtual, rename_area, reorder_areas,
    set_areas, set_override, snapshot,
};
use flows::{
    delete_flow, edit_flow_labels, export_flows, flow_labels, flows, flows_config, get_flow,
    import_flows, put_flow, run_flow, schedule_preview, set_flow_area, set_flow_enabled,
    set_flow_labels, set_wake_up_time, switch_flow_label,
};
use groups::{delete_group, list_groups, put_group};
use history::{
    history_daily, history_extent, history_fields, history_grid_day, history_last_change,
    history_series, history_today,
};
use home::{home_settings, put_home_settings, solar, weather};
use media::{camera_latest, camera_stream, cameras, media};
use system::{
    delete_network_watch, list_network_watches, logs_view, put_network_watch, put_supervisor,
    put_system_notify, put_update_check, release_view, supervisor_view, system_view,
};

type HubState = State<Arc<Hub>>;

/// A JSON body, or the rejection that becomes a JSON error reply.
type Body<T> = Result<Json<T>, JsonRejection>;

/// The `/api/v1` routes: the short ones under the time limit and the concurrency cap, the long
/// ones (streams and big transfers) outside it, and the body cap over both.
pub(super) fn routes(limits: Limits) -> Router<Arc<Hub>> {
    let long = Router::new()
        .route("/cameras/{id}/stream", get(camera_stream))
        // Spawned and bounded by `RunLock`; sequential device confirmations can pass 30 s.
        .route("/ambiances/{id}/apply", post(apply_ambiance))
        // A flow file can weigh what a full store exports, and writing hundreds of flows can
        // pass 30 s: cut halfway, the import would leave its report behind. So the import has
        // its own lane: one at a time, so the hub never holds more than one such file, and
        // the file must arrive within `flow_file_time`, so a stalled upload frees it.
        .route(
            "/flow-files/import",
            one_at_a_time(post(import_flows), limits.flow_file_time)
                .layer(DefaultBodyLimit::max(FLOW_FILE_LIMIT)),
        )
        .merge(super::tts::long_routes())
        .merge(super::backup::long_routes());
    guard(short_routes(), limits)
        .merge(long)
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
}

fn short_routes() -> Router<Arc<Hub>> {
    Router::new()
        .route("/snapshot", get(snapshot))
        .route("/devices/health", get(device_health))
        .route("/entities/{id}/command", post(command))
        .route(
            "/entities/{id}/override",
            patch(set_override).delete(clear_override),
        )
        .route("/entities/{id}/picture", get(entity_picture))
        .route("/areas", put(set_areas).post(create_area))
        .route("/areas/order", post(reorder_areas))
        .route("/areas/{id}", patch(rename_area).delete(delete_area))
        .route("/ignored", get(ignored))
        .route("/alerts", get(alerts))
        .route("/alerts/{id}/actions/{action}", post(alert_action))
        .route("/push", get(push_status))
        .route("/media", get(media))
        .route("/cameras", get(cameras))
        .route("/cameras/{id}/latest.jpg", get(camera_latest))
        .route("/flows", get(flows))
        .route("/schedule", get(schedule_preview))
        .route("/config/flows", get(flows_config))
        .route(
            "/flows/{id}",
            get(get_flow).put(put_flow).delete(delete_flow),
        )
        .route("/flows/{id}/enabled", post(set_flow_enabled))
        .route("/flows/{id}/wake-up", post(set_wake_up_time))
        .route("/flows/{id}/area", post(set_flow_area))
        .route("/flows/{id}/labels", post(set_flow_labels))
        .route("/flow-labels", get(flow_labels).post(edit_flow_labels))
        .route("/flow-labels/{id}/switch", post(switch_flow_label))
        .route("/flows/{id}/run", post(run_flow))
        .route("/flow-files/export", get(export_flows))
        .route("/groups", get(list_groups))
        .route("/groups/{id}", put(put_group).delete(delete_group))
        .route("/network", get(list_network_watches))
        .route(
            "/network/{id}",
            put(put_network_watch).delete(delete_network_watch),
        )
        .route("/system", get(system_view))
        .route("/system/logs", get(logs_view))
        .route("/system/notify", put(put_system_notify))
        .route("/system/update", get(release_view).put(put_update_check))
        .route("/supervisor", get(supervisor_view).put(put_supervisor))
        .route("/ambiances", get(list_ambiances))
        .route("/ambiances/{id}", put(put_ambiance).delete(delete_ambiance))
        .route("/assist", post(assist))
        .merge(super::tts::routes())
        .merge(super::sound::routes())
        .merge(super::stt::routes())
        .merge(super::backup::routes())
        .merge(super::broker::routes())
        .route(
            "/assist/shortcuts",
            get(assist_shortcuts).put(teach_shortcut),
        )
        .route("/assist/shortcuts/{id}", delete(forget_shortcut))
        .route("/assist/turns", get(assist_turns))
        .route("/assist/turns/{id}/wrong", post(assist_wrong))
        .route("/weather", get(weather))
        .route("/solar", get(solar))
        .route("/home/settings", get(home_settings).put(put_home_settings))
        .route("/alarm", get(alarm))
        .route("/alarm/settings", put(put_alarm_settings))
        .route("/alarm/test-chirp", post(alarm_test_chirp))
        .route("/climate", get(climate))
        .route("/climate/house", put(put_climate_house))
        .route("/climate/zones/{id}", put(put_climate_zone))
        .route(
            "/climate/zones/{id}/override",
            post(set_climate_override).delete(clear_climate_override),
        )
        .route(
            "/climate/zones/{id}/eco",
            put(set_climate_eco).delete(clear_climate_eco),
        )
        .route(
            "/climate/zones/{id}/proposal/approve",
            post(approve_climate),
        )
        .route("/climate/zones/{id}/proposal/reject", post(reject_climate))
        .route("/climate/zones/{id}/learn", post(learn_climate))
        .route("/climate/zones/{id}/decisions", get(climate_decisions))
        .route("/dashboards", get(list_dashboards))
        .route("/dashboards/order", post(reorder_dashboards))
        .route(
            "/dashboards/{id}",
            get(get_dashboard)
                .put(put_dashboard)
                .delete(delete_dashboard),
        )
        .route("/virtual/{id}", put(put_virtual).delete(delete_virtual))
        .route("/history/series", get(history_series))
        .route("/history/fields", get(history_fields))
        .route("/history/daily", get(history_daily))
        .route("/history/extent", get(history_extent))
        .route("/history/today", get(history_today))
        .route("/history/last_change", get(history_last_change))
        .route("/history/grid_day", get(history_grid_day))
        .route("/energy/cost", get(energy_cost_report))
        .fallback(not_found)
}

/// An error reply: the status and an [`ApiError`] body.
pub(super) struct HttpError {
    status: StatusCode,
    error: String,
}

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        (self.status, Json(ApiError { error: self.error })).into_response()
    }
}

impl From<HubError> for HttpError {
    fn from(err: HubError) -> Self {
        let status = match &err {
            HubError::UnknownEntity(_)
            | HubError::UnknownAlert(_)
            | HubError::UnknownAction(_)
            | HubError::UnknownFlow(_)
            | HubError::UnknownArea(_)
            | HubError::UnknownDashboard(_)
            | HubError::UnknownAmbiance(_)
            | HubError::UnknownTurn(_)
            | HubError::UnknownShortcut(_) => StatusCode::NOT_FOUND,
            HubError::Rejected(_) | HubError::Command(_) | HubError::InvalidFlow(_) => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
            HubError::Patch(_) => StatusCode::BAD_REQUEST,
            HubError::Publish(_) => StatusCode::SERVICE_UNAVAILABLE,
        };
        Self {
            status,
            error: err.to_string(),
        }
    }
}

impl HttpError {
    pub(super) fn new(status: StatusCode, error: impl Into<String>) -> Self {
        Self {
            status,
            error: error.into(),
        }
    }
}

impl From<crate::assist::tts::TtsError> for HttpError {
    fn from(err: crate::assist::tts::TtsError) -> Self {
        use crate::assist::tts::TtsError as E;
        let status = match &err {
            E::NotFound(_) => StatusCode::NOT_FOUND,
            E::Invalid(_) => StatusCode::UNPROCESSABLE_ENTITY,
            E::Conflict(_) => StatusCode::CONFLICT,
            E::Busy => StatusCode::SERVICE_UNAVAILABLE,
            E::Upstream(_) | E::Denied => StatusCode::BAD_GATEWAY,
            E::NoSpace { .. } => StatusCode::INSUFFICIENT_STORAGE,
            E::TooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            E::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self {
            status,
            error: err.to_string(),
        }
    }
}

impl From<crate::assist::stt::SttError> for HttpError {
    fn from(err: crate::assist::stt::SttError) -> Self {
        use crate::assist::stt::SttError as E;
        let status = match &err {
            E::NotFound(_) => StatusCode::NOT_FOUND,
            E::Invalid(_) => StatusCode::UNPROCESSABLE_ENTITY,
            E::Conflict(_) => StatusCode::CONFLICT,
            E::Forbidden(_) => StatusCode::FORBIDDEN,
            E::Upstream(_) => StatusCode::BAD_GATEWAY,
            E::NoSpace { .. } => StatusCode::INSUFFICIENT_STORAGE,
            E::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self {
            status,
            error: err.to_string(),
        }
    }
}

impl From<JsonRejection> for HttpError {
    fn from(rejection: JsonRejection) -> Self {
        Self {
            status: rejection.status(),
            error: rejection.body_text(),
        }
    }
}

impl From<HistoryError> for HttpError {
    fn from(err: HistoryError) -> Self {
        let status = match &err {
            HistoryError::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            HistoryError::NotRecorded => StatusCode::NOT_FOUND,
            HistoryError::BadRequest(_) => StatusCode::BAD_REQUEST,
            HistoryError::NoGridMeter => StatusCode::NOT_FOUND,
        };
        Self {
            status,
            error: err.code().to_owned(),
        }
    }
}

/// A `400 bad_request` reply built from a user-facing reason — the body stays stable.
fn bad_request() -> HttpError {
    HttpError {
        status: StatusCode::BAD_REQUEST,
        error: "bad_request".to_owned(),
    }
}

/// A `503 history_unavailable` reply, used when `[history] url` is not configured.
fn history_unavailable() -> HttpError {
    HttpError {
        status: StatusCode::SERVICE_UNAVAILABLE,
        error: "history_unavailable".to_owned(),
    }
}

/// Parses a `?a=b&c=d` string with repeating keys. Values are percent-decoded.
fn parse_query(q: Option<&str>) -> Vec<(String, String)> {
    let Some(q) = q else {
        return Vec::new();
    };
    url::form_urlencoded::parse(q.as_bytes())
        .into_owned()
        .collect()
}

fn get_one<'a>(params: &'a [(String, String)], key: &str) -> Option<&'a str> {
    params
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

fn get_many<'a>(params: &'a [(String, String)], key: &str) -> Vec<&'a str> {
    params
        .iter()
        .filter_map(|(k, v)| (k == key).then_some(v.as_str()))
        .collect()
}

fn now_micros() -> i64 {
    crate::clock::now_micros()
}

fn require_history(hub: &Hub) -> Result<&std::sync::Arc<crate::history::History>, HttpError> {
    hub.history().ok_or_else(history_unavailable)
}

/// The `/health` body.
#[derive(Serialize)]
pub(super) struct Health {
    status: &'static str,
    connection: ConnectionStatus,
    entities: usize,
}

pub(super) async fn health(State(hub): HubState) -> Json<Health> {
    let connection = hub.connection().borrow().clone();
    let (entities, _) = hub.counts();
    Json(Health {
        status: "ok",
        connection,
        entities,
    })
}

pub(super) async fn not_found() -> HttpError {
    HttpError {
        status: StatusCode::NOT_FOUND,
        error: "no such route".to_owned(),
    }
}

/// `422 id mismatch` for a PUT whose body names another id than its path, the same on every
/// route.
fn id_mismatch(path: &str, body: &str) -> HttpError {
    HttpError {
        status: StatusCode::UNPROCESSABLE_ENTITY,
        error: format!("id mismatch: the path says `{path}`, the body `{body}`"),
    }
}

fn reject_house(id: &str) -> Result<(), HttpError> {
    if id == nidoo_api::HOUSE_ID {
        return Err(HttpError {
            status: StatusCode::FORBIDDEN,
            error: format!("`{id}` is reserved"),
        });
    }
    Ok(())
}

/// An optional `limit` query value; `400` when it is not a number.
fn optional_limit(params: &[(String, String)]) -> Result<Option<usize>, HttpError> {
    get_one(params, "limit")
        .map(|text| text.parse::<usize>().map_err(|_| bad_request()))
        .transpose()
}
