#![cfg(target_arch = "wasm32")]

use leptos::prelude::*;
use leptos::task::tick;
use leptos_router::components::Router;
use nidoo_api::{EntityView, WsEvent};
use nidoo_core::model::{
    Capabilities, CoverState, EntityCategory, EntityState, Kind, StateValue, UiOverride,
};
use nidoo_web::cards::cover::CoverCard;
use nidoo_web::commands::Pending;
use nidoo_web::components::card_place::InSheet;
use nidoo_web::components::toast::Toasts;
use nidoo_web::house::House;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

fn entity(
    id: &str,
    name: &str,
    kind: Kind,
    part_of: Option<&str>,
    value: StateValue,
) -> EntityView {
    EntityView {
        id: id.into(),
        device_id: None,
        name: name.into(),
        device_name: None,
        label: None,
        kind,
        protocol_kind: kind,
        component: kind.component().to_string(),
        device_class: None,
        unit: None,
        icon: None,
        category: EntityCategory::Primary,
        enabled_by_default: true,
        area: "salon".into(),
        part_of: part_of.map(Into::into),
        capabilities: Capabilities::default(),
        ui: UiOverride::default(),
        state: EntityState {
            value,
            ..Default::default()
        },
    }
}

#[wasm_bindgen_test]
async fn moving_badge_follows_the_child_without_a_rebuild() {
    let document = web_sys::window().unwrap().document().unwrap();
    let host = document.create_element("div").unwrap();
    document.body().unwrap().append_child(&host).unwrap();

    let cover = entity(
        "cover.hall",
        "Hall",
        Kind::Cover,
        None,
        StateValue::Cover(CoverState {
            state: Some("open".into()),
            position: Some(100),
            tilt: None,
        }),
    );
    let house = House::new();
    house.apply(WsEvent::EntityUpserted(cover.clone()));
    house.apply(WsEvent::EntityUpserted(entity(
        "binary_sensor.hall_moving",
        "Hall Moving",
        Kind::BinarySensor,
        Some("cover.hall"),
        StateValue::OnOff(false),
    )));
    let _mounted = leptos::mount::mount_to(host.clone().unchecked_into(), move || {
        provide_context(house);
        provide_context(Toasts::new());
        provide_context(Pending::new());
        view! {
            <Router>
                <CoverCard entity=cover.clone() />
            </Router>
        }
    });
    tick().await;
    let name = host.query_selector(".card__name").unwrap().expect("card");
    assert!(host.query_selector(".badge").unwrap().is_none());

    house.apply(WsEvent::StateChanged {
        id: "binary_sensor.hall_moving".into(),
        state: EntityState {
            value: StateValue::OnOff(true),
            ..Default::default()
        },
    });
    tick().await;
    let badge = host.query_selector(".badge").unwrap().expect("badge shows");
    assert_eq!(badge.text_content().as_deref(), Some("Moving"));
    assert!(name.is_connected(), "the card was not rebuilt");

    house.apply(WsEvent::StateChanged {
        id: "binary_sensor.hall_moving".into(),
        state: EntityState {
            value: StateValue::OnOff(false),
            ..Default::default()
        },
    });
    tick().await;
    assert!(host.query_selector(".badge").unwrap().is_none());
}

/// Mounts `cover` as the sheet does, and returns the page element holding it.
fn mount_in_sheet(cover: EntityView) -> (web_sys::Element, impl Sized) {
    let window = web_sys::window().unwrap();
    // The shell follows the browser language unless one is saved; pin English for the labels.
    window
        .local_storage()
        .unwrap()
        .unwrap()
        .set_item("nidoo.lang", "en")
        .unwrap();
    let document = window.document().unwrap();
    let host = document.create_element("div").unwrap();
    document.body().unwrap().append_child(&host).unwrap();
    let house = House::new();
    house.apply(WsEvent::EntityUpserted(cover.clone()));
    let mounted = leptos::mount::mount_to(host.clone().unchecked_into(), move || {
        provide_context(house);
        provide_context(Toasts::new());
        provide_context(Pending::new());
        view! {
            <Router>
                <InSheet>
                    <CoverCard entity=cover.clone() />
                </InSheet>
            </Router>
        }
    });
    (host, mounted)
}

fn tilting(id: &str, tilt: bool) -> EntityView {
    let mut cover = entity(
        id,
        "Blind",
        Kind::Cover,
        None,
        StateValue::Cover(CoverState {
            state: Some("open".into()),
            position: Some(100),
            tilt: tilt.then_some(35),
        }),
    );
    cover.capabilities.position = true;
    cover.capabilities.tilt = tilt;
    cover
}

#[wasm_bindgen_test]
async fn a_tilting_cover_shows_a_tilt_slider_on_its_sheet() {
    let (host, _mounted) = mount_in_sheet(tilting("cover.blind", true));
    tick().await;
    let slider: web_sys::HtmlInputElement = host
        .query_selector("input[aria-label='Tilt']")
        .unwrap()
        .expect("tilt slider")
        .unchecked_into();
    assert_eq!(slider.value(), "35");
    for label in ["Open slats", "Close slats"] {
        assert!(
            host.query_selector(&format!("button[aria-label='{label}']"))
                .unwrap()
                .is_some(),
            "{label}"
        );
    }
}

#[wasm_bindgen_test]
async fn a_plain_roller_shutter_has_no_tilt_controls() {
    let (host, _mounted) = mount_in_sheet(tilting("cover.shutter", false));
    tick().await;
    assert!(
        host.query_selector(".slider").unwrap().is_some(),
        "position"
    );
    assert!(
        host.query_selector("input[aria-label='Tilt']")
            .unwrap()
            .is_none()
    );
    assert!(
        host.query_selector("button[aria-label='Open slats']")
            .unwrap()
            .is_none()
    );
}
