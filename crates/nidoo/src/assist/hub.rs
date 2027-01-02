//! Planning a request against the live house and executing the plan.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::future::join_all;
use nidoo_api::{already_there, area_views, entity_views};
use nidoo_assist::plan::plan_heard;
use nidoo_assist::plan::{Action, Plan};
use nidoo_assist::reply::{self, ActionResult, temp};
use nidoo_assist::shortcut;
use nidoo_assist::view::{
    ActionTrace, AssistRequest, AssistShortcut, AssistTurn, AssistTurns, OutcomeKind, PendingReply,
    Question, QuestionKind, ShortcutTrace,
};
use nidoo_assist::voice::{Sensitive, voice_gate};
use nidoo_assist::{
    HeatRange, House, Pending, PendingAnswer, TimerView, answer_text_in, plan_request,
    sentence_lang,
};
use nidoo_climate::doc::{Override, OverrideOrigin, Setpoint};
use nidoo_core::flow::Lang;
use nidoo_core::model::{Availability, Command, StateValue};
use tokio::time::timeout;

use super::log::TurnLog;
use crate::clock;
use crate::hub::{Hub, HubError};

/// How long a database read or write of the turn log may take.
const DB_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a question waits for its answer, in seconds.
pub use nidoo_assist::pending::PENDING_TTL_S;

/// The longest client id the hub accepts (the page makes 16 characters).
pub const MAX_CLIENT_LEN: usize = 64;

/// How many pending questions the hub keeps at once; the oldest goes first.
const MAX_SLOTS: usize = 256;

/// The assistant's memory: pending questions by client, and the turn log.
#[derive(Debug, Default)]
pub struct AssistState {
    pending: Mutex<HashMap<String, Slot>>,
    pub(crate) log: Mutex<TurnLog>,
    /// The learned shortcuts, newest first.
    pub(crate) shortcuts: Mutex<Vec<AssistShortcut>>,
    /// Held across a read-modify-publish of the shortcuts; the payloads this hub published
    /// and has not yet seen come back from the broker, oldest first.
    pub(crate) teach: Mutex<std::collections::VecDeque<String>>,
    /// The running timers.
    pub(crate) timers: super::timers::Timers,
}

#[derive(Debug)]
struct Slot {
    id: String,
    pending: Pending,
    expires_at: u64,
    /// Asked in Simulation: its answer is simulated too, whatever the switch says then.
    simulate: bool,
    /// The language the question was asked in: a typed answer is read in it first.
    lang: Lang,
}

/// What tapping an answer to question `id` finds.
#[derive(Debug)]
pub(crate) enum Taken {
    /// The question was open: it is now closed, and this is it (and whether it was simulated).
    Open(Box<Pending>, bool),
    /// The client has no open question, or it expired.
    Gone,
    /// The client's open question is another one; it is left as it was.
    Superseded,
}

impl AssistState {
    fn slots(&self) -> std::sync::MutexGuard<'_, HashMap<String, Slot>> {
        self.pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn turns(&self) -> std::sync::MutexGuard<'_, TurnLog> {
        self.log
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Leaves `pending` as the client's one question; returns its id. Expired questions of
    /// any client are dropped, and past [`MAX_SLOTS`] the oldest questions go.
    pub(crate) fn put(
        &self,
        client: &str,
        pending: Pending,
        now: u64,
        simulate: bool,
        lang: Lang,
    ) -> String {
        let id = new_id();
        let mut slots = self.slots();
        slots.retain(|_, s| now < s.expires_at);
        slots.insert(
            client.to_owned(),
            Slot {
                id: id.clone(),
                pending,
                expires_at: now + PENDING_TTL_S,
                simulate,
                lang,
            },
        );
        while slots.len() > MAX_SLOTS {
            let oldest = slots
                .iter()
                .filter(|(k, _)| k.as_str() != client)
                .min_by_key(|(_, s)| s.expires_at)
                .map(|(k, _)| k.clone());
            match oldest {
                Some(key) => slots.remove(&key),
                None => break,
            };
        }
        id
    }

    /// Takes the client's question `id` when it is still open. A tap on another question
    /// (a stale button) leaves the client's current one alone.
    pub(crate) fn take(&self, client: &str, id: &str, now: u64) -> Taken {
        let mut slots = self.slots();
        slots.retain(|_, s| now < s.expires_at);
        match slots.get(client) {
            None => Taken::Gone,
            Some(slot) if slot.id != id => Taken::Superseded,
            Some(_) => match slots.remove(client) {
                Some(slot) => Taken::Open(Box::new(slot.pending), slot.simulate),
                None => Taken::Gone,
            },
        }
    }

    /// A new sentence closes the client's question: takes it, in one step, when it is still
    /// open, so that a tap and a typed answer never both get it. With it, whether it was
    /// simulated and the language it was asked in.
    pub(crate) fn close(&self, client: &str, now: u64) -> Option<(Pending, bool, Lang)> {
        let mut slots = self.slots();
        slots.retain(|_, s| now < s.expires_at);
        slots
            .remove(client)
            .map(|s| (s.pending, s.simulate, s.lang))
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.slots().len()
    }
}

/// A random id, 16 hex digits.
pub(super) fn new_id() -> String {
    let mut bytes = [0u8; 8];
    let _ = getrandom::getrandom(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The security-sensitive actions a satellite may do: none yet. The first intent enabled for
/// voice adds its setting and reads it here.
const VOICE_ALLOWED: &[Sensitive] = &[];

/// A sentence heard by a satellite (a `satellite:` client) may come from anyone in earshot, or
/// from a TV: its plan goes through the voice gate. A typed one, or one sent over MCP, does not.
fn gate_heard(client: &str, plan: Plan, house: &House) -> Plan {
    if client.starts_with("satellite:") {
        voice_gate(plan, house, VOICE_ALLOWED)
    } else {
        plan
    }
}

/// The French text, or the English one.
fn tr<'a>(lang: Lang, fr: &'a str, en: &'a str) -> &'a str {
    match lang {
        Lang::Fr => fr,
        Lang::En => en,
    }
}

/// "Salon, Bureau ou Chambre Léa", "Kitchen, Office or Tom's room".
fn list_or(items: &[String], lang: Lang) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} {} {last}", rest.join(", "), tr(lang, "ou", "or")),
    }
}

/// What the user said by tapping an answer.
fn said(pending: &Pending, answer: PendingAnswer, lang: Lang) -> String {
    match (pending, answer) {
        (Pending::Choose(choices), PendingAnswer::Choice(i)) => choices
            .get(i)
            .map_or_else(|| tapped(answer, lang), |(label, _)| label.clone()),
        _ => tapped(answer, lang),
    }
}

/// What a tap said when its question is no longer known.
fn tapped(answer: PendingAnswer, lang: Lang) -> String {
    match answer {
        PendingAnswer::Yes => tr(lang, "Oui", "Yes").into(),
        PendingAnswer::No => tr(lang, "Non", "No").into(),
        PendingAnswer::Choice(i) => format!("{} {}", tr(lang, "choix", "choice"), i + 1),
    }
}

/// The plan an answer to a pending question leads to.
fn answered(pending: &Pending, answer: PendingAnswer, house: &House) -> Plan {
    if answer == PendingAnswer::No {
        return Plan::Answer {
            reply: tr(
                house.lang,
                "D'accord, je ne fais rien.",
                "OK, I won't do anything.",
            )
            .into(),
            trace: Default::default(),
        };
    }
    match pending.resolve(answer) {
        Some(request) => plan_request(&request, house),
        None => Plan::Answer {
            reply: tr(
                house.lang,
                "Ce choix n'existe pas.",
                "That choice doesn't exist.",
            )
            .into(),
            trace: Default::default(),
        },
    }
}

/// What an action does, for the trace, in `lang`.
fn what(action: &Action, lang: Lang) -> (String, String) {
    let (target, fr) = what_fr(action);
    if lang == Lang::Fr {
        return (target, fr);
    }
    let en = match action {
        Action::Light { command, .. } => match command {
            Command::TurnOff => "turn off".into(),
            Command::TurnOn {
                color, brightness, ..
            } => {
                let mut what = match color {
                    Some(hs) => format!("turn on in colour (hue {} °)", hs.h.round()),
                    None => "turn on".into(),
                };
                if let Some(b) = brightness {
                    what.push_str(&format!(" at {b} of 255"));
                }
                what
            }
            _ => "turn on".into(),
        },
        Action::Switch { command, .. } => match command {
            Command::TurnOff => "turn off".into(),
            _ => "turn on".into(),
        },
        Action::Setpoint { setpoint, .. } => {
            format!("setpoint {} °C", (setpoint * 10.0).round() / 10.0)
        }
        Action::Media { command, .. } => match command {
            Command::PlayMedia { query } => format!("play \"{query}\""),
            Command::PlayPlaylist { playlist, .. } => format!("play playlist {playlist}"),
            Command::MediaAction { action } => match action.as_str() {
                "pause" => "pause".into(),
                "next" => "next".into(),
                "previous" => "previous".into(),
                _ => "play".into(),
            },
            _ => "play".into(),
        },
        Action::Speaker { command, .. } => match command {
            Command::SetNumber { value } => format!("volume {} %", value.round()),
            Command::TurnOff => "unmute".into(),
            _ => "mute".into(),
        },
        Action::Cover { command, .. } => match command {
            Command::SetPosition { position } => format!("open to {position} %"),
            Command::Close => "close".into(),
            _ => "open".into(),
        },
        Action::Vacuum { command, .. } => match command {
            Command::VacuumAction { action } => match action.as_str() {
                "stop" => "stop".into(),
                "pause" => "pause".into(),
                "return_to_base" => "return to base".into(),
                _ => "start".into(),
            },
            _ => "clean the room".into(),
        },
        Action::Timer { secs, .. } => format!("timer {}", reply::duration_in(*secs, lang)),
        Action::CancelTimer { .. } => "cancel".into(),
    };
    (target, en)
}

fn what_fr(action: &Action) -> (String, String) {
    match action {
        Action::Light { entity, command } => {
            let what = match command {
                Command::TurnOff => "éteindre".into(),
                Command::TurnOn {
                    color, brightness, ..
                } => {
                    let mut what = match color {
                        Some(hs) => {
                            format!("allumer en couleur (teinte {} °)", reply::number(hs.h))
                        }
                        None => "allumer".into(),
                    };
                    if let Some(b) = brightness {
                        what.push_str(&format!(" à {b} sur 255"));
                    }
                    what
                }
                _ => "allumer".into(),
            };
            (entity.clone(), what)
        }
        Action::Switch { entity, command } => {
            let what = match command {
                Command::TurnOff => "éteindre",
                _ => "allumer",
            };
            (entity.clone(), what.into())
        }
        Action::Setpoint { zone, setpoint } => {
            (zone.clone(), format!("consigne {}", temp(*setpoint)))
        }
        Action::Media { entity, command } => {
            let what = match command {
                Command::PlayMedia { query } => format!("jouer « {query} »"),
                Command::PlayPlaylist { playlist, .. } => {
                    format!("lancer la playlist {playlist}")
                }
                Command::MediaAction { action } => match action.as_str() {
                    "pause" => "pause".into(),
                    "next" => "suivante".into(),
                    "previous" => "précédente".into(),
                    _ => "lecture".into(),
                },
                _ => "lecture".into(),
            };
            (entity.clone(), what)
        }
        Action::Speaker { entity, command } => {
            let what = match command {
                Command::SetNumber { value } => format!("volume {} %", reply::number(*value)),
                Command::TurnOff => "remettre le son".into(),
                _ => "couper le son".into(),
            };
            (entity.clone(), what)
        }
        Action::Cover { entity, command } => {
            let what = match command {
                Command::SetPosition { position } => format!("ouvrir à {position} %"),
                Command::Close => "fermer".into(),
                _ => "ouvrir".into(),
            };
            (entity.clone(), what)
        }
        Action::Vacuum { entity, command } => {
            let what = match command {
                Command::VacuumAction { action } => match action.as_str() {
                    "stop" => "arrêter",
                    "pause" => "pause",
                    "return_to_base" => "renvoyer à la base",
                    _ => "lancer",
                },
                _ => "nettoyer la pièce",
            };
            (entity.clone(), what.into())
        }
        Action::Timer { area, secs } => (
            area.clone(),
            format!("minuteur {}", reply::duration_in(*secs, Lang::Fr)),
        ),
        Action::CancelTimer { id } => (id.clone(), "annuler".into()),
    }
}

/// One action's result, and the English detail of a failure (kept for the trace and the log;
/// the result itself carries French for the reply).
type Executed = (ActionResult, Option<String>);

fn result_text(result: &Executed, simulate: bool) -> String {
    let base = match result {
        (ActionResult::Ok | ActionResult::Echo(_), _) => "ok".to_owned(),
        (ActionResult::Skipped, _) => "skipped".to_owned(),
        (ActionResult::Offline, _) => "offline".to_owned(),
        (ActionResult::Failed(fr), detail) => {
            format!("failed: {}", detail.as_deref().unwrap_or(fr))
        }
    };
    if simulate {
        format!("simulated {base}")
    } else {
        base
    }
}

/// A short reason in `lang` for a refusal of the device-command layer.
pub(crate) fn reason(english: &str, lang: Lang) -> &'static str {
    match lang {
        Lang::Fr => reason_fr(english),
        Lang::En => reason_en(english),
    }
}

/// [`reason_fr`] in English: the same short reasons.
fn reason_en(english: &str) -> &'static str {
    let e = english.to_lowercase();
    let has = |needle: &str| e.contains(needle);
    if has("no state change") || has("no echo") {
        reply::NO_ANSWER_EN
    } else if has("groups disabled") {
        "groups are disabled"
    } else if has("no reachable member") {
        "no device can be reached"
    } else if has("unknown group") || has("unknown entity") {
        "unknown device"
    } else if has("publish") || has("broker") || has("disconnected") {
        "the link to the broker is down"
    } else if has("shutting down") {
        "the hub is shutting down"
    } else if has("not active") {
        "the zone is not active"
    } else if has("offline") || has("unavailable") {
        "offline"
    } else {
        "refused by the hub"
    }
}

/// A short French reason for a refusal of the device-command layer, which words them in
/// English. Anything unknown gets a generic text; the English stays in the trace.
pub(crate) fn reason_fr(english: &str) -> &'static str {
    let e = english.to_lowercase();
    let has = |needle: &str| e.contains(needle);
    if has("no state change") || has("no echo") {
        "pas de réponse de l'appareil"
    } else if has("groups disabled") {
        "les groupes sont désactivés"
    } else if has("no reachable member") {
        "aucun appareil joignable"
    } else if has("unknown group") || has("unknown entity") {
        "appareil inconnu"
    } else if has("publish") || has("broker") || has("disconnected") {
        "le lien avec le broker est coupé"
    } else if has("shutting down") {
        "le hub s'arrête"
    } else if has("not active") {
        "la zone n'est pas active"
    } else if has("offline") || has("unavailable") {
        "hors ligne"
    } else {
        "refusé par le hub"
    }
}

/// What the assistant needs of the house to plan: owned, so that a [`House`] can borrow it.
pub(crate) struct HouseData {
    areas: Vec<nidoo_api::AreaView>,
    entities: Vec<nidoo_api::EntityView>,
    zones: Vec<nidoo_climate::view::ZoneView>,
    outdoor: Option<String>,
    stale_after_min: u32,
    range: HeatRange,
    /// The room of the satellite that spoke, if a satellite did.
    pub(crate) speaker_room: Option<String>,
    /// The house time zone's offset from UTC now, in seconds.
    utc_offset_s: i32,
    timers: Vec<TimerView>,
}

impl HouseData {
    pub(crate) fn house(&self, lang: Lang, now: u64) -> House<'_> {
        House {
            areas: &self.areas,
            entities: &self.entities,
            zones: &self.zones,
            outdoor_entity: self.outdoor.as_deref(),
            stale_after_min: self.stale_after_min,
            range: self.range,
            now,
            utc_offset_s: self.utc_offset_s,
            timers: &self.timers,
            lang,
        }
    }
}

impl Hub {
    /// The live house, as the assistant plans against it; `client` names the satellite whose
    /// room picks the player and the speakers, when it is one.
    pub(crate) fn house_data(&self, client: Option<&str>) -> HouseData {
        let (areas, entities, speaker_room) = {
            let reg = self.read();
            let speaker_room = client
                .and_then(|c| c.strip_prefix("satellite:"))
                .and_then(|sid| crate::sound::room_of(&reg, sid));
            (area_views(&reg), entity_views(&reg), speaker_room)
        };
        let climate = self.climate_view().ok();
        let zones = climate
            .as_ref()
            .map(|c| c.zones.clone())
            .unwrap_or_default();
        let (outdoor, stale_after_min) = climate
            .map(|c| (c.house.outdoor_entity, c.house.stale_after_min))
            .unwrap_or((None, 60));
        let (min, max) = self.home_settings().assist_range();
        let utc_offset_s = {
            use chrono::{Offset, TimeZone};
            self.zone()
                .offset_from_utc_datetime(&chrono::Utc::now().naive_utc())
                .fix()
                .local_minus_utc()
        };
        HouseData {
            utc_offset_s,
            timers: self.assist.timers.views(),
            areas,
            entities,
            zones,
            outdoor,
            stale_after_min,
            range: HeatRange { min, max },
            speaker_room,
        }
    }

    /// Answers one request from the assistant page: plans it, executes it unless simulated,
    /// and logs the turn.
    ///
    /// A turn from a `satellite:` client (speech input) may come from anyone in earshot, or
    /// from a TV: a plan that touches an alarm, a lock, a garage or an entrance door is refused
    /// unless that intent is enabled for voice ([`voice_gate`]). Shutters and windows are not
    /// part of this: voice moves them exactly like a typed sentence.
    pub async fn assist(self: &Arc<Self>, req: AssistRequest) -> Result<AssistTurn, HubError> {
        self.assist_at(req, clock::now()).await
    }

    /// [`Hub::assist`] at a given time (Unix seconds), for the pending question's expiry.
    pub async fn assist_at(
        self: &Arc<Self>,
        req: AssistRequest,
        now: u64,
    ) -> Result<AssistTurn, HubError> {
        let started = Instant::now();
        let client = req.client.trim().to_owned();
        if client.is_empty() {
            return Err(HubError::Rejected("client is required".into()));
        }
        if client.chars().count() > MAX_CLIENT_LEN {
            return Err(HubError::Rejected(format!(
                "client is too long ({MAX_CLIENT_LEN} characters at most)"
            )));
        }
        let text = req.text.as_deref().map(str::trim).filter(|t| !t.is_empty());
        let learned = self.assist_shortcuts();
        let asked = req.lang();
        // An answer or not, a new sentence closes the question, and takes it in one step so
        // that no tap can answer it too. The answer is read in the language the question was
        // asked in, then in the other one: "sure" or "ouais" has no word that tells its
        // language.
        let typed_answer = match (&req.reply, text) {
            (None, Some(t)) => self.assist.close(&client, now).and_then(|(p, sim, ql)| {
                let other = match ql {
                    Lang::Fr => Lang::En,
                    Lang::En => Lang::Fr,
                };
                let (answer, l) = [ql, other]
                    .into_iter()
                    .find_map(|l| answer_text_in(t, &p, l).map(|a| (a, l)))?;
                Some((p, answer, sim, l))
            }),
            _ => None,
        };
        // A sentence is read, and answered, in the language it is written in, whatever the
        // screen's; a shortcut learned in the screen's language, or a tap, keeps the screen's,
        // and an answer the language it was understood in.
        let mut lang = match (&typed_answer, text) {
            (Some((_, _, _, l)), _) => *l,
            (None, Some(t))
                if req.reply.is_none() && shortcut::find(&learned, asked, t).is_none() =>
            {
                sentence_lang(t, asked)
            }
            _ => asked,
        };
        // A satellite heard the sentence: its room picks the player and the speakers.
        let data = self.house_data(Some(&client));
        let speaker_room = data.speaker_room.clone();
        let mut house = data.house(lang, now);
        let mut simulate = req.simulate;
        let mut tapped_answer = req.reply.is_some();
        let mut used_shortcut = None;
        let (said, plan) = match (&req.reply, text) {
            (Some(reply), _) => {
                let (id, answer) = match reply {
                    PendingReply::Choice { pending, choice } => {
                        (pending, PendingAnswer::Choice(*choice))
                    }
                    PendingReply::Yes { pending } => (pending, PendingAnswer::Yes),
                    PendingReply::No { pending } => (pending, PendingAnswer::No),
                };
                match self.assist.take(&client, id, now) {
                    Taken::Open(pending, asked_simulated) => {
                        simulate |= asked_simulated;
                        (
                            said(&pending, answer, lang),
                            answered(&pending, answer, &house),
                        )
                    }
                    Taken::Gone => return Err(HubError::Rejected("question expired".into())),
                    // A stale button: the current question stays open.
                    Taken::Superseded => (
                        tapped(answer, lang),
                        Plan::Answer {
                            reply: tr(
                                lang,
                                "Cette question n'est plus d'actualité : réponds à la \
                                 dernière, ou écris une nouvelle demande.",
                                "That question is out of date: answer the latest one, or type \
                                 a new request.",
                            )
                            .into(),
                            trace: Default::default(),
                        },
                    ),
                }
            }
            (None, Some(text)) => {
                let plan = match typed_answer {
                    Some((pending, answer, asked_simulated, _)) => {
                        simulate |= asked_simulated;
                        tapped_answer = true;
                        answered(&pending, answer, &house)
                    }
                    None => match shortcut::find(&learned, lang, text) {
                        Some(s) => {
                            used_shortcut = Some(ShortcutTrace {
                                phrase: s.phrase.clone(),
                                means: s.means.clone(),
                            });
                            plan_heard(&s.means, &house, speaker_room.as_deref())
                        }
                        None => {
                            let plan = plan_heard(text, &house, speaker_room.as_deref());
                            // The words of a room or device name may have told the wrong
                            // language ("lampe de la cuisine on", "température open space"):
                            // what the guessed language does not understand is read in the
                            // screen's, and stays there. That holds when the screen's does not
                            // understand it either ("volume à 50" reads as English): the turn
                            // is then taught from the screen, in the screen's language.
                            let reread = (lang != asked
                                && matches!(plan, Plan::NotUnderstood { .. }))
                            .then(|| data.house(asked, now))
                            .map(|h| (plan_heard(text, &h, speaker_room.as_deref()), h));
                            match reread {
                                Some((plan, screen_house)) => {
                                    lang = asked;
                                    house = screen_house;
                                    plan
                                }
                                None => plan,
                            }
                        }
                    },
                };
                (text.to_owned(), plan)
            }
            (None, None) => return Err(HubError::Rejected("text or reply is required".into())),
        };
        // An answer is gated too: a question asked by voice resolves to the same plan.
        let plan = gate_heard(&client, plan, &house);
        let turn = self
            .run_plan(plan, &client, said, simulate, &house, now)
            .await;
        let mut turn = turn;
        turn.trace.lang = Some(lang);
        turn.trace.tapped = tapped_answer;
        turn.trace.shortcut = used_shortcut;
        turn.trace.elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.assist.turns().push(turn.clone());
        // The open pages show it as it happens, a turn heard by a satellite included.
        self.broadcast(nidoo_api::WsEvent::AssistTurnAdded {
            id: turn.id.clone(),
        });
        // The database may be slow: the reply never waits for it.
        if self.assist_db().is_some() {
            let hub = Arc::clone(self);
            let logged = turn.clone();
            tokio::spawn(async move { hub.log_turn(&logged).await });
        }
        Ok(turn)
    }

    async fn run_plan(
        self: &Arc<Self>,
        plan: Plan,
        client: &str,
        said: String,
        simulate: bool,
        house: &House<'_>,
        now: u64,
    ) -> AssistTurn {
        let (outcome, mut text, question, trace) = match plan {
            Plan::Act {
                actions,
                done,
                mut trace,
            } => {
                let executed = self.execute(&actions, house, now, simulate).await;
                trace.actions = actions
                    .iter()
                    .zip(&executed)
                    .map(|(action, result)| {
                        let (target, what) = what(action, house.lang);
                        ActionTrace {
                            target,
                            what,
                            result: result_text(result, simulate),
                        }
                    })
                    .collect();
                let results: Vec<ActionResult> = executed.into_iter().map(|(r, _)| r).collect();
                let failed = !results.is_empty()
                    && results
                        .iter()
                        .all(|r| matches!(r, ActionResult::Failed(_) | ActionResult::Offline));
                let outcome = if failed {
                    OutcomeKind::Failed
                } else {
                    OutcomeKind::Acted
                };
                (
                    outcome,
                    reply::done(&done, &results, house, simulate),
                    None,
                    trace,
                )
            }
            Plan::Answer { reply, trace } => (OutcomeKind::Answered, reply, None, trace),
            Plan::Ask {
                question,
                choices,
                trace,
            } => {
                let labels: Vec<String> = choices.iter().map(|(l, _)| l.clone()).collect();
                let id =
                    self.assist
                        .put(client, Pending::Choose(choices), now, simulate, house.lang);
                let text = format!("{question} {}.", list_or(&labels, house.lang));
                let question = Question {
                    pending: id,
                    kind: QuestionKind::Choice,
                    choices: labels,
                };
                (OutcomeKind::Asked, text, Some(question), trace)
            }
            Plan::Confirm {
                question,
                request,
                trace,
            } => {
                let id =
                    self.assist
                        .put(client, Pending::Confirm(request), now, simulate, house.lang);
                let q = Question {
                    pending: id,
                    kind: QuestionKind::Confirm,
                    choices: Vec::new(),
                };
                (OutcomeKind::Confirming, question, Some(q), trace)
            }
            Plan::NotUnderstood { reply, trace } => {
                (OutcomeKind::NotUnderstood, reply, None, trace)
            }
        };
        let prefix = tr(house.lang, "Simulation : ", "Simulation: ");
        if simulate && !text.starts_with(prefix) {
            text = format!("{prefix}{text}");
        }
        AssistTurn {
            id: new_id(),
            at: now,
            client: client.to_owned(),
            text: said,
            simulate,
            outcome,
            reply: text,
            question,
            trace,
            wrong: false,
        }
    }

    /// Runs the actions, lights together; one result per action, in order. A light already
    /// in the wanted state, or offline, is skipped. In Simulation the same checks run and the
    /// results are what a real run would report, but nothing is sent.
    async fn execute(
        self: &Arc<Self>,
        actions: &[Action],
        house: &House<'_>,
        now: u64,
        simulate: bool,
    ) -> Vec<Executed> {
        let failed = |english: String| {
            let said = reason(&english, house.lang).to_owned();
            (ActionResult::Failed(said), Some(english))
        };
        join_all(actions.iter().map(|action| async move {
            match action {
                Action::Light { entity, command }
                | Action::Cover { entity, command }
                | Action::Switch { entity, command }
                | Action::Media { entity, command }
                | Action::Speaker { entity, command }
                | Action::Vacuum { entity, command } => {
                    let Some(view) = house.entity(entity) else {
                        let unknown = tr(house.lang, "inconnue", "unknown");
                        return (ActionResult::Failed(unknown.into()), None);
                    };
                    if view.state.availability == Availability::Offline {
                        return (ActionResult::Offline, None);
                    }
                    if already_there(view, command) {
                        return (ActionResult::Skipped, None);
                    }
                    if simulate {
                        return (ActionResult::Ok, None);
                    }
                    match self.send_command(entity, command.clone()).await {
                        // A media player's echo carries the song the reply names.
                        Ok(response) if response.accepted => match response.state {
                            Some(state) if matches!(action, Action::Media { .. }) => {
                                match state.value {
                                    StateValue::MediaPlayer(player) => {
                                        (ActionResult::Echo(Box::new(player)), None)
                                    }
                                    _ => (ActionResult::Ok, None),
                                }
                            }
                            _ => (ActionResult::Ok, None),
                        },
                        Ok(response) => {
                            failed(response.reason.unwrap_or_else(|| "no response".into()))
                        }
                        Err(err) => failed(err.to_string()),
                    }
                }
                Action::Timer { area, secs } => {
                    if let Some((said, english)) = self.timer_blocked(area, house.lang) {
                        return (ActionResult::Failed(said), Some(english));
                    }
                    if !simulate {
                        self.start_timer(area, *secs, house.lang, now);
                    }
                    (ActionResult::Ok, None)
                }
                Action::CancelTimer { id } => {
                    if simulate || self.assist.timers.cancel(id) {
                        (ActionResult::Ok, None)
                    } else {
                        (ActionResult::Skipped, None)
                    }
                }
                Action::Setpoint { zone, setpoint } => {
                    if simulate {
                        return (ActionResult::Ok, None);
                    }
                    let ov = Override {
                        entity: None,
                        setpoint: Some(Setpoint::Temp(*setpoint)),
                        mode: None,
                        until: self.hand_hold_until(zone, now),
                        origin: OverrideOrigin::User,
                    };
                    match self.replace_climate_overrides(zone, ov).await {
                        Ok(()) => (ActionResult::Ok, None),
                        Err(err) => failed(err.to_string()),
                    }
                }
            }
        }))
        .await
    }

    /// The history database, when one is configured.
    fn assist_db(&self) -> Option<crate::history::db::Db> {
        self.history().and_then(|h| h.db().ok()).cloned()
    }

    /// Writes the turn to the database when there is one; a failure is logged, never
    /// returned: the memory log already has the turn.
    async fn log_turn(&self, turn: &AssistTurn) {
        let Some(db) = self.assist_db() else { return };
        match timeout(DB_TIMEOUT, db.insert_assist_turn(turn)).await {
            // The row is written in the background: a "Faux" tapped before it existed
            // updated nothing in the database, so carry the flag over now.
            Ok(Ok(())) if self.assist.turns().is_wrong(&turn.id) => {
                match timeout(DB_TIMEOUT, db.mark_assist_wrong(&turn.id)).await {
                    Ok(Ok(_)) => {}
                    Ok(Err(error)) => tracing::warn!(%error, "could not mark the assistant turn"),
                    Err(_) => tracing::warn!("marking the assistant turn timed out"),
                }
            }
            Ok(Ok(())) => {}
            Ok(Err(error)) => tracing::warn!(%error, "could not log the assistant turn"),
            Err(_) => tracing::warn!("logging the assistant turn timed out"),
        }
    }

    /// Up to `limit` turns, newest first, older than turn `before` when given: from the
    /// database when it answers (`kept`), else from the memory log. `more` says older turns
    /// exist.
    pub async fn assist_turns(&self, limit: usize, before: Option<&str>) -> AssistTurns {
        if let Some(db) = self.assist_db() {
            let wanted = i64::try_from(limit).unwrap_or(i64::MAX);
            match timeout(DB_TIMEOUT, db.assist_turns(wanted, before)).await {
                Ok(Ok((turns, more))) => {
                    return AssistTurns {
                        turns,
                        kept: true,
                        more,
                    };
                }
                Ok(Err(error)) => tracing::warn!(%error, "could not read the assistant turns"),
                Err(_) => tracing::warn!("reading the assistant turns timed out"),
            }
        }
        let (turns, more) = self.assist.turns().page(limit, before);
        AssistTurns {
            turns,
            kept: false,
            more,
        }
    }

    /// Flags a turn as wrongly understood, in memory and in the database.
    pub async fn assist_mark_wrong(&self, id: &str) -> Result<(), HubError> {
        let mut found = self.assist.turns().mark_wrong(id);
        if let Some(db) = self.assist_db() {
            match timeout(DB_TIMEOUT, db.mark_assist_wrong(id)).await {
                Ok(Ok(marked)) => found |= marked,
                Ok(Err(error)) => tracing::warn!(%error, "could not mark the assistant turn"),
                Err(_) => tracing::warn!("marking the assistant turn timed out"),
            }
        }
        if found {
            Ok(())
        } else {
            Err(HubError::UnknownTurn(id.to_owned()))
        }
    }
}

/// Default number of assistant turns a read returns.
const TURNS_DEFAULT: usize = 50;
/// Most assistant turns a read returns.
const TURNS_MAX: usize = 200;

/// The turns a read asks for: 50 when `limit` is absent, 200 at most. REST and MCP both use it.
pub fn assist_turn_limit(limit: Option<usize>) -> usize {
    limit.unwrap_or(TURNS_DEFAULT).min(TURNS_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nidoo_assist::Request;
    use nidoo_assist::intent::Intent;

    #[test]
    fn assist_turn_limit_defaults_and_caps() {
        assert_eq!(assist_turn_limit(None), 50);
        assert_eq!(assist_turn_limit(Some(500)), 200);
        assert_eq!(assist_turn_limit(Some(0)), 0);
        assert_eq!(assist_turn_limit(Some(7)), 7);
    }

    fn confirm() -> Pending {
        Pending::Confirm(Request::new(Intent::ReadTemp {
            room: vec![],
            outdoor: true,
        }))
    }

    /// The fixture house's siren, turned on: what a future alarm intent would do.
    fn siren_on() -> Plan {
        Plan::Act {
            actions: vec![Action::Switch {
                entity: "switch_sirene".into(),
                command: Command::TurnOn {
                    brightness: None,
                    color: None,
                    effect: None,
                    color_temp: None,
                },
            }],
            done: nidoo_assist::Done::Mute {
                area: "garage".into(),
                on: false,
            },
            trace: Default::default(),
        }
    }

    #[test]
    fn a_satellite_turn_goes_through_the_voice_gate() {
        let f = nidoo_assist::fixture::house();
        let refused = gate_heard("satellite:0123456789ab", siren_on(), &f.house());
        assert!(
            matches!(&refused, Plan::Answer { reply, .. } if reply.contains("voix")),
            "{refused:?}"
        );
        // Typed on the web or sent over MCP: the gate is for voice only.
        for client in ["0123456789abcdef", "mcp"] {
            assert_eq!(gate_heard(client, siren_on(), &f.house()), siren_on());
        }
    }

    #[test]
    fn a_stale_id_leaves_the_current_question() {
        let state = AssistState::default();
        let id = state.put("c", confirm(), 100, false, Lang::Fr);
        assert!(matches!(state.take("c", "old", 101), Taken::Superseded));
        assert!(matches!(state.take("c", &id, 102), Taken::Open(..)));
        assert!(matches!(state.take("c", &id, 103), Taken::Gone));
    }

    #[test]
    fn a_tap_and_a_typed_answer_have_one_winner() {
        let state = AssistState::default();
        let id = state.put("c", confirm(), 100, false, Lang::Fr);
        assert!(state.close("c", 101).is_some());
        assert!(matches!(state.take("c", &id, 101), Taken::Gone));
        let id = state.put("c", confirm(), 100, false, Lang::Fr);
        assert!(matches!(state.take("c", &id, 101), Taken::Open(..)));
        assert!(state.close("c", 101).is_none());
    }

    #[test]
    fn an_expired_question_is_gone() {
        let state = AssistState::default();
        let id = state.put("c", confirm(), 100, false, Lang::Fr);
        assert!(matches!(
            state.take("c", &id, 100 + PENDING_TTL_S),
            Taken::Gone
        ));
        state.put("c", confirm(), 100, false, Lang::Fr);
        assert!(state.close("c", 100 + PENDING_TTL_S).is_none());
    }

    #[test]
    fn other_clients_expired_slots_are_pruned() {
        let state = AssistState::default();
        for i in 0..10 {
            state.put(&format!("gone-{i}"), confirm(), 100, false, Lang::Fr);
        }
        assert_eq!(state.len(), 10);
        state.put("fresh", confirm(), 100 + PENDING_TTL_S, false, Lang::Fr);
        assert_eq!(state.len(), 1);
        state.put("other", confirm(), 100 + PENDING_TTL_S, false, Lang::Fr);
        let _ = state.take("fresh", "x", 100 + 2 * PENDING_TTL_S);
        assert_eq!(state.len(), 0);
    }

    #[test]
    fn the_slots_are_capped_and_the_oldest_go() {
        let state = AssistState::default();
        state.put("first", confirm(), 100, false, Lang::Fr);
        for i in 0..MAX_SLOTS + 10 {
            state.put(&format!("c{i}"), confirm(), 150, false, Lang::Fr);
        }
        assert_eq!(state.len(), MAX_SLOTS);
        assert!(state.close("first", 151).is_none());
        let last = MAX_SLOTS + 9;
        assert!(state.close(&format!("c{last}"), 151).is_some());
    }

    #[test]
    fn refusals_are_told_in_french() {
        assert_eq!(
            reason_fr("no state change within 50 ms"),
            "pas de réponse de l'appareil"
        );
        assert_eq!(reason_fr("Led: no echo"), "pas de réponse de l'appareil");
        assert_eq!(reason_fr("groups disabled"), "les groupes sont désactivés");
        assert_eq!(
            reason_fr("publish: broker link down"),
            "le lien avec le broker est coupé"
        );
        assert_eq!(
            reason_fr("rejected: zone is not active"),
            "la zone n'est pas active"
        );
        assert_eq!(reason_fr("something new"), "refusé par le hub");
    }
}
