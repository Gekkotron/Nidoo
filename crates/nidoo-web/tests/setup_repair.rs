#![cfg(target_arch = "wasm32")]
//! The repair page: a hub whose settings fail validation lists the problems by section, and each
//! section's Fix button opens the form that edits it.

use gloo_timers::future::TimeoutFuture;
use leptos::task::tick;
use nidoo_web::app::Root;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

#[path = "support/fetch_stub.rs"]
mod fetch_stub;
use fetch_stub::FetchStub;

const ALARM_PROBLEM: &str = "[alarm] prefix is empty";
const WEATHER_PROBLEM: &str = "[weather] refresh_minutes is 5: it must be at least 10";
const CLIMATE_PROBLEM: &str = "[climate] prefix must not contain the MQTT wildcards + or #";

fn repair_status() -> String {
    format!(
        r#"{{"mode":"repair","step":"done","finished":true,"bundled":false,
"location":{{"city":"Bordeaux","country":"FR","latitude":44.84,"longitude":-0.58,"timezone":"Europe/Paris"}},
"mqtt":null,"database":null,"restarting":false,
"problems":[{{"section":"advanced","message":"{ALARM_PROBLEM}"}},{{"section":"weather","message":"{WEATHER_PROBLEM}"}},
{{"section":"climate","message":"{CLIMATE_PROBLEM}"}}]}}"#
    )
}

const ADVANCED: &str = r#"{"topics":{"z2m_base":"zigbee2mqtt"},"watchdog":{"stale_minutes":30},"alarm":{"prefix":""}}"#;
const WEATHER: &str = r#"{"enabled":true,"refresh_minutes":5,"notify_unreachable":false}"#;
const CLIMATE: &str = r#"{"enabled":true,"prefix":"home/#/climate"}"#;

fn host() -> web_sys::Element {
    let document = web_sys::window().unwrap().document().unwrap();
    let host = document.create_element("div").unwrap();
    document.body().unwrap().append_child(&host).unwrap();
    host
}

fn pathname() -> String {
    web_sys::window().unwrap().location().pathname().unwrap()
}

fn replace_state(path: &str) {
    web_sys::window()
        .unwrap()
        .history()
        .unwrap()
        .replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(path))
        .unwrap();
}

async fn settle() {
    for _ in 0..10 {
        TimeoutFuture::new(20).await;
        tick().await;
    }
}

/// Mounts `Root` at `/` against a hub in repair mode, in English whatever the browser's
/// language; returns the host and the mount handle.
async fn mount_repair(stub: &FetchStub) -> (web_sys::Element, impl Sized) {
    web_sys::window()
        .unwrap()
        .local_storage()
        .unwrap()
        .unwrap()
        .set_item("nidoo.lang", "en")
        .unwrap();
    stub.reply("GET", "/api/v1/setup", 200, &repair_status());
    stub.reply("GET", "/api/v1/settings/advanced", 200, ADVANCED);
    stub.reply("GET", "/api/v1/settings/weather", 200, WEATHER);
    stub.reply("GET", "/api/v1/settings/climate", 200, CLIMATE);
    replace_state("/");
    let host = host();
    let handle = leptos::mount::mount_to(host.clone().unchecked_into(), Root);
    settle().await;
    (host, handle)
}

fn click(el: &web_sys::Element, selector: &str) {
    let target: web_sys::HtmlElement = el
        .query_selector(selector)
        .unwrap()
        .unwrap_or_else(|| panic!("no {selector}"))
        .unchecked_into();
    target.click();
}

fn card(host: &web_sys::Element, section: &str) -> web_sys::Element {
    host.query_selector(&format!(".repair__card[data-section=\"{section}\"]"))
        .unwrap()
        .unwrap_or_else(|| panic!("no card for {section}"))
}

/// Opens `section`'s JSON editor; returns its text area.
async fn open_json(host: &web_sys::Element, section: &str) -> web_sys::HtmlTextAreaElement {
    click(&card(host, section), ".repair__fix");
    settle().await;
    host.query_selector(".repair__json")
        .unwrap()
        .expect("the JSON editor")
        .unchecked_into()
}

/// Opens `section`'s JSON editor and replaces its text with `text`.
async fn edit_json(host: &web_sys::Element, section: &str, text: &str) {
    let area = open_json(host, section).await;
    area.set_value(text);
    area.dispatch_event(&web_sys::Event::new("input").unwrap())
        .unwrap();
}

fn error_line(host: &web_sys::Element) -> String {
    host.query_selector(".repair__error")
        .unwrap()
        .expect("an error line")
        .text_content()
        .unwrap()
}

#[wasm_bindgen_test]
async fn repair_page_lists_problems_by_section() {
    let original = pathname();
    let stub = FetchStub::install();
    let (host, handle) = mount_repair(&stub).await;
    assert_eq!(pathname(), "/repair");
    let cards = host.query_selector_all(".repair__card").unwrap();
    assert_eq!(cards.length(), 3);
    // In the order the problems came.
    let first: web_sys::Element = cards.get(0).unwrap().unchecked_into();
    assert_eq!(
        first.get_attribute("data-section").as_deref(),
        Some("advanced")
    );
    assert!(
        card(&host, "advanced")
            .text_content()
            .unwrap()
            .contains(ALARM_PROBLEM)
    );
    assert!(
        card(&host, "weather")
            .text_content()
            .unwrap()
            .contains(WEATHER_PROBLEM)
    );
    // Each Fix button names its section to a screen reader.
    let fix = card(&host, "climate")
        .query_selector(".repair__fix")
        .unwrap()
        .expect("a Fix button");
    assert_eq!(
        fix.get_attribute("aria-label").as_deref(),
        Some("Fix the Climate section")
    );
    // The page never asks for the house: those routes are gone in repair mode.
    assert!(
        stub.requests()
            .iter()
            .all(|r| !r.url.starts_with("/api/v1/dashboards")
                && !r.url.starts_with("/api/v1/entities")),
        "{:?}",
        stub.requests()
    );
    drop(handle);
    host.remove();
    replace_state(&original);
}

#[wasm_bindgen_test]
async fn fix_opens_the_section_form() {
    let original = pathname();
    let stub = FetchStub::install();
    let (host, handle) = mount_repair(&stub).await;
    assert!(host.query_selector("#weather-minutes").unwrap().is_none());
    click(&card(&host, "weather"), ".repair__fix");
    settle().await;
    let minutes: web_sys::HtmlInputElement = host
        .query_selector("#weather-minutes")
        .unwrap()
        .expect("the weather form")
        .unchecked_into();
    assert_eq!(minutes.value(), "5");
    drop(handle);
    host.remove();
    replace_state(&original);
}

#[wasm_bindgen_test]
async fn advanced_editor_rejects_bad_json_without_saving() {
    let original = pathname();
    let stub = FetchStub::install();
    let (host, handle) = mount_repair(&stub).await;
    edit_json(&host, "advanced", "{").await;
    click(&host, ".repair__save");
    settle().await;
    let error = host
        .query_selector(".repair__error")
        .unwrap()
        .expect("an error line")
        .text_content()
        .unwrap();
    assert!(!error.trim().is_empty(), "no error shown");
    assert!(
        stub.requests().iter().all(|r| r.method != "PUT"),
        "{:?}",
        stub.requests()
    );
    drop(handle);
    host.remove();
    replace_state(&original);
}

#[wasm_bindgen_test]
async fn advanced_editor_shows_a_refusal() {
    let original = pathname();
    let stub = FetchStub::install();
    let refusal = format!("{ALARM_PROBLEM}\\n[watchdog] stale_minutes must be at least 1");
    stub.reply(
        "PUT",
        "/api/v1/settings/advanced",
        422,
        &format!(r#"{{"error":"{refusal}"}}"#),
    );
    let (host, handle) = mount_repair(&stub).await;
    let fixed = ADVANCED.replace(r#""prefix":"""#, r#""prefix":"home/alarm""#);
    edit_json(&host, "advanced", &fixed).await;
    click(&host, ".repair__save");
    let put = stub.wait_for("PUT").await.expect("a PUT");
    assert_eq!(put.url, "/api/v1/settings/advanced");
    let sent: serde_json::Value = serde_json::from_str(&put.body).unwrap();
    assert_eq!(sent["alarm"]["prefix"], "home/alarm");
    settle().await;
    let error = host
        .query_selector(".repair__error")
        .unwrap()
        .expect("an error line")
        .text_content()
        .unwrap();
    // Both lines, with the line break kept.
    assert!(
        error.contains(&format!(
            "{ALARM_PROBLEM}\n[watchdog] stale_minutes must be at least 1"
        )),
        "{error:?}"
    );
    drop(handle);
    host.remove();
    replace_state(&original);
}

#[wasm_bindgen_test]
async fn climate_fix_opens_a_json_editor_that_saves_the_prefix() {
    let original = pathname();
    let stub = FetchStub::install();
    stub.reply(
        "PUT",
        "/api/v1/settings/climate",
        422,
        &format!(r#"{{"error":"{CLIMATE_PROBLEM}"}}"#),
    );
    let (host, handle) = mount_repair(&stub).await;
    let area = open_json(&host, "climate").await;
    assert!(area.value().contains("home/#/climate"), "{}", area.value());
    edit_json(
        &host,
        "climate",
        r#"{"enabled":true,"prefix":"home/climate"}"#,
    )
    .await;
    click(&host, ".repair__save");
    let put = stub.wait_for("PUT").await.expect("a PUT");
    assert_eq!(put.url, "/api/v1/settings/climate");
    let sent: serde_json::Value = serde_json::from_str(&put.body).unwrap();
    assert_eq!(
        sent,
        serde_json::json!({"enabled": true, "prefix": "home/climate"})
    );
    drop(handle);
    host.remove();
    replace_state(&original);
}

#[wasm_bindgen_test]
async fn json_editor_refuses_a_renamed_key_without_saving() {
    let original = pathname();
    let stub = FetchStub::install();
    let (host, handle) = mount_repair(&stub).await;
    let typo = ADVANCED.replace(r#""alarm""#, r#""alram""#);
    edit_json(&host, "advanced", &typo).await;
    click(&host, ".repair__save");
    settle().await;
    let error = error_line(&host);
    assert!(error.contains("alram"), "{error:?}");
    assert!(error.contains("alarm"), "{error:?}");
    assert!(
        stub.requests().iter().all(|r| r.method != "PUT"),
        "{:?}",
        stub.requests()
    );
    drop(handle);
    host.remove();
    replace_state(&original);
}

#[wasm_bindgen_test]
async fn json_editor_names_a_value_that_is_not_an_object() {
    let original = pathname();
    let stub = FetchStub::install();
    let (host, handle) = mount_repair(&stub).await;
    edit_json(&host, "advanced", "[]").await;
    click(&host, ".repair__save");
    settle().await;
    let error = error_line(&host);
    assert!(error.ends_with("expected an object"), "{error:?}");
    assert!(stub.requests().iter().all(|r| r.method != "PUT"));
    drop(handle);
    host.remove();
    replace_state(&original);
}
