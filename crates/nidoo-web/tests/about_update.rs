#![cfg(target_arch = "wasm32")]

//! Settings → About: the "update available" note and the release-check switch.

use leptos::prelude::*;
use leptos::task::tick;
use leptos_router::components::Router;
use nidoo_web::house::House;
use nidoo_web::i18n::Lang;
use nidoo_web::screens::settings::AboutPage;
use serde_json::{Value, json};
use wasm_bindgen::JsCast;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

#[path = "support/fetch_stub.rs"]
mod fetch_stub;
use fetch_stub::FetchStub;

fn release(enabled: bool, available: bool) -> Value {
    json!({
        "current": "0.1.25",
        "enabled": enabled,
        "latest": "0.1.30",
        "available": available,
        "url": "https://github.com/Gekkotron/Nidoo/releases/tag/v0.1.30",
        "checkedAt": 1_700_000_000u64,
        "error": null,
    })
}

async fn mount() -> web_sys::Element {
    let document = web_sys::window().unwrap().document().unwrap();
    let host = document.create_element("div").unwrap();
    document.body().unwrap().append_child(&host).unwrap();
    std::mem::forget(leptos::mount::mount_to(
        host.clone().unchecked_into(),
        move || {
            provide_context(House::new());
            provide_context(RwSignal::new(Lang::En));
            provide_context(RwSignal::new(nidoo_web::theme::Theme::Auto));
            view! { <Router><AboutPage /></Router> }
        },
    ));
    tick().await;
    host
}

fn all(host: &web_sys::Element, selector: &str) -> Vec<web_sys::HtmlElement> {
    let nodes = host.query_selector_all(selector).unwrap();
    (0..nodes.length())
        .map(|i| nodes.item(i).unwrap().unchecked_into())
        .collect()
}

async fn settle() {
    tick().await;
    gloo_timers::future::TimeoutFuture::new(50).await;
    tick().await;
}

async fn wait_for(host: &web_sys::Element, selector: &str) {
    for _ in 0..80 {
        if !all(host, selector).is_empty() {
            break;
        }
        gloo_timers::future::TimeoutFuture::new(25).await;
    }
    assert!(!all(host, selector).is_empty(), "no {selector:?}");
    settle().await;
}

fn puts(stub: &FetchStub) -> Vec<fetch_stub::Recorded> {
    stub.requests()
        .into_iter()
        .filter(|r| r.method == "PUT" && r.url == "/api/v1/system/update")
        .collect()
}

#[wasm_bindgen_test]
async fn a_newer_release_shows_how_to_update() {
    let stub = FetchStub::install();
    stub.reply(
        "GET",
        "/api/v1/system/update",
        200,
        &release(true, true).to_string(),
    );
    let host = mount().await;
    wait_for(&host, ".about__update").await;
    let note = all(&host, ".about__update").remove(0);
    let text = note.text_content().unwrap();
    assert!(text.contains("v0.1.30 is available"), "{text}");
    assert!(text.contains("tools/update.sh"), "{text}");
    let link = note.query_selector("a").unwrap().expect("a link");
    assert_eq!(
        link.get_attribute("href").as_deref(),
        Some("https://github.com/Gekkotron/Nidoo/releases/tag/v0.1.30")
    );
}

#[wasm_bindgen_test]
async fn no_note_when_up_to_date() {
    let stub = FetchStub::install();
    stub.reply(
        "GET",
        "/api/v1/system/update",
        200,
        &release(true, false).to_string(),
    );
    let host = mount().await;
    wait_for(&host, "[role=switch]").await;
    assert!(all(&host, ".about__update").is_empty());
}

#[wasm_bindgen_test]
async fn the_switch_turns_the_check_off_and_hides_the_note() {
    let stub = FetchStub::install();
    stub.reply(
        "GET",
        "/api/v1/system/update",
        200,
        &release(true, true).to_string(),
    );
    stub.reply(
        "PUT",
        "/api/v1/system/update",
        200,
        &release(false, false).to_string(),
    );
    let host = mount().await;
    wait_for(&host, ".about__update").await;
    let switch = all(&host, "[role=switch]").remove(0);
    assert_eq!(
        switch.get_attribute("aria-checked").as_deref(),
        Some("true")
    );
    switch.click();
    settle().await;
    let sent = puts(&stub);
    assert_eq!(sent.len(), 1);
    assert_eq!(
        serde_json::from_str::<Value>(&sent[0].body).unwrap(),
        json!({"enabled": false})
    );
    assert_eq!(
        switch.get_attribute("aria-checked").as_deref(),
        Some("false")
    );
    assert!(all(&host, ".about__update").is_empty());
}

#[wasm_bindgen_test]
async fn a_failed_save_puts_the_switch_back() {
    let stub = FetchStub::install();
    stub.reply(
        "GET",
        "/api/v1/system/update",
        200,
        &release(true, false).to_string(),
    );
    stub.reply(
        "PUT",
        "/api/v1/system/update",
        503,
        r#"{"error":"database unavailable"}"#,
    );
    let host = mount().await;
    wait_for(&host, "[role=switch]").await;
    let switch = all(&host, "[role=switch]").remove(0);
    switch.click();
    settle().await;
    assert_eq!(
        switch.get_attribute("aria-checked").as_deref(),
        Some("true")
    );
    let text = host.text_content().unwrap();
    assert!(text.contains("database unavailable"), "{text}");
}
