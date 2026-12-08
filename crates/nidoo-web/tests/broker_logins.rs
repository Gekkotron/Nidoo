#![cfg(target_arch = "wasm32")]

use leptos::prelude::*;
use leptos::task::tick;
use nidoo_web::i18n::Lang;
use nidoo_web::screens::broker_logins::BrokerLogins;
use serde_json::{Value, json};
use wasm_bindgen::JsCast;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

#[path = "support/fetch_stub.rs"]
mod fetch_stub;
use fetch_stub::FetchStub;

const URL: &str = "/api/v1/setup/broker";

/// The panel as the hub serves it.
fn view_json(bundled: bool, log_seen: bool, shared: Value, rotation: Value) -> Value {
    json!({
        "bundled": bundled,
        "watching_since": 1_700_000_000i64,
        "log_seen": log_seen,
        "shared": shared,
        "logins": ["nidoo-app", "nidoo-z2m"],
        "rotation": rotation,
    })
}

struct Mounted {
    _app: Box<dyn std::any::Any>,
    host: web_sys::Element,
}

fn mount() -> Mounted {
    let document = web_sys::window().unwrap().document().unwrap();
    let host = document.create_element("div").unwrap();
    document.body().unwrap().append_child(&host).unwrap();
    let app = leptos::mount::mount_to(host.clone().unchecked_into(), move || {
        provide_context(RwSignal::new(Lang::En));
        view! { <BrokerLogins /> }
    });
    Mounted {
        _app: Box::new(app),
        host,
    }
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

/// Waits (up to 2 s) until `selector` matches at least `n` elements, then lets handlers attach.
async fn wait_for(host: &web_sys::Element, selector: &str, n: usize) {
    for _ in 0..80 {
        if all(host, selector).len() >= n {
            break;
        }
        gloo_timers::future::TimeoutFuture::new(25).await;
    }
    let found = all(host, selector).len();
    assert!(found >= n, "waited for {n} x {selector:?}, found {found}");
    settle().await;
}

fn content(host: &web_sys::Element) -> String {
    host.text_content().unwrap_or_default()
}

#[wasm_bindgen_test]
async fn lists_the_clients_that_share_the_hub_login() {
    let stub = FetchStub::install();
    let shared = json!([
        {"client_id": "frigate-1", "address": "192.168.1.20", "seen": 1_700_000_100i64},
        {"client_id": "old phone", "address": "192.168.1.31", "seen": 1_700_000_050i64},
    ]);
    stub.reply(
        "GET",
        URL,
        200,
        &view_json(true, true, shared, Value::Null).to_string(),
    );
    let m = mount();
    wait_for(&m.host, ".broker__client", 2).await;
    let text = content(&m.host);
    assert!(text.contains("Broker logins"), "{text}");
    assert!(text.contains("frigate-1 · 192.168.1.20"), "{text}");
    assert!(text.contains("old phone · 192.168.1.31"), "{text}");
    assert!(
        text.contains("These clients still connect with the hub's own login:"),
        "{text}"
    );
    assert!(text.contains("nidoo-app, nidoo-z2m"), "{text}");
    assert!(text.contains("docker compose restart mosquitto"), "{text}");
    assert_eq!(all(&m.host, ".broker__change").len(), 1);
    assert!(all(&m.host, ".broker__cancel").is_empty());
}

#[wasm_bindgen_test]
async fn empty_list_says_nobody_shares_the_login() {
    let stub = FetchStub::install();
    stub.reply(
        "GET",
        URL,
        200,
        &view_json(true, true, json!([]), Value::Null).to_string(),
    );
    let m = mount();
    wait_for(&m.host, ".broker__change", 1).await;
    let text = content(&m.host);
    assert!(
        text.contains("No other client uses the hub's login."),
        "{text}"
    );
    assert!(all(&m.host, ".broker__client").is_empty());
}

#[wasm_bindgen_test]
async fn no_log_says_to_add_log_dest() {
    let stub = FetchStub::install();
    stub.reply(
        "GET",
        URL,
        200,
        &view_json(true, false, json!([]), Value::Null).to_string(),
    );
    let m = mount();
    wait_for(&m.host, ".broker__change", 1).await;
    let text = content(&m.host);
    assert!(text.contains("The broker sends the hub no log."), "{text}");
    assert!(text.contains("log_dest topic"), "{text}");
}

#[wasm_bindgen_test]
async fn changing_the_password_asks_first() {
    let stub = FetchStub::install();
    stub.reply(
        "GET",
        URL,
        200,
        &view_json(true, true, json!([]), Value::Null).to_string(),
    );
    stub.reply(
        "POST",
        "/api/v1/setup/broker/rotate",
        200,
        &view_json(true, true, json!([]), json!({"since": 1_700_000_200i64})).to_string(),
    );
    let m = mount();
    wait_for(&m.host, ".broker__change", 1).await;
    all(&m.host, ".broker__change")[0].click();
    wait_for(&m.host, ".broker__confirm", 1).await;
    assert!(content(&m.host).contains("Change the password?"));
    assert!(
        stub.requests().iter().all(|r| r.method == "GET"),
        "nothing sent yet"
    );
    all(&m.host, ".broker__keep")[0].click();
    wait_for(&m.host, ".broker__change", 1).await;
    all(&m.host, ".broker__change")[0].click();
    wait_for(&m.host, ".broker__confirm", 1).await;
    all(&m.host, ".broker__confirm")[0].click();
    wait_for(&m.host, ".broker__cancel", 1).await;
    assert!(stub.wait_for("POST").await.is_some());
}

#[wasm_bindgen_test]
async fn pending_change_shows_the_reload_command_and_cancel() {
    let stub = FetchStub::install();
    stub.reply(
        "GET",
        URL,
        200,
        &view_json(true, true, json!([]), json!({"since": 1_700_000_200i64})).to_string(),
    );
    stub.reply(
        "DELETE",
        "/api/v1/setup/broker/rotate",
        200,
        &view_json(true, true, json!([]), Value::Null).to_string(),
    );
    let m = mount();
    wait_for(&m.host, ".broker__cancel", 1).await;
    let text = content(&m.host);
    assert!(
        text.contains("docker compose kill -s HUP mosquitto"),
        "{text}"
    );
    assert!(all(&m.host, ".broker__change").is_empty());
    all(&m.host, ".broker__cancel")[0].click();
    wait_for(&m.host, ".broker__change", 1).await;
    assert!(stub.wait_for("DELETE").await.is_some());
}

#[wasm_bindgen_test]
async fn not_bundled_renders_nothing() {
    let stub = FetchStub::install();
    stub.reply(
        "GET",
        URL,
        200,
        &view_json(false, false, json!([]), Value::Null).to_string(),
    );
    let m = mount();
    assert!(stub.wait_for("GET").await.is_some());
    settle().await;
    assert!(all(&m.host, ".broker").is_empty());
    assert!(!content(&m.host).contains("Broker logins"));
}
