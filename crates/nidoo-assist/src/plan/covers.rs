//! Shutters and other covers: open, close and position.

use super::{
    Action, Done, MAX_CHOICES, Plan, Request, answer, areas_of, named, pick_room, say, split_room,
};
use crate::house::House;
use crate::reply::{cannot_in, dans, de, place};
use crate::room::{RoomMatch, name_words, resolve_room};
use crate::view::Trace;
use nidoo_api::EntityView;
use nidoo_api::search::fold;
use nidoo_api::{Category, CategoryAction, Target, category_members};
use nidoo_core::flow::Lang;
use nidoo_core::model::Command;

fn cover_members<'a>(area: Option<&str>, house: &House<'a>) -> Vec<&'a EntityView> {
    let action = CategoryAction {
        what: Category::Covers,
        to: Target::Close,
        brightness: None,
        area: area.map(str::to_string),
        except: vec![],
    };
    category_members(&action, house.entities)
}

/// What a shutter is sent: a position when one was asked (and it takes one), else open/close,
/// or the position 100 / 0 when it only takes a position. `None`: it cannot do it.
fn cover_command(cover: &EntityView, open: bool, position: Option<u8>) -> Option<Command> {
    let caps = &cover.capabilities;
    match position {
        Some(position) => caps.position.then_some(Command::SetPosition { position }),
        None if caps.open_close => Some(if open { Command::Open } else { Command::Close }),
        None if caps.position => Some(Command::SetPosition {
            position: if open { 100 } else { 0 },
        }),
        None => None,
    }
}

pub(super) fn covers(
    req: &Request,
    open: bool,
    position: Option<u8>,
    all: bool,
    names: &[String],
    room: &[String],
    house: &House,
) -> Plan {
    let mut trace = Trace {
        intent: Some(if open { "covers_open" } else { "covers_close" }.into()),
        ..Default::default()
    };
    let en = house.lang == Lang::En;
    // "le volet pergola dehors": the words before the room name the device.
    let split = split_room(names, room, house);
    let (names, room) = match &split {
        Some((n, r)) => (&n[..], &r[..]),
        None => (names, room),
    };
    let together: Vec<String> = names.iter().chain(room).cloned().collect();
    // Words that name no shutter but do name a room are the room ("ferme le salon" form).
    let (names, room) = if en
        && !names.is_empty()
        && !room.is_empty()
        && matches!(resolve_room(house, room), RoomMatch::Unknown)
        && cover_members(None, house)
            .iter()
            .any(|c| named(c, &together))
    {
        // In English the words before the shutter word may be its name ("close the bay
        // shutter").
        (&together[..], &[][..])
    } else if room.is_empty()
        && !names.is_empty()
        && !cover_members(None, house).iter().any(|c| named(c, names))
        && matches!(
            resolve_room(house, names),
            RoomMatch::One(_) | RoomMatch::Many(_)
        )
    {
        (&[][..], names)
    } else if names.is_empty()
        && !room.is_empty()
        && matches!(resolve_room(house, room), RoomMatch::Unknown)
        && cover_members(None, house).iter().any(|c| named(c, room))
    {
        // And the other way: "ferme le volet de la baie" names a shutter, not a room.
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
    let (area, members) = if whole_house {
        trace.room_how = Some("toute la maison".into());
        let members = cover_members(None, house);
        if members.is_empty() {
            return answer(
                say(
                    house,
                    "Pas de volet dans la maison.",
                    "No shutters in the house.",
                ),
                trace,
            );
        }
        (None, members)
    } else {
        let candidates: Vec<&EntityView> = cover_members(None, house)
            .into_iter()
            .filter(|c| names.is_empty() || named(c, names))
            .collect();
        let none = if names.is_empty() {
            say(
                house,
                "Pas de volet dans la maison.",
                "No shutters in the house.",
            )
        } else if en {
            format!("I can't find a shutter called \"{}\".", names.join(" "))
        } else {
            format!("Je ne trouve pas de volet « {} ».", names.join(" "))
        };
        let (area, how) = match pick_room(req, room, &areas_of(&candidates, house), none, house) {
            Ok(found) => found,
            Err(plan) => return (*plan).with_trace(trace),
        };
        let area_name = house.area_name(&area).to_string();
        trace.room = Some(area.clone());
        trace.room_how = Some(how);
        let members = cover_members(Some(&area), house);
        if members.is_empty() {
            let reply = if en {
                format!("No shutters {}.", place(&area_name, house.lang))
            } else {
                format!("Pas de volet {}.", dans(&area_name))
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
        let chosen: Vec<&EntityView> = match &req.covers {
            Some(ids) => members
                .iter()
                .copied()
                .filter(|c| ids.contains(&c.id))
                .collect(),
            None if names.is_empty() => members.clone(),
            None => members
                .iter()
                .copied()
                .filter(|c| named(c, &names))
                .collect(),
        };
        if chosen.is_empty() {
            let choices = members
                .iter()
                .take(MAX_CHOICES)
                .map(|c| {
                    let mut next = req.clone();
                    next.area = Some(area.clone());
                    next.covers = Some(vec![c.id.clone()]);
                    (c.name.clone(), next)
                })
                .collect();
            return Plan::Ask {
                question: if en {
                    format!("Which shutter {}?", place(&area_name, house.lang))
                } else {
                    format!("Quel volet {} ?", de(&area_name))
                },
                choices,
                trace,
            };
        }
        (Some(area), chosen)
    };
    let mut actions = Vec::new();
    let mut acted = Vec::new();
    let mut unable = Vec::new();
    for c in &members {
        match cover_command(c, open, position) {
            Some(command) => {
                trace.entities.push(c.id.clone());
                actions.push(Action::Cover {
                    entity: c.id.clone(),
                    command,
                });
                acted.push(c.name.clone());
            }
            None => unable.push(c.name.clone()),
        }
    }
    if actions.is_empty() {
        return answer(cannot_in(&unable, open, position, house.lang), trace);
    }
    Plan::Act {
        actions,
        done: Done::Covers {
            area,
            open,
            position,
            names: acted,
            unable,
        },
        trace,
    }
}
