//! Lights: on, off, brightness and colour.

use super::{
    Action, Done, MAX_CHOICES, Plan, Request, answer, areas_of, named, pick_room, say, split_room,
};
use crate::house::House;
use crate::lexicon::Colour;
use crate::reply::{Lack, dans, de, lack, place};
use crate::room::{RoomMatch, name_words, resolve_room};
use crate::view::Trace;
use nidoo_api::EntityView;
use nidoo_api::search::fold;
use nidoo_api::{Category, CategoryAction, Target, category_members};
use nidoo_core::flow::Lang;
use nidoo_core::model::Command;

fn light_members<'a>(on: bool, area: Option<&str>, house: &House<'a>) -> Vec<&'a EntityView> {
    let action = CategoryAction {
        what: Category::Lights,
        to: if on { Target::On } else { Target::Off },
        brightness: None,
        area: area.map(str::to_string),
        except: vec![],
    };
    category_members(&action, house.entities)
}

/// Whether a light takes a colour. Zigbee2MQTT lights advertise `xy` rather than `hs`; the hub
/// sends the hue and saturation whatever the mode.
fn takes_colour(light: &EntityView) -> bool {
    ["hs", "xy", "rgb", "rgbw", "rgbww"]
        .iter()
        .any(|m| light.capabilities.color_modes.contains(*m))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn lights(
    req: &Request,
    on: bool,
    all: bool,
    colour: Option<Colour>,
    brightness: Option<u8>,
    names: &[String],
    room: &[String],
    house: &House,
) -> Plan {
    let mut trace = Trace {
        intent: Some(
            match (on, colour, brightness) {
                (true, Some(_), _) => "lights_colour",
                (true, None, Some(_)) => "lights_brightness",
                (true, None, None) => "lights_on",
                (false, ..) => "lights_off",
            }
            .into(),
        ),
        ..Default::default()
    };
    let en = house.lang == Lang::En;
    // A light must take everything asked: the colour and the brightness.
    let able = |l: &&EntityView| {
        (colour.is_none() || takes_colour(l)) && (brightness.is_none() || l.capabilities.brightness)
    };
    let lack = lack(colour.is_some(), brightness.is_some(), house.lang);
    // "la lumière du canapé au salon": the words before the room name the light.
    let split = split_room(names, room, house);
    let (names, room) = match &split {
        Some((n, r)) => (&n[..], &r[..]),
        None => (names, room),
    };
    // In English the words before the light word may be part of its name, not a room ("turn on
    // the desk lamp": names `lamp`, room `desk`).
    let together: Vec<String> = names.iter().chain(room).cloned().collect();
    // Words before a linker that name no light but do name a room are the room
    // ("allume le salon" said with a linker after it).
    let (names, room) = if en
        && !names.is_empty()
        && !room.is_empty()
        && matches!(resolve_room(house, room), RoomMatch::Unknown)
        && light_members(on, None, house)
            .iter()
            .any(|l| named(l, &together))
    {
        (&together[..], &[][..])
    } else if room.is_empty()
        && !names.is_empty()
        && !light_members(on, None, house)
            .iter()
            .any(|l| named(l, names))
        && matches!(
            resolve_room(house, names),
            RoomMatch::One(_) | RoomMatch::Many(_)
        )
    {
        (&[][..], names)
    } else {
        (names, room)
    };
    // "toutes les lumières", "de la maison", "partout": the whole house, unless a room is called
    // that.
    let house_said = !room.is_empty()
        && room.iter().all(|w| {
            matches!(
                fold(w).as_str(),
                "maison" | "partout" | "house" | "everywhere"
            )
        })
        && matches!(resolve_room(house, room), RoomMatch::Unknown);
    if ((all && room.is_empty()) || house_said) && names.is_empty() && req.area.is_none() {
        trace.room_how = Some("toute la maison".into());
        return act(
            light_members(on, None, house),
            None,
            on,
            (colour, brightness),
            &lack,
            house,
            trace,
        );
    }
    let all_named: Vec<&EntityView> = light_members(on, None, house)
        .into_iter()
        .filter(|l| names.is_empty() || named(l, names))
        .collect();
    let candidates: Vec<&EntityView> = all_named.iter().copied().filter(able).collect();
    let none = if (colour.is_some() || brightness.is_some()) && !all_named.is_empty() {
        match (all_named.as_slice(), en) {
            _ if names.is_empty() && en => format!("No light {}.", lack.none),
            _ if names.is_empty() => format!("Aucune lumière {}.", lack.none),
            ([one], false) => format!("« {} » {}.", one.name, lack.one),
            ([one], true) => format!("\"{}\" {}.", one.name, lack.one),
            (_, false) => format!("Aucune lumière « {} » {}.", names.join(" "), lack.none),
            (_, true) => format!("No \"{}\" light {}.", names.join(" "), lack.none),
        }
    } else if names.is_empty() {
        say(
            house,
            "Pas de lumière dans la maison.",
            "No lights in the house.",
        )
    } else if en {
        format!("I can't find a light called \"{}\".", names.join(" "))
    } else {
        format!("Je ne trouve pas de lumière « {} ».", names.join(" "))
    };
    let (area, how) = match pick_room(req, room, &areas_of(&candidates, house), none, house) {
        Ok(found) => found,
        Err(plan) => return (*plan).with_trace(trace),
    };
    let area_name = house.area_name(&area).to_string();
    trace.room = Some(area.clone());
    trace.room_how = Some(how);
    let members = light_members(on, Some(&area), house);
    if members.is_empty() {
        let reply = if en {
            format!("No lights {}.", place(&area_name, house.lang))
        } else {
            format!("Pas de lumière {}.", dans(&area_name))
        };
        return answer(reply, trace);
    }
    // Words of the room's own name were part of the room phrase ("la chambre de Léa").
    let mut area_words = name_words(&area_name);
    area_words.extend(name_words(&area));
    let names: Vec<String> = names
        .iter()
        .filter(|n| !area_words.contains(&fold(n)))
        .cloned()
        .collect();
    let chosen: Vec<&EntityView> = match &req.lights {
        Some(ids) => members
            .iter()
            .copied()
            .filter(|l| ids.contains(&l.id))
            .collect(),
        None if names.is_empty() => members.clone(),
        None => members
            .iter()
            .copied()
            .filter(|l| named(l, &names))
            .collect(),
    };
    if chosen.is_empty() {
        let choices = members
            .iter()
            .filter(|l| able(l))
            .take(MAX_CHOICES)
            .map(|l| {
                let mut next = req.clone();
                next.area = Some(area.clone());
                next.lights = Some(vec![l.id.clone()]);
                (l.name.clone(), next)
            })
            .collect::<Vec<_>>();
        if choices.is_empty() {
            return answer(no_light_in(&area_name, &lack, house), trace);
        }
        return Plan::Ask {
            question: if en {
                format!("Which light {}?", place(&area_name, house.lang))
            } else {
                format!("Quelle lumière {} ?", de(&area_name))
            },
            choices,
            trace,
        };
    }
    act(
        chosen,
        Some(area),
        on,
        (colour, brightness),
        &lack,
        house,
        trace,
    )
}

/// Switches `chosen` as asked, in `area` (`None`: the whole house). A colour or a brightness
/// goes to the lights that take it; the others are left as they are.
fn act(
    chosen: Vec<&EntityView>,
    area: Option<String>,
    on: bool,
    (colour, brightness): (Option<Colour>, Option<u8>),
    lack: &Lack,
    house: &House,
    mut trace: Trace,
) -> Plan {
    let en = house.lang == Lang::En;
    let able = |l: &&EntityView| {
        (colour.is_none() || takes_colour(l)) && (brightness.is_none() || l.capabilities.brightness)
    };
    let (chosen, unable): (Vec<&EntityView>, Vec<&EntityView>) = chosen.into_iter().partition(able);
    if chosen.is_empty() {
        let reply = match (unable.as_slice(), en, &area) {
            ([one], false, _) => format!("« {} » {}.", one.name, lack.one),
            ([one], true, _) => format!("\"{}\" {}.", one.name, lack.one),
            (_, _, Some(area)) => no_light_in(house.area_name(area), lack, house),
            ([], ..) => say(
                house,
                "Pas de lumière dans la maison.",
                "No lights in the house.",
            ),
            (_, false, None) => format!("Aucune lumière {}.", lack.none),
            (_, true, None) => format!("No light {}.", lack.none),
        };
        return answer(reply, trace);
    }
    let command = if on {
        Command::TurnOn {
            brightness: brightness.map(|p| ((u16::from(p) * 255 + 50) / 100) as u8),
            color: colour.map(Colour::hs),
            effect: None,
            color_temp: None,
        }
    } else {
        Command::TurnOff
    };
    trace.entities = chosen.iter().map(|l| l.id.clone()).collect();
    Plan::Act {
        actions: chosen
            .iter()
            .map(|l| Action::Light {
                entity: l.id.clone(),
                command: command.clone(),
            })
            .collect(),
        done: Done::Lights {
            area,
            on,
            names: chosen.iter().map(|l| l.name.clone()).collect(),
            colour: colour.map(|c| c.name_in(house.lang).to_string()),
            brightness,
            unable: unable.iter().map(|l| l.name.clone()).collect(),
        },
        trace,
    }
}

/// "No light in the Salon takes a colour."
fn no_light_in(area_name: &str, lack: &Lack, house: &House) -> String {
    match house.lang {
        Lang::Fr => format!("Aucune lumière {} {}.", lack.none, dans(area_name)),
        Lang::En => format!("No light {} {}.", place(area_name, house.lang), lack.none),
    }
}
