//! TVs and plugs, by their "Show as" type.

use super::{
    Action, Done, MAX_CHOICES, Plan, Request, answer, areas_of, named, pick_room, split_room,
};
use crate::house::House;
use crate::reply::{dans, de, place};
use crate::room::{RoomMatch, name_words, resolve_room};
use crate::view::Trace;
use nidoo_api::EntityView;
use nidoo_api::commandable;
use nidoo_api::search::fold;
use nidoo_core::flow::Lang;
use nidoo_core::model::{Command, SwitchType};

/// The TVs or plugs (by their "Show as" type) that may be commanded; nothing else is ever one.
fn switch_members<'a>(
    what: SwitchType,
    area: Option<&str>,
    house: &House<'a>,
) -> Vec<&'a EntityView> {
    house
        .entities
        .iter()
        .filter(|e| {
            commandable(e)
                && SwitchType::of(e.protocol_kind, &e.ui) == Some(what)
                && area.is_none_or(|a| e.area == a)
        })
        .collect()
}

/// TVs or plugs: planned like shutters, on or off.
pub(super) fn switches(
    req: &Request,
    what: SwitchType,
    on: bool,
    all: bool,
    names: &[String],
    room: &[String],
    house: &House,
) -> Plan {
    let en = house.lang == Lang::En;
    let (noun, intent) = match (what, en) {
        (SwitchType::Tv, false) => ("télé", "tv"),
        (_, false) => ("prise", "plugs"),
        (SwitchType::Tv, true) => ("TV", "tv"),
        (_, true) => ("plug", "plugs"),
    };
    // "No TVs", "No plugs".
    let plural = if what == SwitchType::Tv {
        "TVs"
    } else {
        "plugs"
    };
    let mut trace = Trace {
        intent: Some(format!("{intent}_{}", if on { "on" } else { "off" })),
        ..Default::default()
    };
    // "le volet pergola dehors": the words before the room name the device.
    let split = split_room(names, room, house);
    let (names, room) = match &split {
        Some((n, r)) => (&n[..], &r[..]),
        None => (names, room),
    };
    let together: Vec<String> = names.iter().chain(room).cloned().collect();
    // Words that name no device but do name a room are the room.
    let (names, room) = if en
        && !names.is_empty()
        && !room.is_empty()
        && matches!(resolve_room(house, room), RoomMatch::Unknown)
        && switch_members(what, None, house)
            .iter()
            .any(|s| named(s, &together))
    {
        // In English the words before the device word may be its name ("the coffee plug").
        (&together[..], &[][..])
    } else if room.is_empty()
        && !names.is_empty()
        && !switch_members(what, None, house)
            .iter()
            .any(|s| named(s, names))
        && matches!(
            resolve_room(house, names),
            RoomMatch::One(_) | RoomMatch::Many(_)
        )
    {
        (&[][..], names)
    } else if names.is_empty()
        && !room.is_empty()
        && matches!(resolve_room(house, room), RoomMatch::Unknown)
        && switch_members(what, None, house)
            .iter()
            .any(|s| named(s, room))
    {
        // And the other way: "éteins la prise cafetière" names a device, not a room.
        (room, &[][..])
    } else {
        (names, room)
    };
    // "de la maison", "partout": the whole house, unless a room is called that.
    let house_said = !room.is_empty()
        && room
            .iter()
            .all(|w| matches!(fold(w).as_str(), "maison" | "partout"))
        && matches!(resolve_room(house, room), RoomMatch::Unknown);
    let whole_house =
        ((all && room.is_empty()) || house_said) && names.is_empty() && req.area.is_none();
    let (area, chosen) = if whole_house {
        trace.room_how = Some("toute la maison".into());
        let members = switch_members(what, None, house);
        if members.is_empty() {
            let reply = if en {
                format!("No {plural} in the house.")
            } else {
                format!("Pas de {noun} dans la maison.")
            };
            return answer(reply, trace);
        }
        (None, members)
    } else {
        let candidates: Vec<&EntityView> = switch_members(what, None, house)
            .into_iter()
            .filter(|s| names.is_empty() || named(s, names))
            .collect();
        let none = match (names.is_empty(), en) {
            (true, false) => format!("Pas de {noun} dans la maison."),
            (false, false) => format!("Je ne trouve pas de {noun} « {} ».", names.join(" ")),
            (true, true) => format!("No {plural} in the house."),
            (false, true) => format!("I can't find a {noun} called \"{}\".", names.join(" ")),
        };
        let (area, how) = match pick_room(req, room, &areas_of(&candidates, house), none, house) {
            Ok(found) => found,
            Err(plan) => return (*plan).with_trace(trace),
        };
        let area_name = house.area_name(&area).to_string();
        trace.room = Some(area.clone());
        trace.room_how = Some(how);
        let members = switch_members(what, Some(&area), house);
        if members.is_empty() {
            let reply = if en {
                format!("No {plural} {}.", place(&area_name, house.lang))
            } else {
                format!("Pas de {noun} {}.", dans(&area_name))
            };
            return answer(reply, trace);
        }
        // Words of the room's own name were part of the room phrase.
        let mut area_words = name_words(&area_name);
        area_words.extend(name_words(&area));
        let names: Vec<String> = names
            .iter()
            .filter(|n| !area_words.contains(&fold(n)))
            .cloned()
            .collect();
        let chosen: Vec<&EntityView> = match &req.switches {
            Some(ids) => members
                .iter()
                .copied()
                .filter(|s| ids.contains(&s.id))
                .collect(),
            None if names.is_empty() => members.clone(),
            None => members
                .iter()
                .copied()
                .filter(|s| named(s, &names))
                .collect(),
        };
        if chosen.is_empty() {
            let choices = members
                .iter()
                .take(MAX_CHOICES)
                .map(|s| {
                    let mut next = req.clone();
                    next.area = Some(area.clone());
                    next.switches = Some(vec![s.id.clone()]);
                    (s.name.clone(), next)
                })
                .collect();
            return Plan::Ask {
                question: if en {
                    format!("Which {noun} {}?", place(&area_name, house.lang))
                } else {
                    format!("Quelle {noun} {} ?", de(&area_name))
                },
                choices,
                trace,
            };
        }
        (Some(area), chosen)
    };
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
    trace.entities = chosen.iter().map(|s| s.id.clone()).collect();
    Plan::Act {
        actions: chosen
            .iter()
            .map(|s| Action::Switch {
                entity: s.id.clone(),
                command: command.clone(),
            })
            .collect(),
        done: Done::Switches {
            what,
            area,
            on,
            names: chosen.iter().map(|s| s.name.clone()).collect(),
        },
        trace,
    }
}
