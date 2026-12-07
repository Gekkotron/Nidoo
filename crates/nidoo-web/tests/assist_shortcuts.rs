#![cfg(target_arch = "wasm32")]
//! Settings → Assistant → Shortcuts: the language tabs, delete with its confirmation, the empty
//! text, and adding a shortcut (including the hub's refusal).

use leptos::prelude::*;
use nidoo_web::i18n::Lang;
use nidoo_web::screens::assist_shortcuts::AssistShortcutsPage;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

#[path = "support/fetch_stub.rs"]
mod fetch_stub;
use fetch_stub::FetchStub;

const URL: &str = "/api/v1/assist/shortcuts";

const LIST: &str = r#"{"shortcuts":[
    {"id":"fr-1","lang":"fr","phrase":"bonne nuit","means":"éteins tout","at":1800000000},
    {"id":"en-1","lang":"en","phrase":"movie time","means":"turn off the lights","at":1800000100}]}"#;

struct Mounted {
    _app: Box<dyn std::any::Any>,
    host: web_sys::Element,
}

fn mount(lang: Lang) -> Mounted {
    let document = web_sys::window().unwrap().document().unwrap();
    let host = document.create_element("div").unwrap();
    document.body().unwrap().append_child(&host).unwrap();
    let app = leptos::mount::mount_to(host.clone().unchecked_into(), move || {
        provide_context(RwSignal::new(lang));
        view! { <AssistShortcutsPage /> }
    });
    Mounted {
        _app: Box::new(app),
        host,
    }
}

async fn settle() {
    leptos::task::tick().await;
    gloo_timers::future::TimeoutFuture::new(150).await;
    leptos::task::tick().await;
}

fn texts(host: &web_sys::Element, selector: &str) -> Vec<String> {
    let nodes = host.query_selector_all(selector).unwrap();
    (0..nodes.length())
        .map(|i| {
            nodes
                .item(i)
                .unwrap()
                .text_content()
                .unwrap_or_default()
                .trim()
                .to_owned()
        })
        .collect()
}

fn click(host: &web_sys::Element, selector: &str, index: u32) {
    host.query_selector_all(selector)
        .unwrap()
        .item(index)
        .unwrap_or_else(|| panic!("no {selector} #{index}"))
        .unchecked_into::<web_sys::HtmlElement>()
        .click();
}

fn type_into(host: &web_sys::Element, selector: &str, value: &str) {
    let input: web_sys::HtmlInputElement = host
        .query_selector(selector)
        .unwrap()
        .unwrap_or_else(|| panic!("no {selector}"))
        .unchecked_into();
    input.set_value(value);
    let event = web_sys::Event::new("input").unwrap();
    input.dispatch_event(&event).unwrap();
}

#[wasm_bindgen_test]
async fn a_tab_lists_only_its_language_and_the_screen_language_comes_first() {
    let stub = FetchStub::install();
    stub.reply("GET", URL, 200, LIST);
    let m = mount(Lang::Fr);
    settle().await;
    // The screen language's tab is the first one, and the one selected.
    assert_eq!(texts(&m.host, ".assist-set__tab").len(), 2);
    let first = m.host.query_selector(".assist-set__tab").unwrap().unwrap();
    assert_eq!(
        first.get_attribute("aria-selected").as_deref(),
        Some("true")
    );
    let rows = texts(&m.host, ".assist-shortcuts__item");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(
        rows[0].contains("bonne nuit") && rows[0].contains("éteins tout"),
        "{rows:?}"
    );
    click(&m.host, ".assist-set__tab", 1);
    settle().await;
    let rows = texts(&m.host, ".assist-shortcuts__item");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(rows[0].contains("movie time"), "{rows:?}");
}

#[wasm_bindgen_test]
async fn an_empty_list_says_so() {
    let stub = FetchStub::install();
    stub.reply("GET", URL, 200, r#"{"shortcuts":[]}"#);
    let m = mount(Lang::En);
    settle().await;
    let text = m.host.text_content().unwrap_or_default();
    assert!(
        text.contains("No shortcuts yet. Teach one from a turn on the Assistant page."),
        "{text}"
    );
}

#[wasm_bindgen_test]
async fn delete_asks_first_then_sends_the_request() {
    let stub = FetchStub::install();
    stub.reply("GET", URL, 200, LIST);
    stub.reply("DELETE", &format!("{URL}/fr-1"), 204, "");
    let m = mount(Lang::Fr);
    settle().await;
    click(&m.host, ".assist-shortcuts__delete", 0);
    settle().await;
    assert!(
        stub.requests().iter().all(|r| r.method != "DELETE"),
        "nothing is sent before the confirmation"
    );
    click(&m.host, ".confirm .btn", 0);
    let sent = stub.wait_for("DELETE").await.expect("a DELETE");
    assert_eq!(sent.url, format!("{URL}/fr-1"));
}

#[wasm_bindgen_test]
async fn cancelling_the_confirmation_keeps_the_shortcut() {
    let stub = FetchStub::install();
    stub.reply("GET", URL, 200, LIST);
    let m = mount(Lang::En);
    settle().await;
    click(&m.host, ".assist-shortcuts__delete", 0);
    settle().await;
    click(&m.host, ".confirm .btn", 1);
    settle().await;
    assert!(m.host.query_selector(".confirm").unwrap().is_none());
    assert_eq!(texts(&m.host, ".assist-shortcuts__item").len(), 1);
    assert!(stub.requests().iter().all(|r| r.method != "DELETE"));
}

#[wasm_bindgen_test]
async fn adding_sends_the_tab_language() {
    let stub = FetchStub::install();
    stub.reply("GET", URL, 200, LIST);
    stub.reply(
        "PUT",
        URL,
        200,
        r#"{"id":"en-2","lang":"en","phrase":"lights out","means":"turn off the lights","at":1800000200}"#,
    );
    let m = mount(Lang::En);
    settle().await;
    click(&m.host, ".assist-shortcuts__add", 0);
    settle().await;
    type_into(&m.host, ".assist-shortcuts__phrase-input", "lights out");
    type_into(
        &m.host,
        ".assist-shortcuts__means-input",
        "turn off the lights",
    );
    click(&m.host, ".assist__teach-save", 0);
    let sent = stub.wait_for("PUT").await.expect("a PUT");
    assert!(sent.body.contains(r#""lang":"en""#), "{}", sent.body);
    assert!(sent.body.contains("lights out"), "{}", sent.body);
    assert!(sent.body.contains("turn off the lights"), "{}", sent.body);
}

#[wasm_bindgen_test]
async fn a_refused_teach_shows_the_hubs_message() {
    let stub = FetchStub::install();
    stub.reply("GET", URL, 200, LIST);
    stub.reply(
        "PUT",
        URL,
        422,
        r#"{"error":"That sentence is not understood."}"#,
    );
    let m = mount(Lang::En);
    settle().await;
    click(&m.host, ".assist-shortcuts__add", 0);
    settle().await;
    type_into(&m.host, ".assist-shortcuts__phrase-input", "x y");
    type_into(&m.host, ".assist-shortcuts__means-input", "gibberish");
    click(&m.host, ".assist__teach-save", 0);
    settle().await;
    let errors = texts(&m.host, ".assist__teach-error");
    assert_eq!(errors, ["That sentence is not understood."]);
}

#[wasm_bindgen_test]
async fn re_teaching_a_phrase_shows_its_new_meaning() {
    let stub = FetchStub::install();
    stub.reply("GET", URL, 200, LIST);
    stub.reply(
        "PUT",
        URL,
        200,
        r#"{"id":"en-1","lang":"en","phrase":"movie time","means":"dim the lights","at":1800000900}"#,
    );
    let m = mount(Lang::En);
    settle().await;
    let rows = texts(&m.host, ".assist-shortcuts__item");
    assert!(rows[0].contains("turn off the lights"), "{rows:?}");
    // The hub keeps the id, changes the meaning and answers the next list with it.
    stub.reply(
        "GET",
        URL,
        200,
        r#"{"shortcuts":[
            {"id":"en-1","lang":"en","phrase":"movie time","means":"dim the lights","at":1800000900},
            {"id":"fr-1","lang":"fr","phrase":"bonne nuit","means":"éteins tout","at":1800000000}]}"#,
    );
    click(&m.host, ".assist-shortcuts__add", 0);
    settle().await;
    type_into(&m.host, ".assist-shortcuts__phrase-input", "movie time");
    type_into(&m.host, ".assist-shortcuts__means-input", "dim the lights");
    click(&m.host, ".assist__teach-save", 0);
    settle().await;
    let rows = texts(&m.host, ".assist-shortcuts__item");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(rows[0].contains("dim the lights"), "{rows:?}");
    assert!(!rows[0].contains("turn off the lights"), "{rows:?}");
}
