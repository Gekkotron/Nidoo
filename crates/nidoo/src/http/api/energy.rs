//! Energy reports: the cost of the grid energy over a range.

use axum::Json;
use axum::extract::{RawQuery, State};
use chrono::NaiveDate;
use nidoo_api::{CostPer, EnergyCost};

use crate::history::cost::{check_range, energy_cost};
use crate::history::query::local_date;

use super::{HttpError, HubState, bad_request, get_one, now_micros, parse_query, require_history};

/// A required `YYYY-MM-DD` parameter.
fn date_param(params: &[(String, String)], name: &str) -> Result<NaiveDate, HttpError> {
    get_one(params, name)
        .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
        .ok_or_else(bad_request)
}

/// `GET /energy/cost?from=YYYY-MM-DD&to=YYYY-MM-DD[&per=day|month]` — what the grid energy
/// cost over the house-local days `from..=to` (`to` capped at today), per month by default.
/// 400 for a bad, reversed, future or over-400-day range, 503 without `[history] url`.
pub(super) async fn energy_cost_report(
    State(hub): HubState,
    RawQuery(q): RawQuery,
) -> Result<Json<EnergyCost>, HttpError> {
    let params = parse_query(q.as_deref());
    let from = date_param(&params, "from")?;
    let to = date_param(&params, "to")?;
    let per = match get_one(&params, "per") {
        None => CostPer::default(),
        Some(p) => CostPer::parse(p).ok_or_else(bad_request)?,
    };
    let now = now_micros();
    let today = local_date(hub.zone(), now);
    check_range(from, to, today)?;
    let history = require_history(&hub)?;
    let settings = hub.home_settings();
    Ok(Json(
        energy_cost(
            history,
            &hub.grid_counters(),
            &hub.solar_counters(),
            &hub.off_peak_history(),
            settings.price_periods(),
            settings.currency.as_deref(),
            from,
            to,
            per,
            now,
        )
        .await?,
    ))
}
