//! Vacuums: clean the house or a room, pause, stop and send back to the dock.

use super::{Action, Done, MAX_CHOICES, Plan, Request, VacuumPick, answer, say};
use crate::house::House;
use crate::intent::VacuumIntent;
use crate::lexicon::{Class, class, room_noun};
use crate::room::{RoomMatch, name_words, resolve_room, score};
use crate::view::Trace;
use nidoo_api::EntityView;
use nidoo_api::commandable;
use nidoo_api::search::fold;
use nidoo_core::flow::Lang;
use nidoo_core::model::{Command, Kind};

/// The vacuums that may be commanded.
fn vacuums<'a>(house: &House<'a>) -> Vec<&'a EntityView> {
    house
        .entities
        .iter()
        .filter(|e| e.kind == Kind::Vacuum && commandable(e))
        .collect()
}

/// Words that say the whole house: "nettoie la maison", "aspire partout".
const WHOLE_HOUSE: &[&str] = &["maison", "partout", "tout", "house", "everywhere"];

/// The words of the vacuum's own names, its device's and its own: "Roborock, nettoie" names
/// the vacuum, not a room.
fn vacuum_words(vac: &EntityView) -> Vec<String> {
    [vac.device_name.as_deref(), Some(vac.name.as_str())]
        .into_iter()
        .flatten()
        .flat_map(name_words)
        .collect()
}

/// A room button's own name: the user's name for it when they gave one, else the name it was
/// discovered with, without its device's ("Clean kitchen" of "Roborock Clean kitchen").
fn button_name(button: &EntityView) -> &str {
    let renamed = button
        .ui
        .name
        .as_deref()
        .is_some_and(|n| !n.trim().is_empty());
    match &button.label {
        Some(label) if !renamed => label,
        _ => &button.name,
    }
}

/// A room button's name without its leading verb: "Clean kitchen" is "kitchen".
fn room_label(button: &EntityView) -> String {
    let lower = button_name(button).trim().to_lowercase();
    for verb in ["clean ", "nettoyer ", "nettoie ", "aspirer ", "aspire "] {
        if let Some(rest) = lower.strip_prefix(verb) {
            return rest.trim().to_owned();
        }
    }
    lower
}

/// The words of a button's name that name its room: no linkers, no verb.
fn button_words(button: &EntityView) -> Vec<String> {
    name_words(&room_label(button))
        .into_iter()
        .filter(|w| !matches!(class(w), Some(Class::Clean)) && w != "nettoyer")
        .collect()
}

/// The room buttons (of the vacuum's device) the said words name: by the button's own name
/// ("Cuisine"), or through the generic room nouns ("cuisine" is "Clean kitchen"). A room the
/// house calls the same way is tried too, by its name and id.
fn room_buttons<'a>(
    said: &[String],
    buttons: &[&'a EntityView],
    house: &House,
) -> Vec<&'a EntityView> {
    let mut candidates = vec![said.to_vec()];
    if let RoomMatch::One(id) = resolve_room(house, said) {
        candidates.push(name_words(house.area_name(&id)));
        candidates.push(name_words(&id));
    }
    buttons
        .iter()
        .copied()
        .filter(|b| {
            let words = button_words(b);
            candidates.iter().any(|cand| {
                !cand.is_empty()
                    && (score(cand, &words) > 0
                        || room_noun(cand).is_some_and(|noun| {
                            noun.names
                                .iter()
                                .any(|alt| alt.split(' ').all(|w| words.iter().any(|bw| bw == w)))
                        }))
            })
        })
        .collect()
}

/// The vacuum: start, stop, pause, go back to its base, or clean one room by pressing the room's
/// button. A full clean never depends on the room the satellite is in.
pub(super) fn vacuum(req: &Request, action: VacuumIntent, room: &[String], house: &House) -> Plan {
    let intent = match action {
        VacuumIntent::Clean => "vacuum_clean",
        VacuumIntent::Stop => "vacuum_stop",
        VacuumIntent::Pause => "vacuum_pause",
        VacuumIntent::Dock => "vacuum_dock",
    };
    let mut trace = Trace {
        intent: Some(intent.into()),
        ..Default::default()
    };
    let all = vacuums(house);
    let chosen = req.vacuum.as_deref().cloned().unwrap_or_default();
    let picked = match (&chosen.vacuum, all.as_slice()) {
        (Some(id), _) => all.iter().copied().find(|v| &v.id == id),
        (None, [one]) => Some(*one),
        _ => None,
    };
    let vac = match picked {
        Some(vac) => vac,
        None if all.is_empty() || chosen.vacuum.is_some() => {
            return answer(
                say(
                    house,
                    "Pas d'aspirateur dans la maison.",
                    "No vacuum in the house.",
                ),
                trace,
            );
        }
        None => {
            let choices = all
                .iter()
                .take(MAX_CHOICES)
                .map(|v| {
                    let mut next = req.clone();
                    next.vacuum = Some(Box::new(VacuumPick {
                        vacuum: Some(v.id.clone()),
                        room: None,
                    }));
                    (v.name.clone(), next)
                })
                .collect();
            return Plan::Ask {
                question: say(house, "Quel aspirateur ?", "Which vacuum?"),
                choices,
                trace,
            };
        }
    };
    let feature = match action {
        VacuumIntent::Stop => Some("stop"),
        VacuumIntent::Pause => Some("pause"),
        VacuumIntent::Dock => Some("return_to_base"),
        VacuumIntent::Clean => None,
    };
    let mut said: Vec<String> = room
        .iter()
        .map(|w| fold(w))
        .filter(|w| !matches!(class(w), Some(Class::Linker | Class::Noise)))
        .collect();
    let buttons: Vec<&EntityView> = house
        .entities
        .iter()
        .filter(|e| {
            e.kind == Kind::Button
                && commandable(e)
                && e.device_id.is_some()
                && e.device_id == vac.device_id
        })
        .collect();
    // "Roborock, nettoie la cuisine": the vacuum's own name is not a room, unless a room button
    // is called that way.
    let own = vacuum_words(vac);
    if said.iter().any(|w| own.contains(w)) && room_buttons(&said, &buttons, house).is_empty() {
        said.retain(|w| !own.contains(w));
    }
    let whole = action == VacuumIntent::Clean
        && (said.is_empty()
            || (said.iter().all(|w| WHOLE_HOUSE.contains(&w.as_str()))
                && matches!(resolve_room(house, &said), RoomMatch::Unknown)));
    if feature.is_some() || whole {
        let wanted = feature.unwrap_or("start");
        if !vac.capabilities.vacuum_actions.iter().any(|a| a == wanted) {
            return answer(
                say(
                    house,
                    "Cet aspirateur ne sait pas faire ça.",
                    "This vacuum can't do that.",
                ),
                trace,
            );
        }
        let command = Command::VacuumAction {
            action: wanted.into(),
        };
        if whole {
            trace.room_how = Some(say(house, "toute la maison", "the whole house"));
        }
        trace.entities = vec![vac.id.clone()];
        return Plan::Act {
            actions: vec![Action::Vacuum {
                entity: vac.id.clone(),
                command,
            }],
            done: Done::Vacuum {
                action,
                room: None,
                name: vac.name.clone(),
            },
            trace,
        };
    }
    if buttons.is_empty() {
        return answer(
            say(
                house,
                "L'aspirateur ne sait pas nettoyer une seule pièce.",
                "The vacuum can't clean a single room.",
            ),
            trace,
        );
    }
    let found: Vec<&EntityView> = match &chosen.room {
        Some(id) => buttons.iter().copied().filter(|b| &b.id == id).collect(),
        None => room_buttons(&said, &buttons, house),
    };
    trace.room_how = Some(format!(
        "{} : {}",
        say(house, "mots", "words"),
        said.join(", ")
    ));
    if let RoomMatch::One(id) = resolve_room(house, &said) {
        trace.room = Some(id);
    }
    match found.as_slice() {
        [] => {
            let rooms = buttons
                .iter()
                .map(|b| room_label(b))
                .collect::<Vec<_>>()
                .join(", ");
            let reply = match house.lang {
                Lang::Fr => format!(
                    "L'aspirateur ne connaît pas la pièce « {} ». Pièces : {rooms}.",
                    said.join(" ")
                ),
                Lang::En => format!(
                    "The vacuum doesn't know the room \"{}\". Rooms: {rooms}.",
                    said.join(" ")
                ),
            };
            answer(reply, trace)
        }
        [button] => {
            trace.entities = vec![button.id.clone()];
            let noun = room_noun(&said);
            let label = match (house.lang, noun) {
                (Lang::Fr, Some(noun)) => noun.fr.to_owned(),
                _ => room_label(button),
            };
            Plan::Act {
                actions: vec![Action::Vacuum {
                    entity: button.id.clone(),
                    command: Command::Press,
                }],
                done: Done::Vacuum {
                    action,
                    room: Some(label),
                    name: vac.name.clone(),
                },
                trace,
            }
        }
        several => {
            let choices = several
                .iter()
                .take(MAX_CHOICES)
                .map(|b| {
                    let mut next = req.clone();
                    next.vacuum = Some(Box::new(VacuumPick {
                        vacuum: Some(vac.id.clone()),
                        room: Some(b.id.clone()),
                    }));
                    (b.name.clone(), next)
                })
                .collect();
            Plan::Ask {
                question: say(house, "Quelle pièce ?", "Which room?"),
                choices,
                trace,
            }
        }
    }
}
