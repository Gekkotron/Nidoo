//! Setting a temperature: setpoints, warmer or colder, and heating questions.

use super::{Action, Done, Plan, Request, answer, ask_room, pick_room, say};
use crate::house::House;
use crate::intent::{Change, Intent, LITTLE};
use crate::reply::{dans, de, le, number, number_in, place, temp, temp_in, the};
use crate::room::{RoomMatch, resolve_room};
use crate::view::Trace;
use nidoo_climate::doc::{Setpoint, ZoneState};
use nidoo_climate::view::ZoneView;
use nidoo_core::flow::Lang;

/// The most a setpoint may differ from the room's reading before the assistant asks.
pub const MAX_FROM_READING: f64 = 3.0;

/// The step when no device says.
const DEFAULT_STEP: f64 = 0.5;

/// The zone's step and range over its climate devices: the coarsest step and the narrowest
/// range.
fn zone_limits(zone: &ZoneView, house: &House) -> (f64, Option<f64>, Option<f64>) {
    let caps = zone
        .entities
        .iter()
        .filter_map(|id| house.entity(id))
        .map(|e| &e.capabilities);
    let (mut step, mut min, mut max): (Option<f64>, Option<f64>, Option<f64>) = (None, None, None);
    for c in caps {
        if let Some(s) = c.temp_step.filter(|s| *s > 0.0) {
            step = Some(step.map_or(s, |x| x.max(s)));
        }
        if let Some(m) = c.min_temp {
            min = Some(min.map_or(m, |x| x.max(m)));
        }
        if let Some(m) = c.max_temp {
            max = Some(max.map_or(m, |x| x.min(m)));
        }
    }
    (step.unwrap_or(DEFAULT_STEP), min, max)
}

/// Down or up to the step; a value already on it (within float noise) stays.
fn round_down(value: f64, step: f64) -> f64 {
    clean((value / step + 1e-9).floor() * step)
}

fn round_up(value: f64, step: f64) -> f64 {
    clean((value / step - 1e-9).ceil() * step)
}

fn clean(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn round_to(value: f64, step: f64) -> f64 {
    ((value / step).round() * step * 100.0).round() / 100.0
}

/// An example sentence for a room: "mets le salon à 19", "set the Kitchen to 19".
fn example_for(name: &str, lang: Lang) -> String {
    match lang {
        Lang::Fr => format!("mets {} à 19", le(name).to_lowercase()),
        Lang::En => format!("set {} to 19", the(name)),
    }
}

/// `why`, then asks for a temperature with an example: "…: tell me a temperature, for
/// example "set the Kitchen to 19"."
fn ask_value_after(why: &str, name: &str, lang: Lang) -> String {
    match lang {
        Lang::Fr => format!(
            "{why} : dis-moi une température, par exemple « {} ».",
            example_for(name, lang)
        ),
        Lang::En => format!(
            "{why}: tell me a temperature, for example \"{}\".",
            example_for(name, lang)
        ),
    }
}

fn ask_value(name: &str, lang: Lang) -> String {
    match lang {
        Lang::Fr => format!(
            "Dis-moi une température, par exemple « {} ».",
            example_for(name, lang)
        ),
        Lang::En => format!(
            "Tell me a temperature, for example \"{}\".",
            example_for(name, lang)
        ),
    }
}

/// The active zones' ids, in the house's room order.
fn active_zones(house: &House) -> Vec<String> {
    house
        .areas
        .iter()
        .filter(|a| {
            house
                .zones
                .iter()
                .any(|z| z.zone == a.id && z.settings.state == ZoneState::Active && !z.orphan)
        })
        .map(|a| a.id.clone())
        .collect()
}

/// The zone of the heating request, or the answer that says why there is none.
fn pick_zone<'a>(
    req: &Request,
    room: &[String],
    house: &House<'a>,
    trace: &mut Trace,
) -> Result<(&'a ZoneView, String), Box<Plan>> {
    let none = say(
        house,
        "Aucun chauffage piloté n'est actif.",
        "No controlled heating is active.",
    );
    let (area, how) = match pick_room(req, room, &active_zones(house), none, house) {
        Ok(found) => found,
        Err(plan) => return Err(Box::new((*plan).with_trace(trace.clone()))),
    };
    let name = house.area_name(&area).to_string();
    trace.room = Some(area.clone());
    trace.room_how = Some(how);
    let Some(zone) = house.zones.iter().find(|z| z.zone == area && !z.orphan) else {
        return Err(Box::new(answer(
            match house.lang {
                Lang::Fr => format!("Pas de chauffage piloté {}.", dans(&name)),
                Lang::En => format!("No controlled heating {}.", place(&name, house.lang)),
            },
            trace.clone(),
        )));
    };
    if zone.settings.state != ZoneState::Active {
        return Err(Box::new(answer(
            match house.lang {
                Lang::Fr => format!("Le chauffage {} n'est pas encore actif.", de(&name)),
                Lang::En => format!("The heating {} isn't active yet.", place(&name, house.lang)),
            },
            trace.clone(),
        )));
    }
    trace.entities = zone.entities.clone();
    Ok((zone, name))
}

pub(super) fn heating_no_value(req: &Request, room: &[String], house: &House) -> Plan {
    let mut trace = Trace {
        intent: Some("heating_no_value".into()),
        ..Default::default()
    };
    let name = match resolve_room(house, room) {
        RoomMatch::One(area) => house.area_name(&area).to_string(),
        _ => req
            .area
            .clone()
            .or_else(|| active_zones(house).into_iter().next())
            .map_or(say(house, "la pièce", "room"), |a| {
                house.area_name(&a).to_string()
            }),
    };
    trace.room = Some(name.clone());
    answer(ask_value(&name, house.lang), trace)
}

/// What a zone's units are really set to.
#[derive(Clone, Debug, PartialEq)]
enum RealSetpoint {
    Temp(f64),
    /// The units disagree: the distinct values, ascending.
    Differ(Vec<f64>),
    Off,
    Unknown,
}

/// A held unit counts at its own setpoint, any other at the zone's decided setpoint (not the
/// unit's target, which carries the thermometer correction). No unit listed: the zone's.
fn real_setpoint(zone: &ZoneView) -> RealSetpoint {
    let Some(decision) = zone.decision.as_ref() else {
        return RealSetpoint::Unknown;
    };
    let zone_temp = match decision.setpoint {
        Some(Setpoint::Temp(t)) => Some(t),
        _ => None,
    };
    let zone_value = match zone_temp {
        Some(t) => RealSetpoint::Temp(t),
        None if decision.setpoint == Some(Setpoint::Off) => RealSetpoint::Off,
        None => RealSetpoint::Unknown,
    };
    if decision.entities.is_empty() {
        return zone_value;
    }
    let mut values: Vec<f64> = Vec::new();
    for target in decision.entities.values() {
        let value = if target.held {
            if target.mode == "off" {
                return RealSetpoint::Off;
            }
            match target.setpoint {
                Some(t) => t,
                None => return RealSetpoint::Off,
            }
        } else {
            match zone_value {
                RealSetpoint::Temp(t) => t,
                ref other => return other.clone(),
            }
        };
        if !values.iter().any(|v| (v - value).abs() < 0.01) {
            values.push(value);
        }
    }
    values.sort_by(f64::total_cmp);
    match values.as_slice() {
        [only] => RealSetpoint::Temp(*only),
        _ => RealSetpoint::Differ(values),
    }
}

/// "j'ai froid": a small step for the named room, else for the satellite's room when it has
/// active heating; a satellite in a room without asks which room. Typed with no room: as
/// "monte un peu le chauffage" (the only heated room, else a question).
pub(super) fn feel(req: &Request, warmer: bool, room: &[String], house: &House) -> Plan {
    let change = Change::Relative(if warmer { LITTLE } else { -LITTLE });
    let mut next = req.clone();
    next.intent = Intent::SetTemp {
        change,
        room: room.to_vec(),
    };
    if next.area.is_none()
        && room.is_empty()
        && let Some(heard) = &req.speaker_room
    {
        let zones = active_zones(house);
        if zones.contains(heard) {
            next.area = Some(heard.clone());
        } else if !zones.is_empty() {
            let trace = Trace {
                intent: Some("set_temp".into()),
                ..Default::default()
            };
            return ask_room(&next, &zones, house, trace);
        }
    }
    set_temp(&next, change, room, house)
}

pub(super) fn set_temp(req: &Request, change: Change, room: &[String], house: &House) -> Plan {
    let mut trace = Trace {
        intent: Some("set_temp".into()),
        ..Default::default()
    };
    let (zone, name) = match pick_zone(req, room, house, &mut trace) {
        Ok(found) => found,
        Err(plan) => return *plan,
    };
    let real = real_setpoint(zone);
    let from = match real {
        RealSetpoint::Temp(t) => Some(t),
        _ => None,
    };
    let wanted = match change {
        Change::Absolute(t) => {
            trace.value = Some(temp(t));
            t
        }
        Change::Relative(delta) => {
            let base = match real {
                RealSetpoint::Temp(t) => t,
                RealSetpoint::Differ(values) => {
                    let lang = house.lang;
                    let shown = match values.split_last() {
                        Some((last, rest)) if !rest.is_empty() => format!(
                            "{} {} {}",
                            rest.iter()
                                .map(|v| number_in(*v, lang))
                                .collect::<Vec<_>>()
                                .join(", "),
                            say(house, "et", "and"),
                            temp_in(*last, lang)
                        ),
                        _ => String::new(),
                    };
                    let why = match lang {
                        Lang::Fr => format!(
                            "Les appareils {} ont des consignes différentes ({shown})",
                            de(&name)
                        ),
                        Lang::En => format!(
                            "The devices {} have different setpoints ({shown})",
                            place(&name, lang)
                        ),
                    };
                    return answer(ask_value_after(&why, &name, lang), trace);
                }
                RealSetpoint::Off | RealSetpoint::Unknown => {
                    let why = match (real == RealSetpoint::Off, house.lang) {
                        (true, Lang::Fr) => format!("Le chauffage {} est sur arrêt", de(&name)),
                        (false, Lang::Fr) => {
                            format!("Je ne connais pas la consigne {}", de(&name))
                        }
                        (true, Lang::En) => {
                            format!("The heating {} is off", place(&name, house.lang))
                        }
                        (false, Lang::En) => {
                            format!("I don't know the setpoint {}", place(&name, house.lang))
                        }
                    };
                    return answer(ask_value_after(&why, &name, house.lang), trace);
                }
            };
            let sign = if delta < 0.0 { "−" } else { "+" };
            // A step starts from the room's reading when that is already past the setpoint.
            let fresh_reading = zone.reading.filter(|_| {
                zone.reading_age_s
                    .is_none_or(|a| a <= u64::from(house.stale_after_min) * 60)
            });
            let past = fresh_reading.filter(|r| if delta < 0.0 { *r < base } else { *r > base });
            let (start, lead) = match past {
                Some(r) => {
                    let cmp = if delta < 0.0 { "<" } else { ">" };
                    (
                        r,
                        format!("mesure {} {cmp} consigne {} : ", number(r), number(base)),
                    )
                }
                None => (base, String::new()),
            };
            let t = start + delta;
            trace.value = Some(format!(
                "{lead}{} {sign} {} = {}",
                number(start),
                number(delta.abs()),
                temp(t)
            ));
            t
        }
    };
    let (step, min, max) = zone_limits(zone, house);
    // A change rounds towards itself, so a step never rounds back to the setpoint it left.
    let target = match change {
        Change::Relative(delta) if delta < 0.0 => round_down(wanted, step),
        Change::Relative(_) => round_up(wanted, step),
        Change::Absolute(_) => round_to(wanted, step),
    };
    if target != round_to(wanted, 0.01) {
        let shown = trace.value.take().unwrap_or_default();
        trace.value = Some(format!(
            "{shown} → {} (pas de {})",
            temp(target),
            number(step)
        ));
    }
    if min.is_some_and(|m| target < m) || max.is_some_and(|m| target > m) {
        let range = match (min, max) {
            (Some(lo), Some(hi)) => format!("de {} à {}", number(lo), temp(hi)),
            (Some(lo), None) => format!("à partir de {}", temp(lo)),
            (None, Some(hi)) => format!("jusqu'à {}", temp(hi)),
            (None, None) => unreachable!(),
        };
        trace.gate = Some(format!("hors des limites de l'appareil ({range})"));
        let reply = match house.lang {
            Lang::Fr => format!(
                "Le chauffage {} accepte {range} : {} est hors limites.",
                de(&name),
                temp(target)
            ),
            Lang::En => {
                let lang = house.lang;
                let range = match (min, max) {
                    (Some(lo), Some(hi)) => {
                        format!("{} to {}", number_in(lo, lang), temp_in(hi, lang))
                    }
                    (Some(lo), None) => format!("from {}", temp_in(lo, lang)),
                    (None, Some(hi)) => format!("up to {}", temp_in(hi, lang)),
                    (None, None) => unreachable!(),
                };
                format!(
                    "The heating {} accepts {range}: {} is out of range.",
                    place(&name, lang),
                    temp_in(target, lang)
                )
            }
        };
        return answer(reply, trace);
    }
    let in_range = (house.range.min..=house.range.max).contains(&target);
    let near_reading = zone
        .reading
        .is_none_or(|r| (target - r).abs() <= MAX_FROM_READING);
    let range = format!("{}–{}", number(house.range.min), temp(house.range.max));
    if !(in_range && near_reading) && !req.confirmed {
        trace.gate = Some(if in_range {
            format!(
                "à plus de {} de la mesure ({}) : demander",
                temp(MAX_FROM_READING),
                temp(zone.reading.unwrap_or_default())
            )
        } else {
            format!("hors de {range} : demander")
        });
        // A yes applies exactly the value asked about, even if the schedule moves meanwhile.
        let mut request = req.clone();
        request.area = Some(zone.zone.clone());
        request.intent = Intent::SetTemp {
            change: Change::Absolute(target),
            room: Vec::new(),
        };
        return Plan::Confirm {
            question: match house.lang {
                Lang::Fr => format!("Passer {} à {} ?", le(&name), temp(target)),
                Lang::En => format!(
                    "Set the heating {} to {}?",
                    place(&name, house.lang),
                    temp_in(target, house.lang)
                ),
            },
            request,
            trace,
        };
    }
    trace.gate = Some(if req.confirmed {
        "confirmé".into()
    } else {
        format!("dans {range}, près de la mesure : ok")
    });
    Plan::Act {
        actions: vec![Action::Setpoint {
            zone: zone.zone.clone(),
            setpoint: target,
        }],
        done: Done::Setpoint {
            zone: zone.zone.clone(),
            from,
            to: target,
        },
        trace,
    }
}
