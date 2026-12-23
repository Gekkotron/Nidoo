#![cfg(target_arch = "wasm32")]
//! The shared card frame: the room line follows where the card is shown, and the trailing
//! control never sits inside the header button.

use leptos::prelude::*;
use leptos::task::tick;
use leptos_router::components::Router;
use nidoo_api::{AreaView, EntityView};
use nidoo_core::model::{
    Capabilities, EntityCategory, EntityState, Kind, LightState, StateValue, UNASSIGNED_AREA,
    UiOverride,
};
use nidoo_web::commands::Pending;
use nidoo_web::components::card_frame::CardFrame;
use nidoo_web::components::card_place::{CardPlace, provide_card_place};
use nidoo_web::components::toast::Toasts;
use nidoo_web::house::House;
use nidoo_web::screens::home::card_for;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

#[path = "support/fetch_stub.rs"]
mod fetch_stub;
use fetch_stub::FetchStub;

fn switch(area: &str) -> EntityView {
    EntityView {
        id: "switch.pump".into(),
        device_id: None,
        name: "Pump".into(),
        device_name: None,
        label: None,
        kind: Kind::Switch,
        component: Kind::Switch.component().to_string(),
        protocol_kind: Kind::Switch,
        device_class: None,
        unit: None,
        icon: None,
        category: EntityCategory::Primary,
        enabled_by_default: true,
        area: area.into(),
        part_of: None,
        capabilities: Capabilities::default(),
        ui: UiOverride::default(),
        state: EntityState {
            value: StateValue::OnOff(false),
            ..Default::default()
        },
    }
}

fn salon() -> AreaView {
    AreaView {
        id: "salon".into(),
        name: "Salon".into(),
        icon: None,
        order: None,
        entity_count: 1,
        primary_count: 1,
        group_names: Default::default(),
        group_favorites: Default::default(),
    }
}

/// Mounts `view` with the contexts a card needs, the house knowing the room "Salon", and `place`
/// provided when given.
fn mount<V: IntoView + 'static>(
    place: Option<CardPlace>,
    view: impl FnOnce() -> V + Send + 'static,
) -> web_sys::Element {
    let document = web_sys::window().unwrap().document().unwrap();
    let host = document.create_element("div").unwrap();
    document.body().unwrap().append_child(&host).unwrap();
    std::mem::forget(leptos::mount::mount_to(
        host.clone().unchecked_into(),
        move || {
            let house = House::new();
            house.areas.set(vec![salon()]);
            provide_context(house);
            provide_context(Toasts::new());
            provide_context(Pending::new());
            if let Some(place) = place {
                provide_card_place(place);
            }
            view! { <Router>{view()}</Router> }
        },
    ));
    host
}

fn room_line(host: &web_sys::Element) -> Option<String> {
    host.query_selector(".card__room")
        .unwrap()
        .map(|e| e.text_content().unwrap_or_default())
}

#[wasm_bindgen_test]
async fn room_line_shows_in_overview() {
    let host = mount(None, || card_for(switch("salon")));
    tick().await;
    assert_eq!(room_line(&host).as_deref(), Some("Salon"));
    assert!(
        host.query_selector(".card__header .card__name")
            .unwrap()
            .is_some()
    );
}

#[wasm_bindgen_test]
async fn room_line_hidden_in_room_and_sheet() {
    for place in [CardPlace::Room, CardPlace::Sheet] {
        let host = mount(Some(place), || card_for(switch("salon")));
        tick().await;
        assert_eq!(room_line(&host), None, "{place:?}");
    }
}

#[wasm_bindgen_test]
async fn unassigned_has_no_room_line() {
    let host = mount(None, || card_for(switch(UNASSIGNED_AREA)));
    tick().await;
    assert_eq!(room_line(&host), None);
}

#[wasm_bindgen_test]
async fn trailing_sits_outside_the_header() {
    let host = mount(None, || {
        let trailing = view! { <button type="button" role="switch" class="probe"></button> };
        view! {
            <CardFrame
                entity=switch("salon")
                on_click=Callback::new(|()| {})
                trailing=trailing.into_any()
                state_line="Off".to_owned()
            >
                <span></span>
            </CardFrame>
        }
    });
    tick().await;
    assert!(
        host.query_selector(".card__header .card__trailing")
            .unwrap()
            .is_none()
    );
    assert!(
        host.query_selector(".card__header [role=switch]")
            .unwrap()
            .is_none()
    );
    assert!(
        host.query_selector(".card__trailing [role=switch]")
            .unwrap()
            .is_some()
    );
    let state = host.query_selector(".card__state").unwrap().unwrap();
    assert_eq!(state.text_content().unwrap(), "Off");
}

fn light(level: u8) -> EntityView {
    let mut e = switch("salon");
    e.id = "light.bed".into();
    e.name = "Bed".into();
    e.kind = Kind::Light;
    e.component = Kind::Light.component().to_string();
    e.protocol_kind = Kind::Light;
    e.capabilities.brightness = true;
    e.state.value = StateValue::Light(LightState {
        on: true,
        brightness: Some(level),
        ..Default::default()
    });
    e
}

#[wasm_bindgen_test]
async fn light_card_shows_state_line_and_percent() {
    let host = mount(None, || card_for(light(36)));
    tick().await;
    let state = host.query_selector(".card__state").unwrap().unwrap();
    assert_eq!(state.text_content().unwrap(), "On · 14 %");
    let level = host.query_selector(".level__value").unwrap().unwrap();
    assert_eq!(level.text_content().unwrap(), "14 %");
    assert!(
        host.query_selector(".card__trailing [role=switch][aria-checked=true]")
            .unwrap()
            .is_some()
    );
}

#[wasm_bindgen_test]
async fn switch_toggle_is_trailing() {
    let host = mount(None, || card_for(switch("salon")));
    tick().await;
    assert!(
        host.query_selector(".card__trailing [role=switch][aria-checked=false]")
            .unwrap()
            .is_some()
    );
    let state = host.query_selector(".card__state").unwrap().unwrap();
    assert_eq!(state.text_content().unwrap(), "Off");
}

fn tunable(color_temp: Option<u32>) -> EntityView {
    let mut e = light(200);
    e.capabilities.color_modes.insert("color_temp".into());
    e.capabilities.min_mireds = Some(153);
    e.capabilities.max_mireds = Some(500);
    e.state.value = StateValue::Light(LightState {
        on: true,
        brightness: Some(200),
        color_temp,
        ..Default::default()
    });
    e
}

fn temperature_slider(host: &web_sys::Element) -> Option<web_sys::HtmlInputElement> {
    host.query_selector("input.slider--temperature")
        .unwrap()
        .map(|e| e.unchecked_into())
}

#[wasm_bindgen_test]
async fn a_tunable_white_light_has_a_warm_to_cool_slider_in_kelvin() {
    let host = mount(None, || card_for(tunable(Some(370))));
    tick().await;
    let slider = temperature_slider(&host).expect("temperature slider");
    // Warm on the left, cool on the right.
    assert_eq!(slider.min(), "2000");
    assert_eq!(slider.max(), "6540");
    assert_eq!(slider.value(), "2700");
    assert!(host.text_content().unwrap().contains("2700\u{a0}K"));
}

#[wasm_bindgen_test]
async fn a_light_without_colour_temperature_has_no_temperature_slider() {
    let mut on_off = light(200);
    on_off.capabilities.brightness = false;
    let mut rgb = light(200);
    rgb.capabilities.color_modes.insert("rgb".into());
    for entity in [on_off, rgb] {
        let host = mount(None, move || card_for(entity));
        tick().await;
        assert!(temperature_slider(&host).is_none());
    }
}

#[wasm_bindgen_test]
async fn moving_the_temperature_slider_sends_mireds() {
    let stub = FetchStub::install();
    let host = mount(None, || card_for(tunable(None)));
    tick().await;
    let slider = temperature_slider(&host).expect("temperature slider");
    slider.set_value("4000");
    let init = web_sys::EventInit::new();
    init.set_bubbles(true);
    let event = web_sys::Event::new_with_event_init_dict("change", &init).unwrap();
    slider.dispatch_event(&event).unwrap();
    let sent = stub.wait_for("POST").await.expect("a command");
    let body: serde_json::Value = serde_json::from_str(&sent.body).unwrap();
    assert_eq!(
        body,
        serde_json::json!({"type": "turn_on", "color_temp": 250})
    );
}
