//! Reading a temperature: a room's thermometer or the outdoor one.

use super::{Plan, Request, answer, pick_room, say};
use crate::house::House;
use crate::reply::{dans, place, temp, temp_in};
use crate::view::Trace;
use nidoo_api::EntityView;
use nidoo_core::flow::Lang;
use nidoo_core::model::{EntityCategory, Kind, StateValue};

/// The value of a numeric sensor.
fn sensor_value(e: &EntityView) -> Option<f64> {
    match e.state.value {
        StateValue::Number(n) => Some(n),
        _ => None,
    }
}

/// The area's thermometer by the climate engine's rule: a primary temperature sensor of the
/// area, not a group, not the outdoor sensor, not part of a climate device; the smallest id.
fn thermometer<'a>(house: &House<'a>, area: &str) -> Option<&'a EntityView> {
    let climate_devices: Vec<&str> = house
        .entities
        .iter()
        .filter(|e| e.kind == Kind::Climate && e.area == area)
        .filter_map(|e| e.device_id.as_deref())
        .collect();
    house
        .entities
        .iter()
        .filter(|e| {
            e.kind == Kind::Sensor
                && e.area == area
                && e.device_class.as_deref() == Some("temperature")
                && e.category == EntityCategory::Primary
                && !e.id.starts_with("group_")
                && house.outdoor_entity != Some(e.id.as_str())
                && e.device_id
                    .as_deref()
                    .is_none_or(|d| !climate_devices.contains(&d))
        })
        .min_by(|a, b| a.id.cmp(&b.id))
}

/// A room's temperature and its age in seconds: the zone's reading, else its thermometer.
fn room_reading(house: &House, area: &str) -> Option<(f64, Option<u64>, String)> {
    if let Some(zone) = house.zone(area)
        && let Some(reading) = zone.reading
    {
        return Some((reading, zone.reading_age_s, format!("zone {area}")));
    }
    let sensor = thermometer(house, area)?;
    let value = sensor_value(sensor)?;
    let age = sensor
        .state
        .last_update
        .map(|t| house.now.saturating_sub(t));
    Some((value, age, sensor.id.clone()))
}

/// ", mesuré il y a 3 h" when the reading is older than the house's stale limit.
fn age_note(age_s: Option<u64>, house: &House) -> String {
    match age_s {
        Some(age) if age > u64::from(house.stale_after_min) * 60 => {
            let (h, m) = (age / 3600, (age % 3600) / 60);
            if house.lang == Lang::En {
                let ago = match (h, m) {
                    (0, m) => format!("{m} min"),
                    (h, _) if h >= 48 => format!("{} days", h / 24),
                    (h, 0) => format!("{h} h"),
                    (h, m) => format!("{h} h {m} min"),
                };
                return format!(", measured {ago} ago");
            }
            let ago = match (h, m) {
                (0, m) => format!("{m} min"),
                (h, _) if h >= 48 => format!("{} j", h / 24),
                (h, 0) => format!("{h} h"),
                (h, m) => format!("{h} h {m:02}"),
            };
            format!(", mesuré il y a {ago}")
        }
        _ => String::new(),
    }
}

pub(super) fn read_temp(req: &Request, room: &[String], outdoor: bool, house: &House) -> Plan {
    let mut trace = Trace {
        intent: Some("read_temp".into()),
        ..Default::default()
    };
    if outdoor {
        let id = house.outdoor_entity.unwrap_or("weather_temperature");
        trace.entities = vec![id.to_string()];
        let reading = house.entity(id).and_then(|e| {
            let age = e.state.last_update.map(|t| house.now.saturating_sub(t));
            sensor_value(e).map(|v| (v, age))
        });
        return match reading {
            Some((value, age)) => answer(
                match house.lang {
                    Lang::Fr => {
                        format!("Il fait {} dehors{}.", temp(value), age_note(age, house))
                    }
                    Lang::En => format!(
                        "It's {} outside{}.",
                        temp_in(value, house.lang),
                        age_note(age, house)
                    ),
                },
                trace,
            ),
            None => answer(
                say(
                    house,
                    "Pas de température extérieure.",
                    "No outdoor temperature.",
                ),
                trace,
            ),
        };
    }
    let candidates: Vec<String> = house
        .areas
        .iter()
        .filter(|a| room_reading(house, &a.id).is_some())
        .map(|a| a.id.clone())
        .collect();
    let none = say(
        house,
        "Pas de thermomètre dans la maison.",
        "No thermometer in the house.",
    );
    let (area, how) = match pick_room(req, room, &candidates, none, house) {
        Ok(found) => found,
        Err(plan) => return (*plan).with_trace(trace),
    };
    let name = house.area_name(&area).to_string();
    trace.room = Some(area.clone());
    trace.room_how = Some(how);
    match room_reading(house, &area) {
        Some((value, age, source)) => {
            trace.entities = vec![source];
            trace.value = Some(temp(value));
            answer(
                format!(
                    "{} {} {}{}.",
                    say(house, "Il fait", "It's"),
                    temp_in(value, house.lang),
                    place(&name, house.lang),
                    age_note(age, house)
                ),
                trace,
            )
        }
        None => answer(
            match house.lang {
                Lang::Fr => format!("Pas de thermomètre {}.", dans(&name)),
                Lang::En => format!("No thermometer {}.", place(&name, house.lang)),
            },
            trace,
        ),
    }
}
