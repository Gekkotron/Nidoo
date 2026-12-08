//! Media players: play, pause, next, previous, a title by name and what is playing.

use super::{Action, Done, MAX_CHOICES, Plan, Request, answer, say};
use crate::house::House;
use crate::intent::MediaIntent;
use crate::view::Trace;
use nidoo_api::EntityView;
use nidoo_api::commandable;
use nidoo_core::flow::Lang;
use nidoo_core::model::{Availability, Command, Kind, StateValue};

/// The media players a sentence can reach.
fn players<'a>(house: &House<'a>) -> Vec<&'a EntityView> {
    house
        .entities
        .iter()
        .filter(|e| e.kind == Kind::MediaPlayer && commandable(e))
        .collect()
}

/// The player a media request is for: the chosen one, else the only online one, else the only
/// online one in the speaker's room; otherwise a question. `Err` is the plan to return instead.
fn pick_player<'a>(
    req: &Request,
    house: &House<'a>,
    trace: &Trace,
) -> Result<&'a EntityView, Box<Plan>> {
    let all = players(house);
    let none = || {
        Box::new(answer(
            say(
                house,
                "Il n'y a pas de lecteur de musique.",
                "There's no music player.",
            ),
            trace.clone(),
        ))
    };
    if let Some(id) = &req.player {
        return all.into_iter().find(|p| &p.id == id).ok_or_else(none);
    }
    if all.is_empty() {
        return Err(none());
    }
    let online: Vec<&EntityView> = all
        .iter()
        .copied()
        .filter(|p| p.state.availability != Availability::Offline)
        .collect();
    match online.as_slice() {
        [] => Err(Box::new(answer(
            say(
                house,
                "Le lecteur ne répond pas.",
                "The player isn't responding.",
            ),
            trace.clone(),
        ))),
        [one] => Ok(one),
        _ => {
            let here: Vec<&EntityView> = match &req.speaker_room {
                Some(room) => online.iter().copied().filter(|p| &p.area == room).collect(),
                None => Vec::new(),
            };
            if let [one] = here.as_slice() {
                return Ok(one);
            }
            let choices = online
                .iter()
                .take(MAX_CHOICES)
                .map(|p| {
                    let mut next = req.clone();
                    next.player = Some(p.id.clone());
                    (p.name.clone(), next)
                })
                .collect();
            Err(Box::new(Plan::Ask {
                question: say(house, "Quel lecteur ?", "Which player?"),
                choices,
                trace: trace.clone(),
            }))
        }
    }
}

/// "Get Lucky, de Daft Punk." / "Get Lucky, by Daft Punk." / "Get Lucky."
fn song(title: &str, artist: Option<&str>, lang: Lang) -> String {
    match (artist, lang) {
        (Some(artist), Lang::Fr) => format!("{title}, de {artist}."),
        (Some(artist), Lang::En) => format!("{title}, by {artist}."),
        (None, _) => format!("{title}."),
    }
}

fn nothing_playing(house: &House) -> String {
    say(house, "Rien ne joue.", "Nothing is playing.")
}

pub(super) fn media(req: &Request, what: &MediaIntent, house: &House) -> Plan {
    let intent = match what {
        MediaIntent::Pause => "media_pause",
        MediaIntent::Play { resume: true } => "media_resume",
        MediaIntent::Play { resume: false } => "media_play",
        MediaIntent::Next => "media_next",
        MediaIntent::Previous => "media_previous",
        MediaIntent::NowPlaying => "media_now_playing",
        MediaIntent::PlayMedia { .. } => "media_play_by_name",
    };
    let mut trace = Trace {
        intent: Some(intent.into()),
        ..Default::default()
    };
    let player = match pick_player(req, house, &trace) {
        Ok(player) => player,
        Err(plan) => return *plan,
    };
    trace.entities = vec![player.id.clone()];
    let (feature, command) = match what {
        MediaIntent::NowPlaying => {
            let reply = match &player.state.value {
                StateValue::MediaPlayer(state) => match (state.state.as_deref(), &state.title) {
                    (Some("playing"), Some(title)) => {
                        song(title, state.artist.as_deref(), house.lang)
                    }
                    (Some("paused"), Some(title)) => format!(
                        "{} {}",
                        say(house, "En pause :", "Paused:"),
                        song(title, state.artist.as_deref(), house.lang)
                    ),
                    _ => nothing_playing(house),
                },
                _ => nothing_playing(house),
            };
            return answer(reply, trace);
        }
        MediaIntent::PlayMedia { query } => (
            "play_media",
            Command::PlayMedia {
                query: query.clone(),
            },
        ),
        MediaIntent::Pause => (
            "pause",
            Command::MediaAction {
                action: "pause".into(),
            },
        ),
        MediaIntent::Play { .. } => (
            "play",
            Command::MediaAction {
                action: "play".into(),
            },
        ),
        MediaIntent::Next => (
            "next",
            Command::MediaAction {
                action: "next".into(),
            },
        ),
        MediaIntent::Previous => (
            "previous",
            Command::MediaAction {
                action: "previous".into(),
            },
        ),
    };
    // An idle player has no song to pause or skip, and would never echo the command.
    let idle = matches!(&player.state.value,
        StateValue::MediaPlayer(state) if state.state.as_deref() == Some("idle"));
    if idle
        && matches!(
            what,
            MediaIntent::Pause | MediaIntent::Next | MediaIntent::Previous
        )
    {
        return answer(nothing_playing(house), trace);
    }
    if !player
        .capabilities
        .media_features
        .iter()
        .any(|f| f == feature)
    {
        let reply = if feature == "play_media" {
            say(
                house,
                "Ce lecteur ne sait pas chercher un titre.",
                "This player can't search for a title.",
            )
        } else {
            say(
                house,
                "Ce lecteur ne sait pas faire ça.",
                "This player can't do that.",
            )
        };
        return answer(reply, trace);
    }
    Plan::Act {
        actions: vec![Action::Media {
            entity: player.id.clone(),
            command,
        }],
        done: Done::Media {
            player: player.name.clone(),
            what: what.clone(),
        },
        trace,
    }
}
