//! From a sentence and the house to a plan: act, answer, ask or confirm.

use nidoo_api::EntityView;
use nidoo_api::search::fold;
use nidoo_core::flow::Lang;
use nidoo_core::model::{Command, SwitchType};

use crate::clock;
use crate::house::House;
use crate::intent::{Intent, MediaIntent, VacuumIntent, parse_in, play_by_name_in};
use crate::reply::{number, room_in};
use crate::room::{RoomMatch, name_words, resolve_room};
use crate::text::{Word, words};
use crate::view::Trace;

mod covers;
mod lights;
mod media;
mod reading;
mod setpoint;
mod speaker;
mod switches;
mod timer;
mod vacuum;

use covers::covers;
use lights::lights;
use media::media;
use reading::read_temp;
pub use setpoint::MAX_FROM_READING;
use setpoint::{feel, heating_no_value, set_temp};
use speaker::{mute, volume};
use switches::switches;
use timer::{date, time, timer};
use vacuum::vacuum;

/// The most choices a question offers.
pub const MAX_CHOICES: usize = 6;

/// An understood intent with what is already resolved: the area, lights and shutters picked
/// from a question, and whether the safety question was answered yes.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub intent: Intent,
    pub area: Option<String>,
    pub lights: Option<Vec<String>>,
    pub covers: Option<Vec<String>>,
    pub switches: Option<Vec<String>>,
    /// The media player chosen in a question.
    pub player: Option<String>,
    /// The vacuum and room button chosen in questions; boxed to keep a pending question small.
    pub vacuum: Option<Box<VacuumPick>>,
    /// The room of the satellite that heard the sentence; `None` from the web.
    pub speaker_room: Option<String>,
    pub confirmed: bool,
}

/// What the questions of the vacuum have settled.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VacuumPick {
    /// The vacuum chosen.
    pub vacuum: Option<String>,
    /// The vacuum's room button chosen.
    pub room: Option<String>,
}

impl Request {
    pub fn new(intent: Intent) -> Self {
        Self {
            intent,
            area: None,
            lights: None,
            covers: None,
            switches: None,
            player: None,
            vacuum: None,
            speaker_room: None,
            confirmed: false,
        }
    }
}

/// One thing to do to the house.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Light {
        entity: String,
        command: Command,
    },
    /// A zone-wide setpoint, in °C.
    Setpoint {
        zone: String,
        setpoint: f64,
    },
    /// A shutter: open, close or a position.
    Cover {
        entity: String,
        command: Command,
    },
    /// A TV or plug: turn on or off.
    Switch {
        entity: String,
        command: Command,
    },
    /// A media player command.
    Media {
        entity: String,
        command: Command,
    },
    /// A speaker's music volume (`SetNumber`) or mute switch (`TurnOn` / `TurnOff`).
    Speaker {
        entity: String,
        command: Command,
    },
    /// The vacuum: a `VacuumAction`, or the `Press` of one of its room buttons.
    Vacuum {
        entity: String,
        command: Command,
    },
    /// A timer of `secs` seconds that rings in `area`.
    Timer {
        area: String,
        secs: u32,
    },
    /// Stops the running timer `id`.
    CancelTimer {
        id: String,
    },
}

/// What the actions do, for the reply. `names` are in the actions' order.
#[derive(Clone, Debug, PartialEq)]
pub enum Done {
    /// `area`: `None` for the whole house; `colour`: the colour's name in the house's language
    /// ("rouge", "red"); `brightness`: the percent asked; `unable`: the room's lights left as
    /// they were because they take no colour or no brightness.
    Lights {
        area: Option<String>,
        on: bool,
        names: Vec<String>,
        colour: Option<String>,
        brightness: Option<u8>,
        unable: Vec<String>,
    },
    Setpoint {
        zone: String,
        from: Option<f64>,
        to: f64,
    },
    /// Shutters of a room, or of the whole house (`area: None`). `unable`: the chosen shutters
    /// that cannot do what was asked (no position, say), sent nothing.
    Covers {
        area: Option<String>,
        open: bool,
        position: Option<u8>,
        names: Vec<String>,
        unable: Vec<String>,
    },
    /// TVs or plugs (`what`) of a room, or of the whole house (`area: None`).
    Switches {
        what: SwitchType,
        area: Option<String>,
        on: bool,
        names: Vec<String>,
    },
    /// A media player command; `player` is its name.
    Media { player: String, what: MediaIntent },
    /// The music volume of a room's speakers; `level`: the first speaker's new level.
    Volume { area: String, level: Option<u8> },
    /// A room's speakers muted (`on`) or not.
    Mute { area: String, on: bool },
    /// The vacuum: `room` is the room cleaned as the reply says it, `None` for a full clean or
    /// any other action; `name` is the vacuum's name.
    Vacuum {
        action: VacuumIntent,
        room: Option<String>,
        name: String,
    },
    /// A timer of `secs` seconds started, ringing in `area`.
    Timer { area: String, secs: u32 },
    /// `count` running timers stopped.
    TimersCancelled { count: usize },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    Act {
        actions: Vec<Action>,
        done: Done,
        trace: Trace,
    },
    Answer {
        reply: String,
        trace: Trace,
    },
    /// Each choice is a label and the request it resolves to.
    Ask {
        question: String,
        choices: Vec<(String, Request)>,
        trace: Trace,
    },
    /// The safety gate: the request, confirmed, if the answer is yes.
    Confirm {
        question: String,
        request: Request,
        trace: Trace,
    },
    NotUnderstood {
        reply: String,
        trace: Trace,
    },
}

impl Plan {
    pub fn trace(&self) -> &Trace {
        match self {
            Plan::Act { trace, .. }
            | Plan::Answer { trace, .. }
            | Plan::Ask { trace, .. }
            | Plan::Confirm { trace, .. }
            | Plan::NotUnderstood { trace, .. } => trace,
        }
    }

    fn with_trace(mut self, trace: Trace) -> Self {
        *self.trace_mut() = trace;
        self
    }

    pub fn trace_mut(&mut self) -> &mut Trace {
        match self {
            Plan::Act { trace, .. }
            | Plan::Answer { trace, .. }
            | Plan::Ask { trace, .. }
            | Plan::Confirm { trace, .. }
            | Plan::NotUnderstood { trace, .. } => trace,
        }
    }
}

/// How a word is shown in the trace.
fn shown(word: &Word) -> String {
    match word {
        Word::Text(t) => t.clone(),
        Word::Number(n) => number(*n),
        Word::Signed(n) if *n >= 0.0 => format!("+{}", number(*n)),
        Word::Signed(n) => number(*n),
    }
}

/// Plans a typed sentence.
pub fn plan(sentence: &str, house: &House) -> Plan {
    plan_heard(sentence, house, None)
}

/// Plans a sentence heard by a satellite in `speaker_room` (`None`: typed on the web): the
/// music and volume intents use that room.
pub fn plan_heard(sentence: &str, house: &House, speaker_room: Option<&str>) -> Plan {
    let mut ws = words(sentence);
    // Speech-to-text often hears the opening "mets" as "mais", which never starts an order.
    if house.lang == Lang::Fr && ws.first().is_some_and(|w| w.is("mais")) {
        ws[0] = Word::Text("mets".into());
    }
    let mut plan = match play_by_name_in(sentence, house.lang)
        .or_else(|| clock::parse(&ws, house.lang))
        .or_else(|| parse_in(&ws, house.lang))
    {
        Some(intent) => {
            let mut req = Request::new(intent);
            req.speaker_room = speaker_room.map(str::to_owned);
            plan_request(&req, house)
        }
        None => not_understood(house.lang),
    };
    plan.trace_mut().words = ws.iter().map(shown).collect();
    plan
}

/// Plans an understood request, fresh or resolved by an answer.
pub fn plan_request(req: &Request, house: &House) -> Plan {
    match &req.intent {
        Intent::Lights {
            on,
            all,
            names,
            room,
            colour,
            brightness,
        } => lights(req, *on, *all, *colour, *brightness, names, room, house),
        Intent::ReadTemp { room, outdoor } => read_temp(req, room, *outdoor, house),
        Intent::SetTemp { change, room } => set_temp(req, *change, room, house),
        Intent::Feel { warmer, room } => feel(req, *warmer, room, house),
        Intent::HeatingNoValue { room } => heating_no_value(req, room, house),
        Intent::Covers {
            open,
            position,
            all,
            names,
            room,
        } => covers(req, *open, *position, *all, names, room, house),
        Intent::Switches {
            what,
            on,
            all,
            names,
            room,
        } => switches(req, *what, *on, *all, names, room, house),
        Intent::CoverPositionHint => answer(
            say(
                house,
                "Pour une position, dites par exemple « ouvre les volets à 30 % ».",
                "For a position, say for example \"open the shutters to 30 %\".",
            ),
            Trace {
                intent: Some("covers_hint".into()),
                ..Default::default()
            },
        ),
        Intent::Media(what) => media(req, what, house),
        Intent::Volume { change, room } => volume(req, *change, room, house),
        Intent::Mute { on, room } => mute(req, *on, room, house),
        Intent::Vacuum { action, room } => vacuum(req, *action, room, house),
        Intent::Time => time(house),
        Intent::Date => date(house),
        Intent::Timer(what) => timer(req, what, house),
        Intent::MediaHint => answer(
            say(
                house,
                "Pour un titre ou un artiste, dites « joue » suivi du nom.",
                "For a title or an artist, say \"play\" followed by the name.",
            ),
            Trace {
                intent: Some("media_hint".into()),
                ..Default::default()
            },
        ),
        Intent::BrightnessRange => answer(
            say(
                house,
                "La luminosité va de 1 à 100 %.",
                "The brightness goes from 1 to 100 %.",
            ),
            Trace {
                intent: Some("lights_range".into()),
                ..Default::default()
            },
        ),
        Intent::VolumeRange => answer(
            say(
                house,
                "Le volume va de 0 à 100 %.",
                "The volume goes from 0 to 100 %.",
            ),
            Trace {
                intent: Some("volume_range".into()),
                ..Default::default()
            },
        ),
        Intent::CoverPositionRange => answer(
            say(
                house,
                "La position va de 0 à 100 %.",
                "The position goes from 0 to 100 %.",
            ),
            Trace {
                intent: Some("covers_range".into()),
                ..Default::default()
            },
        ),
    }
}

/// The French or the English text, after the house's language.
fn say(house: &House, fr: &str, en: &str) -> String {
    match house.lang {
        Lang::Fr => fr.into(),
        Lang::En => en.into(),
    }
}

fn not_understood(lang: Lang) -> Plan {
    Plan::NotUnderstood {
        reply: match lang {
            Lang::Fr => "Je n'ai pas compris.",
            Lang::En => "I didn't understand.",
        }
        .into(),
        trace: Trace::default(),
    }
}

fn answer(reply: String, trace: Trace) -> Plan {
    Plan::Answer { reply, trace }
}

/// Asks for a room among `areas`, each choice the same request with that area.
fn ask_room(req: &Request, areas: &[String], house: &House, trace: Trace) -> Plan {
    let choices = areas
        .iter()
        .take(MAX_CHOICES)
        .map(|id| {
            let mut next = req.clone();
            next.area = Some(id.clone());
            (room_in(house.area_name(id), house.lang), next)
        })
        .collect();
    Plan::Ask {
        question: say(house, "Dans quelle pièce ?", "Which room?"),
        choices,
        trace,
    }
}

/// A light or shutter whose name holds every name word (a plural word also matches its
/// singular).
fn named(light: &EntityView, names: &[String]) -> bool {
    let words = name_words(&light.name);
    names.iter().all(|n| {
        let n = fold(n);
        words.contains(&n)
            || n.strip_suffix('s')
                .is_some_and(|s| words.iter().any(|w| w == s))
    })
}

/// Areas in the house's order that hold one of `lights`.
fn areas_of(lights: &[&EntityView], house: &House) -> Vec<String> {
    house
        .areas
        .iter()
        .filter(|a| lights.iter().any(|l| l.area == a.id))
        .map(|a| a.id.clone())
        .collect()
}

/// Room words that name no room but whose end does ("canapé salon", "table salon"): that end is
/// the room and the words before it join the device's name. `None` when the words name a room,
/// or no end of them names exactly one.
fn split_room(
    names: &[String],
    room: &[String],
    house: &House,
) -> Option<(Vec<String>, Vec<String>)> {
    if room.len() < 2 || !matches!(resolve_room(house, room), RoomMatch::Unknown) {
        return None;
    }
    (1..room.len()).find_map(|k| match resolve_room(house, &room[k..]) {
        RoomMatch::One(_) => Some((
            names.iter().chain(&room[..k]).cloned().collect(),
            room[k..].to_vec(),
        )),
        _ => None,
    })
}

/// The room of a request: the answered one, else the one the words name, else the only
/// candidate. `Err` is the plan to return instead: a question or a plain answer (`none` when
/// there is no candidate at all).
fn pick_room(
    req: &Request,
    room: &[String],
    candidates: &[String],
    none: String,
    house: &House,
) -> Result<(String, String), Box<Plan>> {
    if let Some(area) = &req.area {
        return Ok((area.clone(), "choix".into()));
    }
    match resolve_room(house, room) {
        RoomMatch::One(area) => Ok((area, format!("mots : {}", room.join(", ")))),
        RoomMatch::Many(areas) => Err(Box::new(ask_room(req, &areas, house, Trace::default()))),
        RoomMatch::Unknown => Err(Box::new(answer(
            match house.lang {
                Lang::Fr => format!("Je ne connais pas de pièce « {} ».", room.join(" ")),
                Lang::En => format!("I don't know a room called \"{}\".", room.join(" ")),
            },
            Trace::default(),
        ))),
        RoomMatch::NoRoomSaid => match candidates {
            [] => Err(Box::new(answer(none, Trace::default()))),
            [one] => Ok((one.clone(), "seule pièce possible".into())),
            _ => Err(Box::new(ask_room(req, candidates, house, Trace::default()))),
        },
    }
}

#[cfg(test)]
mod tests;
