//! Flows: the list, one flow, its switches (enabled, wake-up time, area, labels), runs and the schedule.

use axum::Json;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use nidoo_api::{
    FLOW_BUNDLE_FORMAT, FLOW_BUNDLE_VERSION, FlowImportReport, FlowLabelsView, FlowView,
    FlowWriteOutcome, FlowsConfigView, LabelEdit, LabelSwitchBody, LabelSwitchResult, RunView,
    SchedulePreview,
};
use nidoo_core::flow::Flow;

use crate::hub::HubError;

use super::{Body, HttpError, HubState, get_one, id_mismatch, optional_limit, parse_query};

/// Every flow with its engine state; an optional `?limit=` keeps the first ones.
pub(super) async fn flows(
    State(hub): HubState,
    RawQuery(q): RawQuery,
) -> Result<Json<Vec<FlowView>>, HttpError> {
    let limit = optional_limit(&parse_query(q.as_deref()))?;
    let mut list = hub.flows();
    if let Some(n) = limit {
        list.truncate(n);
    }
    Ok(Json(list))
}

/// One flow; `404` for an unknown id.
pub(super) async fn get_flow(
    State(hub): HubState,
    Path(id): Path<String>,
) -> Result<Json<FlowView>, HttpError> {
    hub.flow(&id)
        .map(Json)
        .ok_or_else(|| HubError::UnknownFlow(id).into())
}

/// Creates or replaces a flow. The path id wins: a body without an `id` takes it, a body with
/// another one is `422 id mismatch`. `422` for a flow that does not validate, `503` while the
/// broker link is down.
pub(super) async fn put_flow(
    State(hub): HubState,
    Path(id): Path<String>,
    body: Body<serde_json::Value>,
) -> Result<Json<FlowWriteOutcome>, HttpError> {
    let Json(mut value) = body?;
    if let Some(object) = value.as_object_mut() {
        match object.get("id").and_then(|v| v.as_str()) {
            None | Some("") => {
                object.insert("id".to_owned(), serde_json::Value::String(id.clone()));
            }
            Some(body_id) if body_id != id => return Err(id_mismatch(&id, body_id)),
            Some(_) => {}
        }
    }
    let flow = Flow::decode(value.to_string().as_bytes()).map_err(|error| HttpError {
        status: StatusCode::UNPROCESSABLE_ENTITY,
        error,
    })?;
    Ok(Json(hub.set_flow(flow).await?))
}

/// The `[flows]` settings: the configured house point, the zone and whether the Paris fallback
/// is active.
pub(super) async fn flows_config(State(hub): HubState) -> Json<FlowsConfigView> {
    Json(hub.flows_config_view())
}

/// Removes a flow (204); `404` for an unknown id.
pub(super) async fn delete_flow(
    State(hub): HubState,
    Path(id): Path<String>,
) -> Result<StatusCode, HttpError> {
    hub.delete_flow(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The `POST /flows/{id}/enabled` body.
#[derive(serde::Deserialize)]
pub(super) struct EnabledBody {
    enabled: bool,
}

/// Enables or disables a flow and returns it as it now stands.
pub(super) async fn set_flow_enabled(
    State(hub): HubState,
    Path(id): Path<String>,
    body: Body<EnabledBody>,
) -> Result<Json<FlowView>, HttpError> {
    let Json(EnabledBody { enabled }) = body?;
    Ok(Json(hub.set_flow_enabled(&id, enabled).await?))
}

/// The `POST /flows/{id}/wake-up` body: weekdays are 0 = Sunday … 6 = Saturday.
#[derive(serde::Deserialize)]
pub(super) struct WakeUpTimeBody {
    hour: u8,
    minute: u8,
    days: Vec<u8>,
}

/// Changes a wake-up alarm's time and days and returns the flow as it now stands.
pub(super) async fn set_wake_up_time(
    State(hub): HubState,
    Path(id): Path<String>,
    body: Body<WakeUpTimeBody>,
) -> Result<Json<FlowView>, HttpError> {
    let Json(WakeUpTimeBody { hour, minute, days }) = body?;
    Ok(Json(hub.set_wake_up_time(&id, hour, minute, &days).await?))
}

/// The `POST /flows/{id}/area` body; `null` clears the room. The key is required (`{}` or a
/// misspelt key is a `422`, not a silent clear): `deserialize_with` stops serde from defaulting
/// a missing `Option` field to `None`.
#[derive(serde::Deserialize)]
pub(super) struct AreaBody {
    #[serde(deserialize_with = "serde::Deserialize::deserialize")]
    area: Option<String>,
}

/// Files a flow under a room (or clears it) and returns it as it now stands.
pub(super) async fn set_flow_area(
    State(hub): HubState,
    Path(id): Path<String>,
    body: Body<AreaBody>,
) -> Result<Json<FlowView>, HttpError> {
    let Json(AreaBody { area }) = body?;
    Ok(Json(hub.set_flow_area(&id, area).await?))
}

/// The `POST /flows/{id}/labels` body: the flow's whole label list. The key is required (`{}`
/// is a `422`, not a silent "no labels").
#[derive(serde::Deserialize)]
pub(super) struct LabelsBody {
    labels: Vec<String>,
}

/// Sets a flow's labels (sorted, de-duplicated, each in the catalog or already on the flow) and
/// returns it as it now stands.
pub(super) async fn set_flow_labels(
    State(hub): HubState,
    Path(id): Path<String>,
    body: Body<LabelsBody>,
) -> Result<Json<FlowView>, HttpError> {
    let Json(LabelsBody { labels }) = body?;
    Ok(Json(hub.set_flow_labels(&id, labels).await?))
}

/// The label catalog, with how many flows carry each label.
pub(super) async fn flow_labels(State(hub): HubState) -> Json<FlowLabelsView> {
    Json(hub.flow_labels())
}

/// Applies one catalog edit and returns the catalog as it now stands.
pub(super) async fn edit_flow_labels(
    State(hub): HubState,
    body: Body<LabelEdit>,
) -> Result<Json<FlowLabelsView>, HttpError> {
    let Json(edit) = body?;
    Ok(Json(hub.edit_flow_labels(edit).await?))
}

/// Switches a label (`pick`, `on` or `off`) and reports the flows it turned on and off and the
/// ones it skipped.
pub(super) async fn switch_flow_label(
    State(hub): HubState,
    Path(id): Path<String>,
    body: Body<LabelSwitchBody>,
) -> Result<Json<LabelSwitchResult>, HttpError> {
    let Json(LabelSwitchBody { action }) = body?;
    Ok(Json(hub.switch_flow_label(&id, action, None).await?))
}

/// The optional body of a run request: the `trigger.manual` card to start from.
#[derive(serde::Deserialize)]
pub(super) struct RunBody {
    #[serde(default)]
    node: Option<String>,
}

/// Starts a run by hand, from the Manual card named in the body or else the first trigger;
/// `202` with the run, `422` when the flow is disabled, invalid or busy, or the card is not a
/// manual trigger of it.
pub(super) async fn run_flow(
    State(hub): HubState,
    Path(id): Path<String>,
    body: Option<Json<RunBody>>,
) -> Result<(StatusCode, Json<RunView>), HttpError> {
    let node = body.and_then(|Json(body)| body.node);
    Ok((
        StatusCode::ACCEPTED,
        Json(hub.run_flow_from(&id, node.as_deref())?),
    ))
}

#[derive(serde::Deserialize)]
pub(super) struct ScheduleQuery {
    cron: String,
    count: Option<usize>,
}

/// The next ticks of a cron expression in the house time zone: `count` of them (default 3,
/// at most 10). `422` for an expression that does not parse.
pub(super) async fn schedule_preview(
    State(hub): HubState,
    Query(query): Query<ScheduleQuery>,
) -> Result<Json<SchedulePreview>, HttpError> {
    let preview = crate::flows::schedule::preview_schedule(
        hub.zone(),
        &query.cron,
        query.count,
        chrono::Utc::now(),
    )
    .map_err(|err| HttpError {
        status: StatusCode::UNPROCESSABLE_ENTITY,
        error: err.to_string(),
    })?;
    Ok(Json(preview))
}

/// The flows as a downloadable bundle file: `?ids=a,b` picks some, none (or an empty list)
/// means every valid flow.
/// `404` for an id that is not a valid flow.
pub(super) async fn export_flows(
    State(hub): HubState,
    RawQuery(q): RawQuery,
) -> Result<Response, HttpError> {
    let params = parse_query(q.as_deref());
    // An empty list (`?ids=`) names no flow, so it means every valid flow, like no `ids`.
    let ids: Option<Vec<String>> = get_one(&params, "ids")
        .map(|list| {
            list.split(',')
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .filter(|ids| !ids.is_empty());
    let bundle = hub.export_flows(ids.as_deref())?;
    // Ids are `[a-z0-9_-]`, so they are safe in a header.
    let name = match bundle.flows.as_slice() {
        [one] if ids.is_some() => one.id.clone(),
        _ => "nidoo-flows".to_owned(),
    };
    let disposition = format!("attachment; filename=\"{name}.json\"");
    Ok(([(header::CONTENT_DISPOSITION, disposition)], Json(bundle)).into_response())
}

/// Reads a bundle file, one bare flow or an array of flows into the flows to write.
fn bundle_items(value: serde_json::Value) -> Result<Vec<serde_json::Value>, HttpError> {
    let refuse = |error: String| HttpError {
        status: StatusCode::UNPROCESSABLE_ENTITY,
        error,
    };
    match value {
        serde_json::Value::Array(items) => Ok(items),
        serde_json::Value::Object(mut object) if object.contains_key("format") => {
            let format = object.get("format").and_then(|v| v.as_str());
            if format != Some(FLOW_BUNDLE_FORMAT) {
                return Err(refuse(format!(
                    "not a flow file: its format is not `{FLOW_BUNDLE_FORMAT}`"
                )));
            }
            if object.get("version").and_then(|v| v.as_u64())
                != Some(u64::from(FLOW_BUNDLE_VERSION))
            {
                return Err(refuse(format!(
                    "unsupported flow file version (this hub reads version {FLOW_BUNDLE_VERSION})"
                )));
            }
            match object.remove("flows") {
                Some(serde_json::Value::Array(items)) => Ok(items),
                _ => Err(refuse("the flow file has no `flows` list".to_owned())),
            }
        }
        serde_json::Value::Object(object) if object.contains_key("nodes") => {
            Ok(vec![serde_json::Value::Object(object)])
        }
        _ => Err(refuse(
            "not a flow file: expected a bundle, a flow or a list of flows".to_owned(),
        )),
    }
}

/// Writes the flows of a bundle file (or a bare flow, or a list). `?overwrite=true` replaces a
/// flow whose id exists; without it that flow is skipped. Each flow is checked like a `PUT`, and
/// one the house refuses is reported without stopping the others. `422` for a body that is not
/// flows, `503` when the broker link is down before any flow was written; a link lost later
/// reports the flows not written as failed.
pub(super) async fn import_flows(
    State(hub): HubState,
    RawQuery(q): RawQuery,
    body: Body<serde_json::Value>,
) -> Result<Json<FlowImportReport>, HttpError> {
    let Json(value) = body?;
    let params = parse_query(q.as_deref());
    let overwrite = get_one(&params, "overwrite") == Some("true");
    let items = bundle_items(value)?;
    Ok(Json(hub.import_flows(items, overwrite).await?))
}
