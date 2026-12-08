#![cfg(target_arch = "wasm32")]
//! The Assistant page: the conversation, the answer chips, the trace panel and Faux, and where
//! the floating button shows, over a stubbed hub.

use leptos::prelude::{GetUntracked, Update};
use serde_json::{Value, json};
use wasm_bindgen::JsCast;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

#[path = "support/fetch_stub.rs"]
mod fetch_stub;
use fetch_stub::FetchStub;

#[path = "support/assist_harness.rs"]
mod harness;
use harness::*;

#[wasm_bindgen_test]
async fn assistant_route_renders() {
    let stub = FetchStub::install();
    stub.reply("GET", TURNS, 200, r#"{"turns":[],"kept":false}"#);
    let m = mount();
    wait_for(&m.host, ".assist__input").await;
    settle().await;
    assert!(
        text(&m.host).contains("History is not kept"),
        "{} {:?}",
        text(&m.host),
        stub.requests()
    );
    assert!(find(&m.host, ".assist__simulate input").is_some());
}

#[wasm_bindgen_test]
async fn the_gear_opens_the_assistant_group_in_settings() {
    let stub = FetchStub::install();
    stub.reply("GET", TURNS, 200, r#"{"turns":[],"kept":false}"#);
    let m = mount();
    wait_for(&m.host, ".assist__settings").await;
    let gear = find(&m.host, ".assist__settings").unwrap();
    assert_eq!(
        gear.get_attribute("href").as_deref(),
        Some("/settings#assistant")
    );
}

#[wasm_bindgen_test]
async fn sending_shows_reply() {
    let stub = FetchStub::install();
    stub.reply("GET", TURNS, 200, r#"{"turns":[],"kept":true}"#);
    let answer = turn(
        "t1",
        "acted",
        "Salon réglé à 20 °C (avant 19 °C).",
        Value::Null,
    );
    stub.reply("POST", "/api/v1/assist", 200, &answer.to_string());
    let m = mount();
    wait_for(&m.host, ".assist__input").await;
    send(&m.host, "mets le salon à 20");
    wait_for(&m.host, ".assist__reply").await;
    assert!(text(&m.host).contains("Salon réglé à 20 °C"));
    let sent = posts(&stub);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["text"], "mets le salon à 20");
    assert_eq!(sent[0]["simulate"], false);
    assert!(!sent[0]["client"].as_str().unwrap().is_empty());
    assert!(!text(&m.host).contains("History is not kept"));
}

#[wasm_bindgen_test]
async fn confirm_chips_send_yes() {
    let stub = FetchStub::install();
    stub.reply("GET", TURNS, 200, r#"{"turns":[],"kept":true}"#);
    let asked = turn(
        "t1",
        "confirming",
        "Passer le Salon à 25 °C ?",
        json!({ "pending": "p1", "kind": "confirm", "choices": [] }),
    );
    stub.reply("POST", "/api/v1/assist", 200, &asked.to_string());
    let m = mount();
    wait_for(&m.host, ".assist__input").await;
    send(&m.host, "mets le salon à 25");
    wait_for(&m.host, ".assist__chip").await;
    let chips = all(&m.host, ".assist__chip");
    let labels: Vec<String> = chips.iter().map(|c| c.text_content().unwrap()).collect();
    assert_eq!(labels, ["Yes", "No"]);
    chips[0].click();
    settle().await;
    settle().await;
    let sent = posts(&stub);
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!(sent[1]["reply"], json!({ "type": "yes", "pending": "p1" }));
    assert!(sent[1]["text"].is_null());
}

#[wasm_bindgen_test]
async fn choice_chips_send_the_index() {
    let stub = FetchStub::install();
    stub.reply("GET", TURNS, 200, r#"{"turns":[],"kept":true}"#);
    let asked = turn(
        "t1",
        "asked",
        "Dans quelle pièce ? Salon ou Bureau.",
        json!({ "pending": "p2", "kind": "choice", "choices": ["Salon", "Bureau"] }),
    );
    stub.reply("POST", "/api/v1/assist", 200, &asked.to_string());
    let m = mount();
    wait_for(&m.host, ".assist__input").await;
    send(&m.host, "mets le chauffage à 20");
    wait_for(&m.host, ".assist__chip").await;
    let chips = all(&m.host, ".assist__chip");
    assert_eq!(chips[1].text_content().unwrap(), "Bureau");
    chips[1].click();
    settle().await;
    settle().await;
    let sent = posts(&stub);
    assert_eq!(
        sent[1]["reply"],
        json!({ "type": "choice", "pending": "p2", "choice": 1 })
    );
}

#[wasm_bindgen_test]
async fn an_expired_question_shows_no_chips() {
    let stub = FetchStub::install();
    let mut old = turn(
        "t0",
        "confirming",
        "Passer le Salon à 25 °C ?",
        json!({ "pending": "p0", "kind": "confirm", "choices": [] }),
    );
    // Asked long ago: the hub forgot it.
    old["at"] = json!(1000u64);
    stub.reply(
        "GET",
        TURNS,
        200,
        &json!({ "turns": [old], "kept": true }).to_string(),
    );
    let m = mount();
    wait_for(&m.host, ".assist__reply").await;
    settle().await;
    assert!(
        find(&m.host, ".assist__chip").is_none(),
        "{}",
        text(&m.host)
    );
}

#[wasm_bindgen_test]
async fn chips_go_when_the_hub_refuses_the_question() {
    let stub = FetchStub::install();
    stub.reply("GET", TURNS, 200, r#"{"turns":[],"kept":true}"#);
    let asked = turn(
        "t1",
        "confirming",
        "Passer le Salon à 25 °C ?",
        json!({ "pending": "p1", "kind": "confirm", "choices": [] }),
    );
    stub.reply("POST", "/api/v1/assist", 200, &asked.to_string());
    let m = mount();
    wait_for(&m.host, ".assist__input").await;
    send(&m.host, "mets le salon à 25");
    wait_for(&m.host, ".assist__chip").await;
    // The hub no longer knows the question: the next post is refused.
    stub.reply(
        "POST",
        "/api/v1/assist",
        422,
        r#"{"error":"question expired"}"#,
    );
    all(&m.host, ".assist__chip")[0].click();
    settle().await;
    settle().await;
    assert!(
        find(&m.host, ".assist__chip").is_none(),
        "{}",
        text(&m.host)
    );
}

#[wasm_bindgen_test]
async fn trace_panel_shows_value() {
    let stub = FetchStub::install();
    let past = turn("t0", "acted", "Salon réglé à 18,5 °C.", Value::Null);
    stub.reply(
        "GET",
        TURNS,
        200,
        &json!({ "turns": [past], "kept": true }).to_string(),
    );
    let m = mount();
    wait_for(&m.host, ".assist__trace dd").await;
    let panel = find(&m.host, ".assist__trace")
        .unwrap()
        .text_content()
        .unwrap();
    assert!(panel.contains("19 − 0,5 = 18,5 °C"), "{panel}");
    assert!(panel.contains("hors de 16–23 °C"), "{panel}");
    assert!(panel.contains("consigne 25 °C"), "{panel}");
    assert!(panel.contains("mots : salon"), "{panel}");
}

#[wasm_bindgen_test]
async fn faux_marks_turn() {
    let stub = FetchStub::install();
    let past = turn("t0", "acted", "Salon réglé à 18,5 °C.", Value::Null);
    stub.reply(
        "GET",
        TURNS,
        200,
        &json!({ "turns": [past], "kept": true }).to_string(),
    );
    stub.reply("POST", "/api/v1/assist/turns/t0/wrong", 204, "");
    let m = mount();
    let button = wait_for(&m.host, ".assist__wrong").await;
    assert_eq!(button.text_content().unwrap(), "Wrong");
    button.click();
    settle().await;
    settle().await;
    assert!(
        stub.requests()
            .iter()
            .any(|r| r.method == "POST" && r.url == "/api/v1/assist/turns/t0/wrong")
    );
    let button = find(&m.host, ".assist__wrong").unwrap();
    assert_eq!(button.text_content().unwrap(), "Marked wrong");
    assert_eq!(
        button.get_attribute("aria-pressed").as_deref(),
        Some("true")
    );
}

#[wasm_bindgen_test]
async fn teach_from_a_not_understood_turn() {
    let stub = FetchStub::install();
    let missed = turn("t0", "not_understood", "Je n'ai pas compris.", Value::Null);
    stub.reply(
        "GET",
        TURNS,
        200,
        &json!({ "turns": [missed], "kept": true }).to_string(),
    );
    stub.reply(
        "PUT",
        "/api/v1/assist/shortcuts",
        422,
        r#"{"error":"That sentence is not understood either."}"#,
    );
    let m = mount();
    let button = wait_for(&m.host, ".assist__teach").await;
    assert_eq!(button.text_content().unwrap(), "Teach");
    assert!(find(&m.host, ".assist__teach-input").is_none());
    button.click();
    settle().await;
    let field: web_sys::HtmlInputElement = wait_for(&m.host, ".assist__teach-input")
        .await
        .unchecked_into();
    field.set_value("éteins le salon");
    let init = web_sys::EventInit::new();
    init.set_bubbles(true);
    field
        .dispatch_event(&web_sys::Event::new_with_event_init_dict("input", &init).unwrap())
        .unwrap();
    find(&m.host, ".assist__teach-save").unwrap().click();
    wait_for(&m.host, ".assist__teach-error").await;
    assert_eq!(
        text(&find(&m.host, ".assist__teach-error").unwrap()),
        "That sentence is not understood either."
    );
    // The form stays open for another try.
    assert!(find(&m.host, ".assist__teach-input").is_some());
    let put = stub
        .requests()
        .into_iter()
        .find(|r| r.method == "PUT" && r.url == "/api/v1/assist/shortcuts")
        .expect("the teach request");
    let body: Value = serde_json::from_str(&put.body).unwrap();
    assert_eq!(body["phrase"], "mets le salon à 25");
    assert_eq!(body["means"], "éteins le salon");
}

#[wasm_bindgen_test]
async fn a_taught_turn_shows_it_and_loses_the_button() {
    let stub = FetchStub::install();
    let missed = turn("t0", "not_understood", "Je n'ai pas compris.", Value::Null);
    stub.reply(
        "GET",
        TURNS,
        200,
        &json!({ "turns": [missed], "kept": true }).to_string(),
    );
    stub.reply(
        "PUT",
        "/api/v1/assist/shortcuts",
        200,
        r#"{"id":"s1","lang":"fr","phrase":"mets le salon à 25","means":"éteins le salon","at":1800000000}"#,
    );
    let m = mount();
    wait_for(&m.host, ".assist__teach").await.click();
    settle().await;
    let field: web_sys::HtmlInputElement = wait_for(&m.host, ".assist__teach-input")
        .await
        .unchecked_into();
    field.set_value("éteins le salon");
    let init = web_sys::EventInit::new();
    init.set_bubbles(true);
    field
        .dispatch_event(&web_sys::Event::new_with_event_init_dict("input", &init).unwrap())
        .unwrap();
    find(&m.host, ".assist__teach-save").unwrap().click();
    wait_for(&m.host, ".assist__taught").await;
    assert_eq!(
        text(&find(&m.host, ".assist__taught").unwrap()),
        "Shortcut learned"
    );
    assert!(find(&m.host, ".assist__teach-input").is_none());
    assert!(find(&m.host, ".assist__teach").is_none());
}

// The floating button.

#[wasm_bindgen_test]
async fn fab_hidden_on_assistant() {
    let stub = FetchStub::install();
    stub.reply("GET", TURNS, 200, r#"{"turns":[],"kept":true}"#);
    let m = mount_shell("/assistant");
    wait_for(&m.host, ".assist__input").await;
    assert!(find(&m.host, ".assist-fab").is_none());
}

#[wasm_bindgen_test]
async fn fab_hidden_while_the_drawer_is_out() {
    let stub = FetchStub::install();
    stub.reply("GET", TURNS, 200, r#"{"turns":[],"kept":true}"#);
    let m = mount_shell("/");
    wait_for(&m.host, ".assist-fab").await;
    find(&m.host, ".content-header__menu").unwrap().click();
    settle().await;
    assert!(find(&m.host, ".assist-fab").is_none());
}

// Older turns.

/// The page asked for before `t2`, the oldest turn shown (gloo-net's trailing `&`, see `TURNS`).
const OLDER: &str = "/api/v1/assist/turns?limit=50&before=t2&";

/// A past turn whose sentence is `said <id>`, said at `at`.
fn said(id: &str, at: u64) -> Value {
    let mut t = turn(id, "acted", &format!("reply {id}"), Value::Null);
    t["text"] = json!(format!("said {id}"));
    t["at"] = json!(at);
    t
}

/// A page of turns as the hub sends it (newest first).
fn page(turns: &[Value], more: bool) -> String {
    json!({ "turns": turns, "kept": true, "more": more }).to_string()
}

fn sentences(host: &web_sys::Element) -> Vec<String> {
    all(host, ".assist__said")
        .iter()
        .map(|e| e.text_content().unwrap_or_default())
        .collect()
}

fn gets(stub: &FetchStub, url: &str) -> usize {
    stub.requests()
        .iter()
        .filter(|r| r.method == "GET" && r.url == url)
        .count()
}

/// Waits up to 2 s for `url` to have been asked for `n` times.
async fn wait_gets(stub: &FetchStub, url: &str, n: usize) {
    for _ in 0..200 {
        if gets(stub, url) >= n {
            return;
        }
        gloo_timers::future::TimeoutFuture::new(10).await;
    }
    panic!(
        "{url} asked {} times: {:?}",
        gets(stub, url),
        stub.requests()
    );
}

#[wasm_bindgen_test]
async fn load_older_puts_turns_above_and_hides_at_the_end() {
    let stub = FetchStub::install();
    let (t1, t2, t3) = (said("t1", 1_000), said("t2", 2_000), said("t3", 3_000));
    stub.reply("GET", TURNS, 200, &page(&[t3, t2], true));
    stub.reply("GET", OLDER, 200, &page(&[t1], false));
    let m = mount();
    let button = wait_for(&m.host, ".assist__older").await;
    assert_eq!(button.text_content().unwrap(), "Load older turns");
    assert_eq!(sentences(&m.host), ["said t2", "said t3"]);
    // Pressed from the keyboard: focus must not fall to the page when the button goes.
    button.focus().unwrap();
    button.click();
    wait_gets(&stub, OLDER, 1).await;
    settle().await;
    settle().await;
    assert_eq!(
        sentences(&m.host),
        ["said t1", "said t2", "said t3"],
        "{:?}",
        stub.requests()
    );
    assert!(
        find(&m.host, ".assist__older").is_none(),
        "{}",
        text(&m.host)
    );
    let focused = web_sys::window()
        .unwrap()
        .document()
        .unwrap()
        .active_element()
        .unwrap();
    assert!(
        focused.class_list().contains("assist__turn")
            && focused.text_content().unwrap().contains("said t1"),
        "focus on {}",
        focused.outer_html()
    );
}

#[wasm_bindgen_test]
async fn no_button_without_more() {
    let stub = FetchStub::install();
    let (t2, t3) = (said("t2", 2_000), said("t3", 3_000));
    stub.reply("GET", TURNS, 200, &page(&[t3, t2], false));
    let m = mount();
    wait_for(&m.host, ".assist__said").await;
    settle().await;
    assert!(
        find(&m.host, ".assist__older").is_none(),
        "{}",
        text(&m.host)
    );
}

#[wasm_bindgen_test]
async fn a_pending_load_disables_the_button() {
    let stub = FetchStub::install();
    let (t2, t3) = (said("t2", 2_000), said("t3", 3_000));
    stub.reply("GET", TURNS, 200, &page(&[t3, t2], true));
    stub.hang("GET", OLDER);
    let m = mount();
    let button = wait_for(&m.host, ".assist__older").await;
    button.click();
    wait_gets(&stub, OLDER, 1).await;
    settle().await;
    let button = find(&m.host, ".assist__older").expect("still shown while loading");
    // Not `disabled`, which would drop the keyboard focus: the click does nothing instead.
    assert_eq!(
        button.get_attribute("aria-disabled").as_deref(),
        Some("true"),
        "{}",
        m.host.inner_html()
    );
    assert!(!button.has_attribute("disabled"));
    button.click();
    settle().await;
    settle().await;
    assert_eq!(gets(&stub, OLDER), 1, "{:?}", stub.requests());
}

#[wasm_bindgen_test]
async fn a_new_turn_keeps_the_older_turns() {
    let stub = FetchStub::install();
    let (t1, t2, t3, t4) = (
        said("t1", 1_000),
        said("t2", 2_000),
        said("t3", 3_000),
        said("t4", 4_000),
    );
    stub.reply("GET", TURNS, 200, &page(&[t3.clone(), t2.clone()], true));
    stub.reply("GET", OLDER, 200, &page(&[t1], false));
    let m = mount();
    wait_for(&m.host, ".assist__older").await.click();
    wait_gets(&stub, OLDER, 1).await;
    settle().await;
    settle().await;
    assert_eq!(sentences(&m.host), ["said t1", "said t2", "said t3"]);
    // A sentence is answered, and the hub's `AssistTurnAdded` makes the page reload the newest
    // page, which now has more older turns behind it than it shows.
    stub.reply("POST", "/api/v1/assist", 200, &t4.to_string());
    stub.reply("GET", TURNS, 200, &page(&[t4, t3, t2], true));
    send(&m.host, "said t4");
    wait_for(&m.host, ".assist__turn:nth-child(4)").await;
    m.house.assist_rev.update(|r| *r += 1);
    wait_gets(&stub, TURNS, 2).await;
    settle().await;
    settle().await;
    assert_eq!(
        sentences(&m.host),
        ["said t1", "said t2", "said t3", "said t4"],
        "{:?}",
        stub.requests()
    );
    assert!(
        find(&m.host, ".assist__older").is_none(),
        "{}",
        text(&m.host)
    );
}

#[wasm_bindgen_test]
async fn leaving_during_an_older_load_does_not_panic() {
    let stub = FetchStub::install();
    let (t1, t2, t3) = (said("t1", 1_000), said("t2", 2_000), said("t3", 3_000));
    stub.reply("GET", TURNS, 200, &page(&[t3, t2], true));
    // Answers once the chat is gone.
    stub.reply_after("GET", OLDER, 200, &page(&[t1], false), 200);
    // A panic in the page's task never reaches the test: it surfaces as an uncaught error.
    let errors = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let seen = errors.clone();
    let on_error = wasm_bindgen::closure::Closure::<dyn FnMut(web_sys::Event)>::new(
        move |ev: web_sys::Event| {
            let message = js_sys::Reflect::get(&ev, &"message".into())
                .ok()
                .and_then(|m| m.as_string())
                .unwrap_or_default();
            seen.borrow_mut().push(message);
        },
    );
    let window = web_sys::window().unwrap();
    window
        .add_event_listener_with_callback("error", on_error.as_ref().unchecked_ref())
        .unwrap();
    let m = mount();
    wait_for(&m.host, ".assist__older").await.click();
    wait_gets(&stub, OLDER, 1).await;
    let host = m.host.clone();
    drop(m);
    gloo_timers::future::TimeoutFuture::new(300).await;
    settle().await;
    settle().await;
    window
        .remove_event_listener_with_callback("error", on_error.as_ref().unchecked_ref())
        .unwrap();
    assert!(errors.borrow().is_empty(), "{:?}", errors.borrow());
    assert!(
        find(&host, ".assist__turn").is_none(),
        "{}",
        host.inner_html()
    );
}

#[wasm_bindgen_test]
async fn a_memory_page_after_a_kept_one_is_a_failed_load() {
    let stub = FetchStub::install();
    let (t1, t2, t3) = (said("t1", 1_000), said("t2", 2_000), said("t3", 3_000));
    stub.reply("GET", TURNS, 200, &page(&[t3, t2], true));
    // The database did not answer: the hub fell back to its memory, which ends early.
    stub.reply(
        "GET",
        OLDER,
        200,
        &json!({ "turns": [t1], "kept": false, "more": false }).to_string(),
    );
    let m = mount();
    wait_for(&m.host, ".assist__older").await.click();
    wait_gets(&stub, OLDER, 1).await;
    settle().await;
    settle().await;
    assert_eq!(sentences(&m.host), ["said t2", "said t3"]);
    let button = find(&m.host, ".assist__older").expect("kept for another try");
    assert_ne!(
        button.get_attribute("aria-disabled").as_deref(),
        Some("true")
    );
    let said: Vec<String> = m
        .toasts
        .0
        .get_untracked()
        .into_iter()
        .map(|t| t.text)
        .collect();
    assert!(
        said.iter()
            .any(|t| t.starts_with("The hub did not answer.")),
        "{said:?}"
    );
}

/// Removes the clear mark when the test ends, passed or not.
struct ForgetClear;

impl Drop for ForgetClear {
    fn drop(&mut self) {
        if let Some(s) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
            let _ = s.remove_item("nidoo.assist.cleared");
        }
    }
}

#[wasm_bindgen_test]
async fn a_clear_inside_the_newest_page_hides_the_button() {
    let stub = FetchStub::install();
    let (t2, t3) = (said("t2", 2_000), said("t3", 3_000));
    stub.reply("GET", TURNS, 200, &page(&[t3, t2], true));
    let _forget = ForgetClear;
    web_sys::window()
        .unwrap()
        .local_storage()
        .unwrap()
        .unwrap()
        .set_item("nidoo.assist.cleared", r#"{"id":"t2","at":2000}"#)
        .unwrap();
    let m = mount();
    wait_for(&m.host, ".assist__said").await;
    settle().await;
    // Everything older than t3 was cleared in this browser: nothing older to offer.
    assert_eq!(sentences(&m.host), ["said t3"]);
    assert!(
        find(&m.host, ".assist__older").is_none(),
        "{}",
        text(&m.host)
    );
}
