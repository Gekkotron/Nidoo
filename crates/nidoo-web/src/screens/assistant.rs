//! `/assistant`: type a sentence, read the hub's reply, answer its question with a tap, and see
//! how the sentence was understood. Sentences are read, and replies written by the hub, in the
//! page's language (French or English). When the hub has a speech model for that language, each
//! new reply is read aloud (a header switch turns that off, per browser) and ▶ reads one again.
//!
//! The same conversation opens from the floating button on every other page, as a small panel
//! ([`AssistChat`] with `compact`): the turns and the field, without the trace or Simulation.

use leptos::prelude::*;
use leptos::task::spawn_local;
use nidoo_api::SpeechRequest;
use nidoo_assist::pending::PENDING_TTL_S;
use nidoo_assist::view::{
    AssistRequest, AssistTurn, AssistTurns, OutcomeKind, PendingReply, Question, QuestionKind,
    TeachShortcut, Trace,
};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

use crate::api::assist::{get_turns, mark_wrong, post_assist, teach};
use crate::api::tts;
use crate::components::toast::Toasts;
use crate::i18n::{
    AssistSettingsText, AssistantText, Lang, assist_settings_text, assistant_text, use_lang,
};
use crate::icons::{EXPAND, GEAR, PLAY, SPEAKER, SPEAKER_OFF};

/// The language code a reply in `lang` is spoken in.
fn speech_code(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "en",
        Lang::Fr => "fr",
    }
}

/// The id this browser gives the hub, so its pending question is its own.
const CLIENT_KEY: &str = "nidoo.assist.client";
/// Whether the Simulation switch is on, per browser.
const SIMULATE_KEY: &str = "nidoo.assist.simulate";
/// How many past turns the page shows when it opens.
const LIMIT: u32 = 50;
/// The sentences sent from this browser, oldest first, for the up arrow.
const HISTORY_KEY: &str = "nidoo.assist.history";
/// How many sent sentences the up arrow can reach.
const HISTORY_MAX: usize = 50;
/// Where this browser last cleared the conversation (a [`ClearMark`]).
const CLEARED_KEY: &str = "nidoo.assist.cleared";
/// Whether replies are read aloud, per browser: `"0"` when turned off, on otherwise.
const SPEAK_KEY: &str = "nidoo.assist.speak";
/// A tenth of a second of silence. Played on the click or key that sends a sentence, it lets
/// Safari play the reply that arrives later on the same element.
const SILENCE: &str = "data:audio/wav;base64,UklGRnQAAABXQVZFZm10IBAAAAABAAEAQB8AAEAfAAABAAgAZGF0YVAAAACAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgA==";

/// The sentences sent, browsed with the arrows as in a shell: up for older, down for newer,
/// and down past the newest gives back the sentence being typed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    /// Oldest first.
    sent: Vec<String>,
    /// The sentence shown while browsing, and the one typed before browsing began.
    browsing: Option<(usize, String)>,
}

impl History {
    pub fn new(sent: Vec<String>) -> Self {
        let mut h = Self::default();
        for s in sent {
            h.push(s);
        }
        h
    }

    pub fn sent(&self) -> &[String] {
        &self.sent
    }

    /// Keeps a sent sentence (once when said twice in a row) and stops browsing.
    pub fn push(&mut self, sentence: String) {
        self.browsing = None;
        if sentence.is_empty() || self.sent.last() == Some(&sentence) {
            return;
        }
        self.sent.push(sentence);
        if self.sent.len() > HISTORY_MAX {
            self.sent.remove(0);
        }
    }

    /// The older sentence to show, `typed` being the field's text; `None` when there is none.
    pub fn up(&mut self, typed: &str) -> Option<String> {
        let at = match &self.browsing {
            None if self.sent.is_empty() => return None,
            None => self.sent.len() - 1,
            Some((0, _)) => return None,
            Some((at, _)) => at - 1,
        };
        let draft = self
            .browsing
            .take()
            .map_or_else(|| typed.to_owned(), |(_, d)| d);
        self.browsing = Some((at, draft));
        Some(self.sent[at].clone())
    }

    /// The newer sentence to show, or the one typed before browsing; `None` when not browsing.
    pub fn down(&mut self) -> Option<String> {
        let (at, draft) = self.browsing.take()?;
        if at + 1 < self.sent.len() {
            self.browsing = Some((at + 1, draft));
            Some(self.sent[at + 1].clone())
        } else {
            Some(draft)
        }
    }

    /// The field was edited: the shown sentence becomes the one being typed.
    pub fn edited(&mut self) {
        self.browsing = None;
    }
}

fn stored_history() -> History {
    let sent = storage()
        .and_then(|s| s.get_item(HISTORY_KEY).ok().flatten())
        .and_then(|v| serde_json::from_str::<Vec<String>>(&v).ok())
        .unwrap_or_default();
    History::new(sent)
}

fn store_history(h: &History) {
    if let (Some(s), Ok(v)) = (storage(), serde_json::to_string(h.sent())) {
        let _ = s.set_item(HISTORY_KEY, &v);
    }
}

/// The newest turn when the conversation was cleared: it and the older ones stay hidden in this
/// browser. The hub keeps them all, and the up arrow still reaches the sentences.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ClearMark {
    pub id: String,
    /// Hub Unix seconds.
    pub at: u64,
}

impl ClearMark {
    /// The mark for clearing `turns` (oldest first); `None` when there is nothing to clear.
    pub fn of(turns: &[AssistTurn]) -> Option<Self> {
        turns.last().map(|t| Self {
            id: t.id.clone(),
            at: t.at,
        })
    }
}

/// Adds the `fresh` turns not yet in `list` (oldest first) and keeps `list` in time order;
/// the copy already shown wins. Whether any turn was added.
pub fn add_turns(list: &mut Vec<AssistTurn>, fresh: Vec<AssistTurn>) -> bool {
    let before = list.len();
    for turn in fresh {
        if !list.iter().any(|t| t.id == turn.id) {
            list.push(turn);
        }
    }
    if list.len() == before {
        return false;
    }
    // Stable: turns said in the same second keep the order they arrived in.
    list.sort_by_key(|t| t.at);
    true
}

/// The turns (oldest first) said after the clear `mark`: those after the marked turn, or, once
/// it is no longer listed, those from a later second.
pub fn after_clear(mut turns: Vec<AssistTurn>, mark: Option<&ClearMark>) -> Vec<AssistTurn> {
    let Some(mark) = mark else {
        return turns;
    };
    match turns.iter().position(|t| t.id == mark.id) {
        Some(at) => turns.split_off(at + 1),
        None => {
            turns.retain(|t| t.at > mark.at);
            turns
        }
    }
}

/// Puts the `older` page (newest first, as the hub sends it) in front of `list`, oldest first,
/// without the turns already in `list`. Hub order is kept: turns of one second are not re-sorted.
/// The page is cut at the clear `mark` like `after_clear` does; whether it cut anything, which
/// means no older turn may be shown.
pub fn add_older(
    list: &mut Vec<AssistTurn>,
    older: Vec<AssistTurn>,
    mark: Option<&ClearMark>,
) -> bool {
    let page: Vec<AssistTurn> = older.into_iter().rev().collect();
    let received = page.len();
    let mut page = after_clear(page, mark);
    // Before the dedupe, so a turn already shown never counts as a cut.
    let cut = mark.is_some() && page.len() != received;
    page.retain(|t| !list.iter().any(|s| s.id == t.id));
    list.splice(0..0, page);
    cut
}

/// Whether the older-turns button shows after loading the newest page: the hub has more and the
/// clear mark did not cut the page (`fresh_len` turns shown of `kept_len` received).
pub fn newest_shows_more(fresh_len: usize, kept_len: usize, more: bool) -> bool {
    more && fresh_len == kept_len
}

fn stored_clear_mark() -> Option<ClearMark> {
    storage()
        .and_then(|s| s.get_item(CLEARED_KEY).ok().flatten())
        .and_then(|v| serde_json::from_str(&v).ok())
}

fn store_clear_mark(mark: &ClearMark) {
    if let (Some(s), Ok(v)) = (storage(), serde_json::to_string(mark)) {
        let _ = s.set_item(CLEARED_KEY, &v);
    }
}

/// Brings the newest turn into view once it is drawn.
fn show_newest() {
    request_animation_frame(|| {
        let last = document()
            .query_selector(".assist__turn:last-child")
            .ok()
            .flatten();
        if let Some(el) = last {
            let o = web_sys::ScrollIntoViewOptions::new();
            o.set_block(web_sys::ScrollLogicalPosition::Nearest);
            el.scroll_into_view_with_scroll_into_view_options(&o);
        }
    });
}

/// The turn at the top of `list` and where it is on screen, before older turns go above it.
fn top_turn(list: &web_sys::Element) -> Option<(web_sys::Element, f64)> {
    let first = list.query_selector(".assist__turn").ok().flatten()?;
    let top = first.get_bounding_client_rect().top();
    Some((first, top))
}

/// Once the older turns are drawn, scrolls so the turn noted by [`top_turn`] is back where it
/// was: the nearest scrolling ancestor (the panel's list, or the page) moves by what it moved.
fn keep_in_place((turn, top): (web_sys::Element, f64)) {
    request_animation_frame(move || {
        // Closed in the meantime: a detached turn would scroll the page by a bogus amount.
        if !turn.is_connected() {
            return;
        }
        let moved = turn.get_bounding_client_rect().top() - top;
        if moved == 0.0 {
            return;
        }
        let window = web_sys::window();
        let mut at = turn.parent_element();
        let scroller = loop {
            let Some(el) = at else {
                break document().scrolling_element();
            };
            let overflow = window
                .as_ref()
                .and_then(|w| w.get_computed_style(&el).ok().flatten())
                .and_then(|style| style.get_property_value("overflow-y").ok())
                .unwrap_or_default();
            if overflow == "auto" || overflow == "scroll" {
                break Some(el);
            }
            at = el.parent_element();
        };
        if let Some(scroller) = scroller {
            scroller.set_scroll_top(scroller.scroll_top() + moved.round() as i32);
        }
    });
}

/// Once drawn, moves the keyboard focus to the first (oldest) turn of `list`, without scrolling:
/// the older-turns button it was on is gone.
fn focus_first_turn(list: web_sys::Element) {
    request_animation_frame(move || {
        let Some(first) = list.query_selector(".assist__turn").ok().flatten() else {
            return;
        };
        if !first.is_connected() {
            return;
        }
        // A list item takes focus only with a `tabindex`; -1 keeps it out of the Tab order.
        let _ = first.set_attribute("tabindex", "-1");
        if let Ok(first) = first.dyn_into::<web_sys::HtmlElement>() {
            let o = web_sys::FocusOptions::new();
            o.set_prevent_scroll(true);
            let _ = first.focus_with_options(&o);
        }
    });
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window().and_then(|w| w.local_storage().ok().flatten())
}

/// Where a turn came from when a satellite heard it (`satellite:<sid>`): the satellite's name
/// and room, its id when the house does not know it; `None` for a browser.
pub fn turn_source(
    client: &str,
    entities: &std::collections::BTreeMap<String, nidoo_api::EntityView>,
    areas: &[nidoo_api::AreaView],
) -> Option<String> {
    let sid = client.strip_prefix("satellite:")?;
    let volume = format!("{}{sid}_volume", nidoo_core::model::SOUND_DEVICE_PREFIX);
    let Some(entity) = entities.get(&volume) else {
        return Some(sid.to_owned());
    };
    let name = entity
        .device_name
        .clone()
        .unwrap_or_else(|| entity.name.clone());
    Some(match crate::format::room_name(areas, &entity.area) {
        Some(room) => format!("{name} · {room}"),
        None => name,
    })
}

/// This browser's client id, made once and kept in `localStorage` (a fresh one each visit
/// when storage is blocked).
fn client_id() -> String {
    if let Some(id) = storage()
        .and_then(|s| s.get_item(CLIENT_KEY).ok().flatten())
        .filter(|id| !id.is_empty())
    {
        return id;
    }
    let id: String = (0..16)
        .map(|_| char::from_digit((js_sys::Math::random() * 16.0) as u32 % 16, 16).unwrap_or('0'))
        .collect();
    if let Some(s) = storage() {
        let _ = s.set_item(CLIENT_KEY, &id);
    }
    id
}

fn stored_speak() -> bool {
    storage()
        .and_then(|s| s.get_item(SPEAK_KEY).ok().flatten())
        .is_none_or(|v| v != "0")
}

/// Whether a failed `play()` only means a newer clip took the element over.
fn superseded(err: &wasm_bindgen::JsValue) -> bool {
    js_sys::Reflect::get(err, &"name".into())
        .ok()
        .and_then(|name| name.as_string())
        .is_some_and(|name| name == "AbortError")
}

fn stored_simulate() -> bool {
    storage()
        .and_then(|s| s.get_item(SIMULATE_KEY).ok().flatten())
        .is_some_and(|v| v == "1")
}

/// How long the answer buttons of a question asked at `at` (hub Unix seconds) stay worth
/// showing, in milliseconds from `now_ms`: the hub forgets a question after
/// [`PENDING_TTL_S`]. Never more than the full window, whatever the two clocks say.
pub fn chip_window_ms(at: u64, now_ms: f64) -> f64 {
    let window = PENDING_TTL_S as f64 * 1000.0;
    ((at as f64 * 1000.0 + window) - now_ms).clamp(0.0, window)
}

/// Whether a turn can be taught a shortcut: a typed sentence the assistant did not understand,
/// or one the user marked wrong. A tapped answer or a simulation has nothing to teach.
pub fn can_teach(turn: &AssistTurn) -> bool {
    !turn.simulate
        && !turn.trace.tapped
        && (turn.outcome == OutcomeKind::NotUnderstood || turn.wrong)
}

/// `text` in the page language's quotes.
fn quoted(lang: Lang, text: &str) -> String {
    match lang {
        Lang::Fr => format!("« {text} »"),
        Lang::En => format!("\"{text}\""),
    }
}

/// The rows of the trace panel: label and value, the empty ones left out.
pub fn trace_rows(lang: Lang, trace: &Trace) -> Vec<(&'static str, String)> {
    let t = |k| assistant_text(lang, k);
    let mut rows = Vec::new();
    if let Some(s) = &trace.shortcut {
        rows.push((
            t(AssistantText::Shortcut),
            format!("{} → {}", quoted(lang, &s.phrase), quoted(lang, &s.means)),
        ));
    }
    let mut push = |k, v: Option<String>| {
        if let Some(v) = v.filter(|v| !v.is_empty()) {
            rows.push((t(k), v));
        }
    };
    push(AssistantText::Words, Some(trace.words.join(" ")));
    push(AssistantText::Intent, trace.intent.clone());
    push(
        AssistantText::Room,
        trace.room.as_ref().map(|room| match &trace.room_how {
            Some(how) => format!("{room} ({how})"),
            None => room.clone(),
        }),
    );
    push(AssistantText::Entities, Some(trace.entities.join(", ")));
    push(AssistantText::Value, trace.value.clone());
    push(AssistantText::Gate, trace.gate.clone());
    push(
        AssistantText::Actions,
        Some(
            trace
                .actions
                .iter()
                .map(|a| format!("{} → {} : {}", a.target, a.what, a.result))
                .collect::<Vec<_>>()
                .join(" · "),
        ),
    );
    push(
        AssistantText::Elapsed,
        Some(format!("{} µs", trace.elapsed_us)),
    );
    rows
}

/// The conversation, the field and the trace of the selected turn.
#[component]
pub fn AssistantScreen() -> impl IntoView {
    view! { <AssistChat /> }
}

/// The conversation and its field. The page adds the trace of the selected turn, Clear, the
/// settings gear and Simulation; `compact` (the floating button's panel) leaves them out, always
/// acts for real, and links to the page instead.
#[component]
pub fn AssistChat(#[prop(optional)] compact: bool) -> impl IntoView {
    let lang = use_lang();
    let lang_untracked = move || untrack(lang);
    let t = move |k| assistant_text(lang(), k);
    let toasts = use_context::<Toasts>();
    let client = StoredValue::new(client_id());
    // The satellite a spoken turn came from, by name and room (no house in some tests).
    let house = use_context::<crate::house::House>();
    // Bumped when the hub answers a turn: see the refetch below.
    let rev = house.as_ref().map(|h| h.assist_rev);
    let source = move |client: &str| {
        let house = house.as_ref()?;
        house.entities.with_untracked(|entities| {
            house
                .areas
                .with_untracked(|areas| turn_source(client, entities, areas))
        })
    };
    // Oldest first, as the conversation reads.
    let turns = RwSignal::new(Vec::<AssistTurn>::new());
    let kept = RwSignal::new(None::<bool>);
    // Whether the hub has turns older than the oldest shown: the "Load older turns" button.
    let more = RwSignal::new(false);
    let loading_older = RwSignal::new(false);
    // Once an older page is shown, only older pages say whether there are more: the newest
    // page's `more` counts the turns already shown above it.
    let paged_back = StoredValue::new(false);
    let list_ref = NodeRef::<leptos::html::Ol>::new();
    let older_ref = NodeRef::<leptos::html::Button>::new();
    let selected = RwSignal::new(None::<String>);
    let text = RwSignal::new(String::new());
    let simulate = RwSignal::new(stored_simulate());
    let busy = RwSignal::new(false);
    // Questions whose buttons are no longer offered: expired, or refused by the hub.
    let closed = RwSignal::new(Vec::<String>::new());
    // The turn last received from the hub and when (page clock, ms): its buttons are timed
    // from then, so a hub clock that differs from the browser's never hides them.
    let received = RwSignal::new(None::<(String, f64)>);
    let input = NodeRef::<leptos::html::Input>::new();
    let history = StoredValue::new(stored_history());
    // The languages the hub can speak the replies in (with a model), and whether this browser
    // wants it.
    let speakable = RwSignal::new(Vec::<String>::new());
    let can_speak =
        Memo::new(move |_| speakable.with(|codes| codes.iter().any(|c| c == speech_code(lang()))));
    let speak_on = RwSignal::new(stored_speak());
    let audio = NodeRef::<leptos::html::Audio>::new();

    spawn_local(async move {
        if let Ok(status) = tts::get_status().await
            && status.speech_built
        {
            let codes = status
                .languages
                .iter()
                .filter(|l| l.model.is_some())
                .map(|l| l.code.clone())
                .collect();
            let _ = speakable.try_set(codes);
        }
    });
    Effect::new(move |_| {
        let on = speak_on.get();
        if let Some(s) = storage() {
            let _ = s.set_item(SPEAK_KEY, if on { "1" } else { "0" });
        }
    });
    let hush = move || {
        if let Some(el) = audio.get_untracked() {
            let _ = el.pause();
        }
    };
    // Runs inside the click or key press, before any await: Safari plays later only on an
    // element that already played in a user gesture.
    let unlock = move || {
        if !can_speak.get_untracked() {
            return;
        }
        if let Some(el) = audio.get_untracked()
            && el.src().is_empty()
        {
            el.set_src(SILENCE);
            if let Ok(promise) = el.play() {
                spawn_local(async move {
                    let _ = JsFuture::from(promise).await;
                });
            }
        }
    };
    let say = move |text: String| {
        if text.trim().is_empty() {
            return;
        }
        let lang_now = lang_untracked();
        spawn_local(async move {
            let failed = match tts::speak(&SpeechRequest {
                text,
                language: Some(speech_code(lang_now).to_owned()),
                voice: None,
            })
            .await
            {
                Ok(ticket) => match audio.get_untracked() {
                    Some(el) => {
                        el.set_src(&ticket.url);
                        let refused = match el.play() {
                            Ok(promise) => JsFuture::from(promise)
                                .await
                                .err()
                                .filter(|err| !superseded(err)),
                            Err(err) => Some(err),
                        };
                        refused.map(|_| {
                            assist_settings_text(lang(), AssistSettingsText::PlayFailed).to_owned()
                        })
                    }
                    None => None,
                },
                Err(err) => Some(format!("{} {}", t(AssistantText::SpeakFailed), err.error)),
            };
            if let (Some(message), Some(toasts)) = (failed, toasts) {
                toasts.push(message);
            }
        });
    };

    // Loads the turns when the page opens, then again each time the hub answers someone (a
    // satellite, another page) or the link comes back: the new turns slide in at the bottom.
    Effect::new(move |_| {
        if let Some(rev) = rev {
            rev.track();
        }
        spawn_local(async move {
            let Ok(list) = get_turns(LIMIT, None).await else {
                return;
            };
            let mut fresh = list.turns;
            fresh.reverse();
            let fetched = fresh.len();
            let fresh = after_clear(fresh, stored_clear_mark().as_ref());
            if paged_back.try_get_value() == Some(false) {
                let _ = more.try_set(newest_shows_more(fresh.len(), fetched, list.more));
            }
            let mut added = false;
            let _ = turns.try_update(|shown| added = add_turns(shown, fresh));
            let _ = kept.try_set(Some(list.kept));
            if added {
                show_newest();
            }
        });
    });
    Effect::new(move |_| {
        if let Some(field) = input.get() {
            let _ = field.focus();
        }
    });
    Effect::new(move |_| {
        let on = simulate.get();
        if let Some(s) = storage() {
            let _ = s.set_item(SIMULATE_KEY, if on { "1" } else { "0" });
        }
    });

    // The panel has no Simulation switch to show the page's one is on, so it never simulates.
    let simulating = move || !compact && simulate.get_untracked();
    let submit = move |req: AssistRequest| {
        busy.set(true);
        let tapped = req.reply.as_ref().map(|reply| match reply {
            PendingReply::Choice { pending, .. }
            | PendingReply::Yes { pending }
            | PendingReply::No { pending } => pending.clone(),
        });
        spawn_local(async move {
            match post_assist(&req).await {
                // `try_`: the page may be gone by the time the hub answers.
                Ok(turn) => {
                    let id = turn.id.clone();
                    if can_speak.get_untracked() && speak_on.get_untracked() {
                        say(turn.reply.clone());
                    }
                    received.try_set(Some((id.clone(), js_sys::Date::now())));
                    turns.try_update(|list| add_turns(list, vec![turn]));
                    selected.try_set(Some(id));
                    // The sentence and its reply, wherever the conversation was scrolled to.
                    show_newest();
                    if kept.try_get_untracked() == Some(None) {
                        kept.try_set(Some(true));
                    }
                }
                Err(err) => {
                    // The hub no longer holds that question: stop offering its buttons.
                    if let Some(id) = tapped {
                        closed.try_update(|ids| ids.push(id));
                    }
                    if let Some(toasts) = toasts {
                        toasts.push(format!("{} {}", t(AssistantText::Failed), err.error));
                    }
                }
            }
            let _ = busy.try_set(false);
        });
    };
    let send_text = move || {
        let sentence = text.get_untracked().trim().to_owned();
        if sentence.is_empty() || busy.get_untracked() {
            return;
        }
        unlock();
        text.set(String::new());
        history.update_value(|h| {
            h.push(sentence.clone());
            store_history(h);
        });
        submit(AssistRequest {
            client: client.get_value(),
            text: Some(sentence),
            reply: None,
            simulate: simulating(),
            lang: Some(lang_untracked().core()),
        });
    };
    let answer = move |reply: PendingReply| {
        if busy.get_untracked() {
            return;
        }
        unlock();
        submit(AssistRequest {
            client: client.get_value(),
            text: None,
            reply: Some(reply),
            simulate: simulating(),
            lang: Some(lang_untracked().core()),
        });
    };

    // Only the latest turn's question can still be open, until it expires or the hub refuses it.
    let open_question = Memo::new(move |_| {
        turns.with(|list| {
            let last = list.last()?;
            let q = last.question.clone()?;
            closed
                .with(|ids| !ids.contains(&q.pending))
                .then_some((q, last.at, last.id.clone()))
        })
    });
    // The question's buttons go away when the hub forgets it.
    Effect::new(move |_| {
        if let Some((q, at, turn)) = open_question.get() {
            let now = js_sys::Date::now();
            let left = match received.get_untracked() {
                Some((id, ms)) if id == turn => chip_window_ms(0, now - ms),
                _ => chip_window_ms(at, now),
            };
            let id = q.pending;
            if left <= 0.0 {
                closed.try_update(|ids| ids.push(id));
            } else {
                set_timeout(
                    move || {
                        closed.try_update(|ids| ids.push(id));
                    },
                    std::time::Duration::from_millis(left as u64),
                );
            }
        }
    });
    let shown = Memo::new(move |_| {
        turns.with(|list| {
            let id = selected.get();
            id.and_then(|id| list.iter().find(|turn| turn.id == id).cloned())
                .or_else(|| list.last().cloned())
        })
    });
    // Hides the conversation in this browser; the hub and the up arrow keep it.
    let clear = move || {
        let Some(mark) = turns.with_untracked(|list| ClearMark::of(list)) else {
            return;
        };
        store_clear_mark(&mark);
        hush();
        turns.set(Vec::new());
        // Everything older is behind the mark now; the newest page decides again.
        more.set(false);
        paged_back.set_value(false);
        selected.set(None);
        if let Some(field) = input.get_untracked() {
            let _ = field.focus();
        }
    };
    // Shows the page of turns before the oldest one shown, above it, without moving the view.
    let load_older = move || {
        if loading_older.get_untracked() {
            return;
        }
        let Some(oldest) = turns.with_untracked(|list| list.first().map(|turn| turn.id.clone()))
        else {
            return;
        };
        loading_older.set(true);
        spawn_local(async move {
            let answer = get_turns(LIMIT, Some(&oldest)).await;
            // The chat may have closed (page left, panel shut) while the hub answered: nothing
            // to show or say then. Every read below stays `try_` all the same.
            if loading_older.try_get_untracked().is_none() {
                return;
            }
            // A database that did not answer makes the hub fall back to its memory, whose end
            // is not the end of the history: a failure too.
            let fell_back =
                |page: &AssistTurns| !page.kept && kept.try_get_untracked() == Some(Some(true));
            match answer {
                Ok(page) if !fell_back(&page) => {
                    let list = list_ref.try_get_untracked().flatten();
                    let anchor = list.as_ref().and_then(|ol| top_turn(ol));
                    let had_focus = older_ref
                        .try_get_untracked()
                        .flatten()
                        .is_some_and(|button| {
                            let active = document().active_element();
                            button.is_same_node(active.as_ref().map(AsRef::as_ref))
                        });
                    let mark = stored_clear_mark();
                    let mut cut = false;
                    let _ =
                        turns.try_update(|list| cut = add_older(list, page.turns, mark.as_ref()));
                    paged_back.try_set_value(true);
                    let at_end = !(page.more && !cut);
                    let _ = more.try_set(!at_end);
                    if let Some(anchor) = anchor {
                        keep_in_place(anchor);
                    }
                    // The button goes: keep the keyboard in the conversation, not on the page.
                    if at_end
                        && had_focus
                        && let Some(list) = list
                    {
                        focus_first_turn(list.into());
                    }
                }
                // The button stays for another try.
                failed => {
                    let detail = failed.err().map(|err| err.error);
                    if let Some(toasts) = toasts {
                        let said = t(AssistantText::Failed);
                        toasts.push(match detail {
                            Some(detail) => format!("{said} {detail}"),
                            None => said.to_owned(),
                        });
                    }
                }
            }
            let _ = loading_older.try_set(false);
        });
    };
    let mark = move |id: String| {
        spawn_local(async move {
            if mark_wrong(&id).await.is_ok() {
                turns.try_update(|list| {
                    if let Some(turn) = list.iter_mut().find(|turn| turn.id == id) {
                        turn.wrong = true;
                    }
                });
            }
        });
    };
    // The Teach form: the turn it is open on, what the user typed, the hub's refusal, and the
    // turns taught so far (page-local).
    let teaching = RwSignal::new(None::<String>);
    let means = RwSignal::new(String::new());
    let teach_error = RwSignal::new(None::<String>);
    let taught = RwSignal::new(Vec::<String>::new());
    let save_teach = move |turn: AssistTurn| {
        let sentence = means.get_untracked().trim().to_owned();
        if sentence.is_empty() {
            return;
        }
        let req = TeachShortcut {
            lang: turn.trace.lang.unwrap_or_else(|| lang_untracked().core()),
            phrase: turn.text,
            means: sentence,
        };
        let id = turn.id;
        spawn_local(async move {
            match teach(&req).await {
                Ok(_) => {
                    taught.try_update(|ids| ids.push(id));
                    let _ = teaching.try_set(None);
                    let _ = teach_error.try_set(None);
                }
                // The hub's message, as it sent it, in the language of the request.
                Err(err) => {
                    let _ = teach_error.try_set(Some(err.error));
                }
            }
        });
    };

    view! {
        <div class="assist" class:assist--panel=compact>
            <section class="assist__talk">
                <div class="assist__head">
                    {if compact {
                        view! { <h2 class="assist__title">{move || t(AssistantText::Title)}</h2> }
                            .into_any()
                    } else {
                        view! { <p class="assist__hint">{move || t(AssistantText::Hint)}</p> }
                            .into_any()
                    }}
                    <div class="assist__tools">
                        <Show when=move || can_speak.get()>
                            <button
                                type="button"
                                class="assist__speak"
                                aria-label=move || t(AssistantText::Speak)
                                aria-pressed=move || if speak_on.get() { "true" } else { "false" }
                                title=move || {
                                    t(if speak_on.get() {
                                        AssistantText::SpeakOn
                                    } else {
                                        AssistantText::SpeakOff
                                    })
                                }
                                inner_html=move || if speak_on.get() { SPEAKER } else { SPEAKER_OFF }
                                on:click=move |_| {
                                    let on = !speak_on.get_untracked();
                                    if on {
                                        unlock();
                                    } else {
                                        hush();
                                    }
                                    speak_on.set(on);
                                }
                            ></button>
                        </Show>
                        {if compact {
                            view! {
                                <a
                                    class="assist__settings assist__full"
                                    href="/assistant"
                                    aria-label=move || t(AssistantText::FullPage)
                                    title=move || t(AssistantText::FullPage)
                                    inner_html=EXPAND
                                ></a>
                            }
                                .into_any()
                        } else {
                            view! {
                                <a
                                    class="assist__settings"
                                    href="/settings#assistant"
                                    aria-label=move || assist_settings_text(lang(), AssistSettingsText::OpenSettings)
                                    title=move || assist_settings_text(lang(), AssistSettingsText::OpenSettings)
                                    inner_html=GEAR
                                ></a>
                                <button
                                    type="button"
                                    class="assist__clear"
                                    title=move || t(AssistantText::ClearHint)
                                    disabled=move || turns.with(Vec::is_empty)
                                    on:click=move |_| clear()
                                >
                                    {move || t(AssistantText::Clear)}
                                </button>
                            }
                                .into_any()
                        }}
                    </div>
                </div>
                <audio node_ref=audio class="assist__audio" preload="none"></audio>
                <Show when=move || kept.get() == Some(false)>
                    <p class="assist__note">{move || t(AssistantText::NotKept)}</p>
                </Show>
                // The panel's empty conversation says what can be asked, where the page's header does.
                <Show when=move || compact && turns.with(Vec::is_empty)>
                    <p class="assist__hint assist__empty">{move || t(AssistantText::Hint)}</p>
                </Show>
                // One scroller for the button and the turns: in the panel the button moves with
                // the conversation instead of staying pinned above it.
                <div class="assist__scroll">
                <Show when=move || more.get()>
                    // `aria-disabled`, not `disabled`, which would drop the keyboard focus;
                    // `load_older` ignores a click while a page is loading.
                    <button
                        node_ref=older_ref
                        type="button"
                        class="assist__older"
                        aria-disabled=move || loading_older.get().then_some("true")
                        on:click=move |_| load_older()
                    >
                        {move || t(AssistantText::LoadOlder)}
                    </button>
                </Show>
                <ol class="assist__turns" node_ref=list_ref>
                    <For
                        each=move || turns.get()
                        key=|turn| (turn.id.clone(), turn.wrong)
                        children=move |turn| {
                            let id = turn.id.clone();
                            let is_selected = {
                                let id = id.clone();
                                move || shown.with(|s| s.as_ref().is_some_and(|s| s.id == id))
                            };
                            view! {
                                <li
                                    class="assist__turn"
                                    class:assist__turn--selected=move || !compact && is_selected()
                                    class:assist__turn--wrong=turn.wrong
                                    on:click=move |_| selected.set(Some(id.clone()))
                                >
                                    {source(&turn.client).map(|from| {
                                        view! { <p class="assist__source">{from}</p> }
                                    })}
                                    <p class="assist__said">{turn.text.clone()}</p>
                                    <div class="assist__answer">
                                        <p class="assist__reply">{turn.reply.clone()}</p>
                                        <Show when=move || can_speak.get()>
                                            {
                                                let reply = turn.reply.clone();
                                                view! {
                                                    <button
                                                        type="button"
                                                        class="assist__play"
                                                        aria-label=move || t(AssistantText::Listen)
                                                        title=move || t(AssistantText::Listen)
                                                        inner_html=PLAY
                                                        on:click=move |ev| {
                                                            ev.stop_propagation();
                                                            unlock();
                                                            say(reply.clone());
                                                        }
                                                    ></button>
                                                }
                                            }
                                        </Show>
                                    </div>
                                </li>
                            }
                        }
                    />
                </ol>
                </div>
                {move || open_question.get().map(|(q, ..)| chips(q, lang(), answer))}
                <div class="assist__bar">
                    <input
                        node_ref=input
                        class="assist__input"
                        type="text"
                        autocomplete="off"
                        placeholder=move || t(AssistantText::Placeholder)
                        aria-label=move || t(AssistantText::Placeholder)
                        prop:value=move || text.get()
                        on:input=move |ev| {
                            history.update_value(History::edited);
                            text.set(event_target_value(&ev));
                        }
                        on:keydown=move |ev: web_sys::KeyboardEvent| {
                            if ev.is_composing() {
                                return;
                            }
                            let recalled = match ev.key().as_str() {
                                "Enter" => {
                                    ev.prevent_default();
                                    send_text();
                                    return;
                                }
                                "ArrowUp" => {
                                    let typed = text.get_untracked();
                                    history.try_update_value(|h| h.up(&typed)).flatten()
                                }
                                "ArrowDown" => history.try_update_value(History::down).flatten(),
                                _ => return,
                            };
                            ev.prevent_default();
                            if let Some(sentence) = recalled {
                                text.set(sentence);
                            }
                        }
                    />
                    <button
                        type="button"
                        class="assist__send"
                        disabled=move || busy.get()
                        on:click=move |_| send_text()
                    >
                        {move || t(AssistantText::Send)}
                    </button>
                </div>
                {(!compact).then(|| view! {
                    <label class="assist__simulate" title=move || t(AssistantText::SimulationHint)>
                        <input
                            type="checkbox"
                            prop:checked=move || simulate.get()
                            on:change=move |ev| simulate.set(event_target_checked(&ev))
                        />
                        <span>{move || t(AssistantText::Simulation)}</span>
                    </label>
                })}
            </section>
            {(!compact).then(|| view! {
            <aside class="assist__trace">
                <h2 class="assist__trace-title">{move || t(AssistantText::HowUnderstood)}</h2>
                {move || match shown.get() {
                    None => view! { <p class="assist__hint">{t(AssistantText::NoTrace)}</p> }
                        .into_any(),
                    Some(turn) => {
                        let rows = trace_rows(lang(), &turn.trace);
                        let id = turn.id.clone();
                        let wrong = turn.wrong;
                        let teachable = can_teach(&turn);
                        let turn_id = turn.id.clone();
                        let for_save = turn.clone();
                        view! {
                            <dl class="assist__rows">
                                {rows
                                    .into_iter()
                                    .map(|(label, value)| view! { <dt>{label}</dt><dd>{value}</dd> })
                                    .collect_view()}
                            </dl>
                            <button
                                type="button"
                                class="assist__wrong"
                                aria-pressed=if wrong { "true" } else { "false" }
                                disabled=wrong
                                on:click=move |_| mark(id.clone())
                            >
                                {if wrong {
                                    t(AssistantText::MarkedWrong)
                                } else {
                                    t(AssistantText::Wrong)
                                }}
                            </button>
                            {move || taught.with(|ids| ids.contains(&turn_id)).then(|| view! {
                                <p class="assist__taught">{t(AssistantText::Taught)}</p>
                            })}
                            {move || (teachable && !taught.with(|ids| ids.contains(&for_save.id))).then(|| {
                                let open_id = for_save.id.clone();
                                let shown_id = for_save.id.clone();
                                let save_turn = for_save.clone();
                                view! {
                                    <button
                                        type="button"
                                        class="assist__teach"
                                        on:click={move |_| {
                                            means.set(String::new());
                                            teach_error.set(None);
                                            teaching.set(Some(open_id.clone()));
                                        }}
                                    >
                                        {t(AssistantText::Teach)}
                                    </button>
                                    {move || (teaching.get().as_deref() == Some(shown_id.as_str())).then(|| {
                                        let save_turn = save_turn.clone();
                                        view! {
                                            <form
                                                class="assist__teach-form"
                                                on:submit={move |ev: web_sys::SubmitEvent| {
                                                    ev.prevent_default();
                                                    save_teach(save_turn.clone());
                                                }}
                                            >
                                                <label>
                                                    <span>{t(AssistantText::TeachMeans)}</span>
                                                    <input
                                                        type="text"
                                                        class="assist__teach-input"
                                                        prop:value=move || means.get()
                                                        on:input=move |ev| means.set(event_target_value(&ev))
                                                    />
                                                </label>
                                                {move || teach_error.get().map(|message| view! {
                                                    <p class="assist__teach-error" role="alert">{message}</p>
                                                })}
                                                <button type="submit" class="assist__teach-save">
                                                    {t(AssistantText::TeachSave)}
                                                </button>
                                                <button
                                                    type="button"
                                                    class="assist__teach-cancel"
                                                    on:click={move |_| teaching.set(None)}
                                                >
                                                    {t(AssistantText::TeachCancel)}
                                                </button>
                                            </form>
                                        }
                                    })}
                                }
                            })}
                        }
                            .into_any()
                    }
                }}
            </aside>
            })}
        </div>
    }
}

/// The answer buttons of a pending question: its choices, or Yes / No.
fn chips(q: Question, lang: Lang, answer: impl Fn(PendingReply) + Copy + 'static) -> impl IntoView {
    let pending = q.pending.clone();
    let buttons: Vec<(String, PendingReply)> = match q.kind {
        QuestionKind::Choice => q
            .choices
            .iter()
            .enumerate()
            .map(|(choice, label)| {
                (
                    label.clone(),
                    PendingReply::Choice {
                        pending: pending.clone(),
                        choice,
                    },
                )
            })
            .collect(),
        QuestionKind::Confirm => vec![
            (
                assistant_text(lang, AssistantText::Yes).to_owned(),
                PendingReply::Yes {
                    pending: pending.clone(),
                },
            ),
            (
                assistant_text(lang, AssistantText::No).to_owned(),
                PendingReply::No { pending },
            ),
        ],
    };
    view! {
        <div class="assist__chips">
            {buttons
                .into_iter()
                .map(|(label, reply)| {
                    view! {
                        <button
                            type="button"
                            class="assist__chip"
                            on:click=move |_| answer(reply.clone())
                        >
                            {label}
                        </button>
                    }
                })
                .collect_view()}
        </div>
    }
}

#[cfg(test)]
mod tests;
