#![cfg(target_arch = "wasm32")]
//! Segment buttons on a coarse pointer, laid out by the real stylesheet: each button is at
//! least 48px wide (its hit area must not reach over the next one), and a label picker
//! squeezed on a phone never shrinks a button into its own padding.

use leptos::prelude::*;
use leptos::task::tick;
use leptos_router::components::Router;
use nidoo_api::FlowView;
use nidoo_core::flow::Flow;
use nidoo_web::components::toast::Toasts;
use nidoo_web::house::House;
use nidoo_web::i18n::Lang;
use nidoo_web::screens::flows::FlowsScreen;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::*;
use web_sys::{Element, HtmlElement};
wasm_bindgen_test_configure!(run_in_browser);

const PREFS_KEY: &str = "nidoo.flowList";

/// The real stylesheet, with the coarse-pointer rules switched on: headless Chrome has a fine
/// pointer.
fn install_touch_styles() {
    let document = web_sys::window().unwrap().document().unwrap();
    if document.get_element_by_id("seg-touch-styles").is_some() {
        return;
    }
    let css = concat!(
        include_str!("../styles/tokens.css"),
        include_str!("../styles/main.css")
    );
    assert!(css.contains("@media (pointer: coarse)"));
    let style = document.create_element("style").unwrap();
    style.set_id("seg-touch-styles");
    style.set_text_content(Some(&css.replace("@media (pointer: coarse)", "@media all")));
    document.head().unwrap().append_child(&style).unwrap();
}

fn host(width: u32) -> Element {
    install_touch_styles();
    let document = web_sys::window().unwrap().document().unwrap();
    let host = document.create_element("div").unwrap();
    host.set_attribute("style", &format!("width: {width}px"))
        .unwrap();
    document.body().unwrap().append_child(&host).unwrap();
    host
}

/// A choice of four user-named labels, some of several words.
fn modes() -> nidoo_api::FlowLabelsView {
    serde_json::from_value(serde_json::json!({
        "catalog": {
            "labels": [
                {"id": "ete", "name": "Mode été chaud", "color": "amber", "choice": "mode"},
                {"id": "hiver", "name": "Mode hiver", "color": "blue", "choice": "mode"},
                {"id": "tele", "name": "Télétravail", "color": "teal", "choice": "mode"},
                {"id": "vacances", "name": "Vacances", "color": "green", "choice": "mode"}
            ],
            "choices": [{"id": "mode", "name": "Mode", "current": "hiver"}]
        },
        "counts": {}
    }))
    .unwrap()
}

fn tagged(id: &str, labels: &[&str]) -> FlowView {
    let definition = Flow::decode(
        serde_json::json!({
            "id": id, "name": id, "labels": labels,
            "nodes": [{"id": "go", "type": "trigger.manual", "params": {}}]
        })
        .to_string()
        .as_bytes(),
    )
    .unwrap();
    FlowView {
        definition,
        invalid: None,
        active_run: None,
        runs: vec![],
    }
}

fn mount(host: &Element) -> Box<dyn std::any::Any> {
    let storage = web_sys::window().unwrap().local_storage().unwrap().unwrap();
    storage
        .set_item(PREFS_KEY, r#"{"grouping":"label"}"#)
        .unwrap();
    let house = House::new();
    house.flows.set(vec![tagged("heat", &["hiver"])]);
    house.flow_labels.set(modes());
    let mounted = leptos::mount::mount_to(host.clone().unchecked_into(), move || {
        provide_context(house);
        provide_context(Toasts::new());
        provide_context(nidoo_web::components::now::install_now());
        provide_context(RwSignal::new(Lang::En));
        view! {
            <Router>
                <FlowsScreen />
            </Router>
        }
    });
    storage.remove_item(PREFS_KEY).unwrap();
    Box::new(mounted)
}

fn px(style: &web_sys::CssStyleDeclaration, prop: &str) -> f64 {
    let value = style.get_property_value(prop).unwrap();
    value.trim_end_matches("px").parse().unwrap()
}

/// Each segment button of the label picker: (label, button width, how far the text reaches
/// past the inside of its padding, on the worse side).
fn buttons(host: &Element) -> Vec<(String, f64, f64)> {
    let window = web_sys::window().unwrap();
    let document = window.document().unwrap();
    let all = host.query_selector_all(".label-pick .seg__btn").unwrap();
    (0..all.length())
        .map(|i| {
            let button: HtmlElement = all.item(i).unwrap().unchecked_into();
            let style = window.get_computed_style(&button).unwrap().unwrap();
            let rect = button.get_bounding_client_rect();
            let range = document.create_range().unwrap();
            range.select_node_contents(&button).unwrap();
            let text = range.get_bounding_client_rect();
            let spill_left = rect.left() + px(&style, "padding-left") - text.left();
            let spill_right = text.right() - (rect.right() - px(&style, "padding-right"));
            (
                button.text_content().unwrap_or_default().trim().to_owned(),
                rect.width(),
                spill_left.max(spill_right),
            )
        })
        .collect()
}

/// A phone-width screen squeezes the picker: the buttons must keep their text inside their
/// padding (the flex item's content minimum) and stay at least 48px wide, and from 320px the
/// picker stays on the screen.
#[wasm_bindgen_test]
async fn a_squeezed_label_picker_keeps_each_label_inside_its_button() {
    for width in [288, 320, 358] {
        let host = host(width);
        let _page = mount(&host);
        tick().await;
        let seen = buttons(&host);
        assert_eq!(
            seen.iter().map(|(l, ..)| l.as_str()).collect::<Vec<_>>(),
            ["Mode été chaud", "Mode hiver", "Télétravail", "Vacances"]
        );
        for (label, button, spill) in &seen {
            assert!(
                *spill <= 0.5,
                "at {width}px, '{label}' ({button}px) reaches {spill}px into its padding: {seen:?}"
            );
            assert!(
                *button >= 47.5,
                "at {width}px, '{label}' is {button}px wide, under the 48px touch minimum"
            );
        }
        // At 288px these four labels' longest words plus padding need about the whole width
        // (CI's fonts run 1.4px over): something has to give, and spilling past the edge beats
        // text spilling out of its button. Wrapping would stack hit areas over each other.
        if width < 320 {
            host.remove();
            continue;
        }
        let picker = host
            .query_selector(".label-pick")
            .unwrap()
            .expect("a label picker")
            .get_bounding_client_rect();
        let edge = host.get_bounding_client_rect().right();
        assert!(
            picker.right() <= edge + 0.5,
            "at {width}px, the picker ends at {}px, past the screen edge at {edge}px",
            picker.right()
        );
        host.remove();
    }
}

/// A one-letter option still gets a 48px button, so its hit area stays inside it.
#[wasm_bindgen_test]
async fn a_short_segment_button_is_48px_wide() {
    let host = host(358);
    let _page = mount(&host);
    tick().await;
    // The view's own markup, with a one-letter label in place of the first one.
    let first = host
        .query_selector(".label-pick .seg__btn")
        .unwrap()
        .expect("a label picker button");
    let label = first
        .query_selector(".seg__label")
        .unwrap()
        .unwrap_or(first.clone());
    label.set_text_content(Some("A"));
    let width = first.get_bounding_client_rect().width();
    assert!(
        width >= 47.5,
        "a one-letter segment button is {width}px wide"
    );
    host.remove();
}
