#![cfg(target_arch = "wasm32")]
//! The Settings → Home Assistant form.

use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use leptos::task::tick;
use nidoo_web::i18n::Lang;
use nidoo_web::setup::services::keys::HomeAssistantForm;
use nidoo_web::setup::{Applying, SetupState};
use serde_json::json;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

#[path = "support/fetch_stub.rs"]
mod fetch_stub;
use fetch_stub::FetchStub;

const STORED: &str = r#"{"enabled":true,"url":"http://ha.local:8123","token":{"set":true},"include":["light.*","switch.*"],"exclude":[]}"#;

struct Mounted {
    host: web_sys::Element,
    _handle: Box<dyn std::any::Any>,
}

fn mount() -> Mounted {
    let document = web_sys::window().unwrap().document().unwrap();
    let host = document.create_element("div").unwrap();
    document.body().unwrap().append_child(&host).unwrap();
    let applying = Applying::new(|_| {});
    let handle = leptos::mount::mount_to(host.clone().unchecked_into(), move || {
        provide_context(RwSignal::new(Lang::En));
        provide_context(applying);
        provide_context(SetupState(RwSignal::new(None)));
        view! { <HomeAssistantForm applying_target="/settings/home-assistant".to_owned() /> }
    });
    Mounted {
        host,
        _handle: Box::new(handle),
    }
}

fn input(host: &web_sys::Element, selector: &str) -> web_sys::HtmlInputElement {
    host.query_selector(selector)
        .unwrap()
        .unwrap_or_else(|| panic!("no {selector}"))
        .unchecked_into()
}

fn click(host: &web_sys::Element, selector: &str) {
    let el: web_sys::HtmlElement = host
        .query_selector(selector)
        .unwrap()
        .unwrap_or_else(|| panic!("no {selector}"))
        .unchecked_into();
    el.click();
}

async fn settle() {
    for _ in 0..8 {
        TimeoutFuture::new(15).await;
        tick().await;
    }
}

fn body_of(stub: &FetchStub, method: &str) -> serde_json::Value {
    let request = stub
        .requests()
        .into_iter()
        .find(|r| r.method == method)
        .unwrap_or_else(|| panic!("a {method}"));
    serde_json::from_str(&request.body).unwrap()
}

#[wasm_bindgen_test]
async fn the_form_shows_the_stored_section_and_saves_it_back() {
    let stub = FetchStub::install();
    stub.reply("GET", "/api/v1/settings/homeassistant", 200, STORED);
    stub.reply(
        "PUT",
        "/api/v1/settings/homeassistant",
        200,
        r#"{"restarting":true}"#,
    );
    let m = mount();
    settle().await;
    assert_eq!(input(&m.host, "#ha-url").value(), "http://ha.local:8123");
    let token = input(&m.host, "#ha-token");
    assert_eq!(token.value(), "");
    assert_eq!(token.type_(), "password");
    assert!(
        !token.placeholder().is_empty(),
        "the saved-token placeholder"
    );
    assert_eq!(input(&m.host, "#ha-include").value(), "light.*, switch.*");
    let switch = m.host.query_selector("[role=switch]").unwrap().unwrap();
    assert_eq!(
        switch.get_attribute("aria-checked").as_deref(),
        Some("true")
    );

    click(&m.host, ".svc__save");
    settle().await;
    assert_eq!(
        body_of(&stub, "PUT"),
        json!({"enabled": true, "url": "http://ha.local:8123", "token": "",
               "include": ["light.*", "switch.*"], "exclude": []})
    );
}

#[wasm_bindgen_test]
async fn a_passing_test_shows_how_many_entities_come_in() {
    let stub = FetchStub::install();
    stub.reply("GET", "/api/v1/settings/homeassistant", 200, STORED);
    stub.reply(
        "POST",
        "/api/v1/setup/test/homeassistant",
        200,
        r#"{"ok":true,"message":"connected","detail":{"version":"2026.11.1","entities":42}}"#,
    );
    let m = mount();
    settle().await;
    click(&m.host, ".loc__actions .btn");
    settle().await;
    assert_eq!(body_of(&stub, "POST")["url"], "http://ha.local:8123");
    let text = m.host.text_content().unwrap_or_default();
    assert!(text.contains("connected"), "{text}");
    assert!(text.contains("42 entities to bring in"), "{text}");
}
