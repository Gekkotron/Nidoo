//! The climate nodes: a hold or eco on each zone until an end time.

use std::sync::Arc;

use nidoo_api::StepOutcome;
use nidoo_core::flow::climate::until_after;
use nidoo_core::flow::{ClimateEcoParams, ClimateHoldParams, ClimateSetpoint};

use crate::flows::schedule::Now;
use crate::hub::{Hub, HubError};

/// The end of a climate step at engine time `now`: `minutes` from now, or the next local `until`
/// time, as Unix seconds.
fn climate_end(
    hub: &Hub,
    at: chrono::DateTime<chrono::Utc>,
    minutes: Option<u32>,
    until: Option<&str>,
) -> Result<u64, String> {
    match (minutes, until) {
        (Some(minutes), None) => Ok(at.timestamp().max(0) as u64 + u64::from(minutes) * 60),
        (None, Some(hhmm)) => until_after(&at.with_timezone(&hub.zone()), hhmm)
            .map(|end| end.timestamp().max(0) as u64)
            .ok_or_else(|| format!("bad time `{hhmm}`")),
        _ => Err("give exactly one of minutes and until".to_owned()),
    }
}

/// The local `HH:MM` of Unix time `end`, for a step's detail.
fn climate_clock(hub: &Hub, end: u64) -> String {
    let at = chrono::DateTime::from_timestamp(end as i64, 0).unwrap_or_default();
    at.with_timezone(&hub.zone()).format("%H:%M").to_string()
}

/// The outcome of a climate step over several zones: every zone was tried, in list order, and
/// the ones that worked stay applied.
fn climate_outcome(done: Vec<String>, failed: Vec<String>) -> (StepOutcome, String, Vec<String>) {
    if failed.is_empty() {
        (StepOutcome::Ok, done.join(", "), Vec::new())
    } else {
        (StepOutcome::Failed, failed.join("; "), Vec::new())
    }
}

/// `climate.hold`: an override on each zone until the end, the way a person's boost is.
pub(super) async fn climate_hold(
    hub: &Arc<Hub>,
    now: &Now,
    params: &ClimateHoldParams,
) -> (StepOutcome, String, Vec<String>) {
    let fail = |detail: String| (StepOutcome::Failed, detail, Vec::new());
    let at = now();
    let end = match climate_end(hub, at, params.minutes, params.until.as_deref()) {
        Ok(end) => end,
        Err(err) => return fail(err),
    };
    let mode = match params.mode.as_deref() {
        None => None,
        Some("heat") => Some(nidoo_climate::doc::Mode::Heat),
        Some("cool") => Some(nidoo_climate::doc::Mode::Cool),
        Some(other) => return fail(format!("unknown mode `{other}`")),
    };
    let (setpoint, label) = match params.setpoint {
        ClimateSetpoint::Temp(t) => (nidoo_climate::doc::Setpoint::Temp(t), format!("{t} °C")),
        ClimateSetpoint::Off => (nidoo_climate::doc::Setpoint::Off, "off".to_owned()),
    };
    let request = nidoo_climate::view::OverrideRequest {
        setpoint: Some(setpoint),
        mode,
        until: Some(end),
        ..Default::default()
    };
    let at = at.timestamp().max(0) as u64;
    let (mut done, mut failed) = (Vec::new(), Vec::new());
    for zone in &params.zones {
        let result = match request.clone().into_override(at) {
            Ok(ov) => hub.set_climate_override(zone, ov).await,
            Err(why) => Err(HubError::Rejected(why)),
        };
        match result {
            Ok(()) => done.push(format!("{zone} {label} until {}", climate_clock(hub, end))),
            Err(err) => failed.push(format!("{zone}: {err}")),
        }
    }
    climate_outcome(done, failed)
}

/// `climate.eco`: each zone in eco until the end.
pub(super) async fn climate_eco(
    hub: &Arc<Hub>,
    now: &Now,
    params: &ClimateEcoParams,
) -> (StepOutcome, String, Vec<String>) {
    let at = now();
    let end = match climate_end(hub, at, params.minutes, params.until.as_deref()) {
        Ok(end) => end,
        Err(err) => return (StepOutcome::Failed, err, Vec::new()),
    };
    let at = at.timestamp().max(0) as u64;
    let (mut done, mut failed) = (Vec::new(), Vec::new());
    for zone in &params.zones {
        let result = match (nidoo_climate::view::RoomEcoRequest { until: end }).into_room_eco(at) {
            Ok(eco) => hub.set_climate_eco(zone, eco).await,
            Err(why) => Err(HubError::Rejected(why)),
        };
        match result {
            Ok(()) => done.push(format!("{zone} eco until {}", climate_clock(hub, end))),
            Err(err) => failed.push(format!("{zone}: {err}")),
        }
    }
    climate_outcome(done, failed)
}
