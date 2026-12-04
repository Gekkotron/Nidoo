#![cfg(target_arch = "wasm32")]
//! `/history?period=…&id=…`: several entities' curves on one time axis, and the way in from the
//! single-entity page.

use leptos::prelude::*;
use leptos::task::tick;
use leptos_router::components::{Route, Router, Routes};
use leptos_router::path;
use nidoo_api::EntityView;
use nidoo_core::model::{Capabilities, EntityCategory, EntityState, Kind, UiOverride};
use nidoo_web::house::House;
use nidoo_web::i18n::Lang;
use nidoo_web::screens::history_detail::HistoryDetailScreen;
use nidoo_web::screens::history_overlay::HistoryOverlayScreen;
use nidoo_web::theme::Theme;
use serde_json::json;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::*;
use web_sys::{PointerEvent, PointerEventInit};
wasm_bindgen_test_configure!(run_in_browser);

#[path = "support/fetch_stub.rs"]
mod fetch_stub;
use fetch_stub::FetchStub;

fn entity(id: &str, name: &str, kind: Kind, unit: Option<&str>) -> EntityView {
    EntityView {
        id: id.into(),
        device_id: Some(format!("dev_{id}")),
        name: name.into(),
        device_name: Some(name.into()),
        label: Some(name.into()),
        kind,
        component: kind.component().to_string(),
        protocol_kind: kind,
        device_class: None,
        unit: unit.map(Into::into),
        icon: None,
        category: EntityCategory::Primary,
        enabled_by_default: true,
        area: "living".into(),
        part_of: None,
        capabilities: Capabilities::default(),
        ui: UiOverride::default(),
        state: EntityState::default(),
    }
}

const TEMP: &str = "sensor.t";
const AC: &str = "climate.ac";
const POWER: &str = "sensor.p";

struct Mounted {
    _app: Box<dyn std::any::Any>,
    host: web_sys::Element,
}

fn mount(url: &str) -> Mounted {
    let document = web_sys::window().unwrap().document().unwrap();
    let host = document.create_element("div").unwrap();
    document.body().unwrap().append_child(&host).unwrap();
    web_sys::window()
        .unwrap()
        .history()
        .unwrap()
        .replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(url))
        .unwrap();
    let house = House::new();
    house.entities.set(
        [
            entity(TEMP, "Probe", Kind::Sensor, Some("°C")),
            entity(AC, "Heat pump", Kind::Climate, None),
            entity(POWER, "Solar power", Kind::Sensor, Some("W")),
        ]
        .into_iter()
        .map(|e| (e.id.clone(), e))
        .collect(),
    );
    let app = leptos::mount::mount_to(host.clone().unchecked_into(), move || {
        provide_context(house);
        provide_context(RwSignal::new(Lang::En));
        provide_context(RwSignal::new(Theme::Auto));
        nidoo_web::nav::install_nav();
        view! {
            <Router>
                <Routes fallback=|| "fallback">
                    <Route path=path!("/history") view=HistoryOverlayScreen />
                    <Route path=path!("/history/:id") view=HistoryDetailScreen />
                </Routes>
            </Router>
        }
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

fn texts(host: &web_sys::Element, selector: &str) -> Vec<String> {
    all(host, selector)
        .iter()
        .map(|e| e.text_content().unwrap_or_default())
        .collect()
}

async fn settle() {
    tick().await;
    gloo_timers::future::TimeoutFuture::new(50).await;
    tick().await;
}

async fn wait_until(what: &str, host: &web_sys::Element, stub: &FetchStub, ok: impl Fn() -> bool) {
    for _ in 0..120 {
        if ok() {
            settle().await;
            return;
        }
        gloo_timers::future::TimeoutFuture::new(25).await;
    }
    let urls: Vec<_> = stub.requests().into_iter().map(|r| r.url).collect();
    panic!("waited for {what}: {urls:?} {}", host.inner_html());
}

/// Answers a request with or without the trailing `&` gloo-net may leave on a query.
fn stub_both(stub: &FetchStub, url: &str, body: &str) {
    stub.reply("GET", url, 200, body);
    stub.reply("GET", &format!("{url}&"), 200, body);
}

fn stub_page(stub: &FetchStub) {
    let extent = r#"{"first_date":"2022-01-01","today":"2026-11-26"}"#;
    // Bucket timestamps aligned on the 5-minute window, ending now.
    let now = (js_sys::Date::now() / 1000.0) as i64;
    let end = now / 300 * 300;
    for (id, base) in [(TEMP, 20.0), (AC, 21.0), (POWER, 500.0)] {
        stub_both(stub, &format!("/api/v1/history/extent?entity={id}"), extent);
        let points: Vec<_> = (0..24)
            .map(|k| {
                let v = base + f64::from(k % 5);
                json!([end - (23 - i64::from(k)) * 300, v, v - 1.0, v + 1.0])
            })
            .collect();
        let series = json!({"window": 300, "points": points}).to_string();
        stub_both(
            stub,
            &format!("/api/v1/history/series?entity={id}&range=6h"),
            &series,
        );
    }
}

#[wasm_bindgen_test]
async fn three_entities_share_one_time_axis_in_two_panels() {
    let stub = FetchStub::install();
    stub_page(&stub);
    let m = mount("/history?period=6h&id=sensor.t&id=climate.ac&id=sensor.p");
    wait_until("the curves", &m.host, &stub, || {
        all(&m.host, "path.overlay-chart__line").len() == 3
    })
    .await;
    let panels = all(&m.host, ".overlay-chart__panel");
    assert_eq!(panels.len(), 2, "{}", m.host.inner_html());
    let lines = |p: &web_sys::HtmlElement| {
        p.query_selector_all("path.overlay-chart__line")
            .unwrap()
            .length()
    };
    let by_unit: Vec<(String, u32)> = panels
        .iter()
        .map(|p| {
            let title = p
                .query_selector(".overlay-chart__title")
                .unwrap()
                .and_then(|t| t.text_content())
                .unwrap_or_default();
            (title, lines(p))
        })
        .collect();
    assert!(
        by_unit.iter().any(|(t, n)| t.contains("°C") && *n == 2),
        "{by_unit:?}"
    );
    assert!(
        by_unit.iter().any(|(t, n)| t.contains('W') && *n == 1),
        "{by_unit:?}"
    );
    let legend = texts(&m.host, ".overlay-chart__key").join("|");
    for name in ["Probe", "Heat pump", "Solar power"] {
        assert!(legend.contains(name), "{legend}");
    }

    let plot = all(&m.host, ".overlay-chart__plot").remove(0);
    let rect = plot.get_bounding_client_rect();
    let init = PointerEventInit::new();
    init.set_bubbles(true);
    init.set_pointer_id(1);
    init.set_client_x((rect.left() + rect.width() / 2.0) as i32);
    init.set_client_y((rect.top() + rect.height() / 2.0) as i32);
    let ev = PointerEvent::new_with_event_init_dict("pointermove", &init).unwrap();
    plot.dispatch_event(&ev).unwrap();
    wait_until("the tooltip", &m.host, &stub, || {
        !all(&m.host, ".overlay-chart__tip:not([hidden])").is_empty()
    })
    .await;
    assert_eq!(
        all(
            &m.host,
            ".overlay-chart__tip:not([hidden]) .overlay-chart__tip-row"
        )
        .len(),
        3
    );
}

#[wasm_bindgen_test]
async fn no_ids_shows_the_empty_state() {
    let stub = FetchStub::install();
    stub_page(&stub);
    let m = mount("/history?period=6h");
    wait_until("the empty state", &m.host, &stub, || {
        !all(&m.host, ".history-overlay__empty").is_empty()
    })
    .await;
    assert_eq!(
        texts(&m.host, ".history-overlay__empty"),
        ["Pick sensors to see their curves on one time axis."]
    );
    assert!(all(&m.host, ".overlay-chart").is_empty());
}

#[wasm_bindgen_test]
async fn the_single_page_links_to_the_overlay() {
    let stub = FetchStub::install();
    stub_page(&stub);
    let m = mount("/history/sensor.t?period=6h");
    wait_until("the compare link", &m.host, &stub, || {
        !all(&m.host, ".history-detail__links a").is_empty()
    })
    .await;
    let link = all(&m.host, ".history-detail__links a").remove(0);
    assert_eq!(link.text_content().unwrap(), "Compare with other sensors");
    assert_eq!(
        link.get_attribute("href").as_deref(),
        Some("/history?period=6h&id=sensor.t")
    );
}
