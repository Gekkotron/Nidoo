//! History: series, fields, daily totals, extent, today, the grid day and the last change.

use axum::Json;
use axum::extract::{RawQuery, State};
use nidoo_api::{
    DailyPer, EnergyKind, GridDay, HistoryDaily, HistoryExtent, HistoryFields, HistoryRange,
    HistorySeries, HistoryToday, LastChange,
};

use crate::history::query as history_query;
use crate::history::window::{DateWindow, WindowUse, check_limits, parse_window};

use super::{
    HttpError, HubState, bad_request, get_many, get_one, now_micros, parse_query, require_history,
};

/// The date window of a history request, when it has one: `from` and `to` (and an optional
/// `upto`), which may not be combined with the preset parameter `preset` (`range` or `days`).
fn window_param(
    params: &[(String, String)],
    preset: &str,
) -> Result<Option<DateWindow>, HttpError> {
    let window = parse_window(
        get_one(params, "from"),
        get_one(params, "to"),
        get_one(params, "upto"),
    )?;
    match (&window, get_one(params, preset)) {
        (Some(_), Some(_)) | (None, None) => Err(bad_request()),
        _ => Ok(window),
    }
}

/// `GET /history/series?entity=&range=` or `&from=&to=[&upto=]` — exactly one of a preset
/// range or a house-local date window; 400 for neither, both, or a bad value, 503 without
/// history, 404 for an entity that was never recorded.
pub(super) async fn history_series(
    State(hub): HubState,
    RawQuery(q): RawQuery,
) -> Result<Json<HistorySeries>, HttpError> {
    let params = parse_query(q.as_deref());
    let entity = get_one(&params, "entity").ok_or_else(bad_request)?;
    let window = window_param(&params, "range")?;
    if let Some(w) = &window {
        check_limits(w, WindowUse::Series)?;
        let history = require_history(&hub)?;
        return Ok(Json(
            history_query::series_window(history, entity, w, now_micros()).await?,
        ));
    }
    let range = get_one(&params, "range")
        .and_then(HistoryRange::parse)
        .ok_or_else(bad_request)?;
    let history = require_history(&hub)?;
    Ok(Json(
        history_query::series(history, entity, range, now_micros()).await?,
    ))
}

/// `GET /history/fields?entity=&range=` or `&from=&to=[&upto=]` — every value of the entity
/// over a preset range or a date window, one track each; 400 for neither, both, or a bad
/// value, 404 for an unknown or never recorded entity, 503 without history.
pub(super) async fn history_fields(
    State(hub): HubState,
    RawQuery(q): RawQuery,
) -> Result<Json<HistoryFields>, HttpError> {
    let params = parse_query(q.as_deref());
    let id = get_one(&params, "entity").ok_or_else(bad_request)?;
    let window = window_param(&params, "range")?;
    if let Some(w) = &window {
        check_limits(w, WindowUse::Fields)?;
        let history = require_history(&hub)?;
        let entity = hub.entity_for_history(id)?;
        return Ok(Json(
            history_query::fields_window(history, &entity, w, now_micros()).await?,
        ));
    }
    let range = get_one(&params, "range")
        .and_then(HistoryRange::parse)
        .ok_or_else(bad_request)?;
    let history = require_history(&hub)?;
    let entity = hub.entity_for_history(id)?;
    Ok(Json(
        history_query::fields(history, &entity, range, now_micros()).await?,
    ))
}

/// `GET /history/daily?entity=&kind=&days=` or `&from=&to=[&per=][&upto=]` — `days` must be
/// 7, 30 or 365; `kind` is counter or power. A window is bucketed `per` hour, day (the
/// default) or month; `per` without a window is a 400.
pub(super) async fn history_daily(
    State(hub): HubState,
    RawQuery(q): RawQuery,
) -> Result<Json<HistoryDaily>, HttpError> {
    let params = parse_query(q.as_deref());
    let entity = get_one(&params, "entity").ok_or_else(bad_request)?;
    let window = window_param(&params, "days")?;
    let per = match get_one(&params, "per") {
        None => None,
        Some(s) => Some(DailyPer::parse(s).ok_or_else(bad_request)?),
    };
    if let Some(w) = &window {
        let per = per.unwrap_or(DailyPer::Day);
        let kind = get_one(&params, "kind")
            .and_then(EnergyKind::parse)
            .ok_or_else(bad_request)?;
        check_limits(w, WindowUse::Daily(per))?;
        let history = require_history(&hub)?;
        return Ok(Json(
            history_query::daily_window(history, entity, w, per, kind, now_micros()).await?,
        ));
    }
    if per.is_some() {
        return Err(bad_request());
    }
    let days: u32 = get_one(&params, "days")
        .and_then(|s| s.parse().ok())
        .ok_or_else(bad_request)?;
    if !matches!(days, 7 | 30 | 365) {
        return Err(bad_request());
    }
    let kind = get_one(&params, "kind")
        .and_then(EnergyKind::parse)
        .ok_or_else(bad_request)?;
    let history = require_history(&hub)?;
    Ok(Json(
        history_query::daily(history, entity, days, kind, now_micros()).await?,
    ))
}

/// `GET /history/extent?entity=` — the first recorded day of the entity and the house's
/// today, to bound a period picker; 400 without an entity, 404 never recorded, 503 without
/// history.
pub(super) async fn history_extent(
    State(hub): HubState,
    RawQuery(q): RawQuery,
) -> Result<Json<HistoryExtent>, HttpError> {
    let params = parse_query(q.as_deref());
    let entity = get_one(&params, "entity").ok_or_else(bad_request)?;
    let history = require_history(&hub)?;
    Ok(Json(
        history_query::extent(history, entity, now_micros()).await?,
    ))
}

/// `GET /history/today?entity=&kind=` — kWh since local midnight for the current day.
pub(super) async fn history_today(
    State(hub): HubState,
    RawQuery(q): RawQuery,
) -> Result<Json<HistoryToday>, HttpError> {
    let params = parse_query(q.as_deref());
    let entity = get_one(&params, "entity").ok_or_else(bad_request)?;
    let kind = get_one(&params, "kind")
        .and_then(EnergyKind::parse)
        .ok_or_else(bad_request)?;
    let history = require_history(&hub)?;
    Ok(Json(
        history_query::today(history, entity, kind, now_micros()).await?,
    ))
}

/// `GET /history/grid_day?date=YYYY-MM-DD` — what crossed the grid meter that house-local day,
/// today when `date` is absent.
pub(super) async fn history_grid_day(
    State(hub): HubState,
    RawQuery(q): RawQuery,
) -> Result<Json<GridDay>, HttpError> {
    let params = parse_query(q.as_deref());
    let date = match get_one(&params, "date") {
        None => None,
        Some(d) => {
            Some(chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").map_err(|_| bad_request())?)
        }
    };
    let history = require_history(&hub)?;
    let settings = hub.home_settings();
    Ok(Json(
        history_query::grid_day(
            history,
            &hub.grid_counters(),
            &hub.off_peak_history(),
            settings.off_peak_device.as_ref(),
            settings.price_periods(),
            settings.currency.as_deref(),
            date,
            now_micros(),
        )
        .await?,
    ))
}

/// `GET /history/last_change?entity=...&entity=...` — 1 to 50 ids, in request order.
pub(super) async fn history_last_change(
    State(hub): HubState,
    RawQuery(q): RawQuery,
) -> Result<Json<LastChange>, HttpError> {
    let params = parse_query(q.as_deref());
    let ids: Vec<String> = get_many(&params, "entity")
        .into_iter()
        .map(str::to_owned)
        .collect();
    if ids.is_empty() {
        return Err(bad_request());
    }
    let history = require_history(&hub)?;
    Ok(Json(history_query::last_change(history, &ids).await?))
}
