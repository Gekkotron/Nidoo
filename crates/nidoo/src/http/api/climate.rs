//! Climate: the house and zone settings, overrides, eco, proposals, learning and decisions.

use axum::Json;
use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use nidoo_climate::doc::{HouseSettings, Rules, ZoneSettings};
use nidoo_climate::view::{ClimateView, DecisionLog, LearnStatus, OverrideRequest, RoomEcoRequest};

use crate::hub::HubError;

use super::{Body, HttpError, HubState, bad_request, get_one, parse_query};

/// The climate engine as one document (`200`); `503` while `[climate] enabled` is false.
pub(super) async fn climate(State(hub): HubState) -> Result<Json<ClimateView>, HttpError> {
    Ok(Json(hub.climate_view()?))
}

/// Replaces the house settings (204); `422` when they do not validate, `503` while climate is
/// off or the broker link is down.
pub(super) async fn put_climate_house(
    State(hub): HubState,
    body: Body<HouseSettings>,
) -> Result<StatusCode, HttpError> {
    let Json(house) = body?;
    hub.set_climate_house(house)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Replaces the settings of a zone (204); `404` for an area that is not a zone, `422` for
/// settings that do not validate.
pub(super) async fn put_climate_zone(
    State(hub): HubState,
    Path(id): Path<String>,
    body: Body<ZoneSettings>,
) -> Result<StatusCode, HttpError> {
    let Json(settings) = body?;
    hub.set_climate_zone(&id, settings)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Holds a target and/or mode on the zone (204); exactly one of `minutes` and `until`, else
/// `422`.
pub(super) async fn set_climate_override(
    State(hub): HubState,
    Path(id): Path<String>,
    body: Body<OverrideRequest>,
) -> Result<StatusCode, HttpError> {
    let Json(request) = body?;
    let ov = request
        .into_override(crate::clock::now())
        .map_err(HubError::Rejected)?;
    hub.set_climate_override(&id, ov).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Removes every override of the zone (204).
pub(super) async fn clear_climate_override(
    State(hub): HubState,
    Path(id): Path<String>,
) -> Result<StatusCode, HttpError> {
    hub.clear_climate_override(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Holds the zone in eco until `until` (Unix seconds, 204); a past `until` is `422`.
pub(super) async fn set_climate_eco(
    State(hub): HubState,
    Path(id): Path<String>,
    body: Body<RoomEcoRequest>,
) -> Result<StatusCode, HttpError> {
    let Json(request) = body?;
    let eco = request
        .into_room_eco(crate::clock::now())
        .map_err(HubError::Rejected)?;
    hub.set_climate_eco(&id, eco).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Ends the zone's eco (204).
pub(super) async fn clear_climate_eco(
    State(hub): HubState,
    Path(id): Path<String>,
) -> Result<StatusCode, HttpError> {
    hub.clear_climate_eco(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Approves the pending proposal of a zone (204), with optional edited rules as the body;
/// `422` when there is none. The body is optional, so it is read as bytes, then parsed like
/// every other JSON body: `400` for broken JSON, `422` for rules of the wrong shape.
pub(super) async fn approve_climate(
    State(hub): HubState,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Result<StatusCode, HttpError> {
    let rules: Option<Rules> = if body.iter().all(u8::is_ascii_whitespace) {
        None
    } else {
        let Json(rules) = Json::<Rules>::from_bytes(&body)?;
        Some(rules)
    };
    hub.approve_climate_proposal(&id, rules).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Rejects the pending proposal of a zone (204); `422` when there is none.
pub(super) async fn reject_climate(
    State(hub): HubState,
    Path(id): Path<String>,
) -> Result<StatusCode, HttpError> {
    hub.reject_climate_proposal(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Learns a zone now (`200` with where the learner stands).
pub(super) async fn learn_climate(
    State(hub): HubState,
    Path(id): Path<String>,
) -> Result<Json<LearnStatus>, HttpError> {
    Ok(Json(hub.learn_climate_zone(&id).await?))
}

/// `GET /climate/zones/{id}/decisions?limit=` — the recent decisions from memory, then older
/// rows from history; `limit` is 50 by default and 500 at most.
pub(super) async fn climate_decisions(
    State(hub): HubState,
    Path(id): Path<String>,
    RawQuery(q): RawQuery,
) -> Result<Json<DecisionLog>, HttpError> {
    let params = parse_query(q.as_deref());
    let limit = match get_one(&params, "limit") {
        Some(text) => text.parse::<usize>().map_err(|_| bad_request())?,
        None => 50,
    };
    Ok(Json(hub.climate_decision_log(&id, limit.min(500)).await?))
}
