//! Speaker volume and mute, by room.

use super::{Action, Done, Plan, Request, answer, pick_room, say};
use crate::house::House;
use crate::intent::Change;
use crate::reply::{dans, number, place};
use crate::view::Trace;
use nidoo_api::EntityView;
use nidoo_core::flow::Lang;
use nidoo_core::model::{Command, EntityCategory, Kind, StateValue};

/// A room's speaker controls marked `device_class` (`volume` numbers, `mute` switches), every
/// room's when `area` is `None`.
fn speaker_controls<'a>(class: &str, area: Option<&str>, house: &House<'a>) -> Vec<&'a EntityView> {
    // Not `commandable`: a satellite's Mute is folded into its Music volume (`part_of`).
    let usable = |e: &EntityView| {
        e.category == EntityCategory::Primary
            && e.enabled_by_default
            && !e.id.starts_with("group_")
            && !e.id.starts_with("virtual_")
    };
    let kind = if class == "volume" {
        Kind::Number
    } else {
        Kind::Switch
    };
    house
        .entities
        .iter()
        .filter(|e| {
            e.kind == kind
                && e.device_class.as_deref() == Some(class)
                && usable(e)
                && area.is_none_or(|a| speaker_area(e, house) == a)
        })
        .collect()
}

/// A speaker control's room: a folded one (a satellite's Mute) is in the room of the Music
/// volume it is folded into, which is where the satellite's room is set.
fn speaker_area(e: &EntityView, house: &House) -> String {
    e.part_of
        .as_deref()
        .and_then(|parent| house.entity(parent))
        .map_or_else(|| e.area.clone(), |parent| parent.area.clone())
}

/// The room a volume or mute request is for: answered, else named, else the speaker's, else
/// the only room with such a control, else a question.
pub(super) fn speaker_room(
    req: &Request,
    room: &[String],
    class: &str,
    house: &House,
) -> Result<(String, String), Box<Plan>> {
    if req.area.is_none()
        && room.is_empty()
        && let Some(heard) = &req.speaker_room
    {
        return Ok((heard.clone(), "pièce du satellite".into()));
    }
    let controls = speaker_controls(class, None, house);
    let candidates: Vec<String> = house
        .areas
        .iter()
        .filter(|a| controls.iter().any(|c| speaker_area(c, house) == a.id))
        .map(|a| a.id.clone())
        .collect();
    pick_room(
        req,
        room,
        &candidates,
        say(house, "Il n'y a pas d'enceinte.", "There's no speaker."),
        house,
    )
}

/// "No speakers in the Kitchen."
fn no_speaker_in(area_name: &str, house: &House) -> String {
    match house.lang {
        Lang::Fr => format!("Pas d'enceinte {}.", dans(area_name)),
        Lang::En => format!("No speakers {}.", place(area_name, house.lang)),
    }
}

pub(super) fn volume(req: &Request, change: Change, room: &[String], house: &House) -> Plan {
    let mut trace = Trace {
        intent: Some("volume".into()),
        ..Default::default()
    };
    let (area, how) = match speaker_room(req, room, "volume", house) {
        Ok(found) => found,
        Err(plan) => return (*plan).with_trace(trace),
    };
    trace.room = Some(area.clone());
    trace.room_how = Some(how);
    let controls = speaker_controls("volume", Some(&area), house);
    if controls.is_empty() {
        return answer(no_speaker_in(house.area_name(&area), house), trace);
    }
    let levels: Vec<(&EntityView, f64)> = controls
        .iter()
        .filter_map(|c| {
            let level = match change {
                Change::Absolute(v) => v,
                Change::Relative(step) => match c.state.value {
                    StateValue::Number(now) => now + step,
                    _ => return None,
                },
            };
            Some((*c, level.round().clamp(0.0, 100.0)))
        })
        .collect();
    if levels.is_empty() {
        return answer(
            say(
                house,
                "Je ne connais pas le volume actuel.",
                "I don't know the current volume.",
            ),
            trace,
        );
    }
    trace.entities = levels.iter().map(|(c, _)| c.id.clone()).collect();
    trace.value = Some(format!("{} %", number(levels[0].1)));
    Plan::Act {
        actions: levels
            .iter()
            .map(|(c, level)| Action::Speaker {
                entity: c.id.clone(),
                command: Command::SetNumber { value: *level },
            })
            .collect(),
        done: Done::Volume {
            area,
            level: Some(levels[0].1 as u8),
        },
        trace,
    }
}

pub(super) fn mute(req: &Request, on: bool, room: &[String], house: &House) -> Plan {
    let mut trace = Trace {
        intent: Some("mute".into()),
        ..Default::default()
    };
    let (area, how) = match speaker_room(req, room, "mute", house) {
        Ok(found) => found,
        Err(plan) => return (*plan).with_trace(trace),
    };
    trace.room = Some(area.clone());
    trace.room_how = Some(how);
    let controls = speaker_controls("mute", Some(&area), house);
    if controls.is_empty() {
        return answer(no_speaker_in(house.area_name(&area), house), trace);
    }
    trace.entities = controls.iter().map(|c| c.id.clone()).collect();
    let command = if on {
        Command::TurnOn {
            brightness: None,
            color: None,
            effect: None,
            color_temp: None,
        }
    } else {
        Command::TurnOff
    };
    Plan::Act {
        actions: controls
            .iter()
            .map(|c| Action::Speaker {
                entity: c.id.clone(),
                command: command.clone(),
            })
            .collect(),
        done: Done::Mute { area, on },
        trace,
    }
}
