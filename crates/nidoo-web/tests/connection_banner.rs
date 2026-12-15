#![cfg(target_arch = "wasm32")]
//! The "offline, reconnecting" banner and the greyed-out dashboard while the hub is out of reach.

use leptos::prelude::*;
use leptos::task::tick;
use leptos_router::components::Router;
use nidoo_api::ConnectionStatus;
use nidoo_core::dashboard::{Span, Widget, WidgetConfig, WidgetKind};
use nidoo_web::dashboards::grid::Grid;
use nidoo_web::house::House;
use nidoo_web::i18n::Lang;
use nidoo_web::shell::Shell;
use nidoo_web::theme::Theme;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

async fn mount(house: House) -> (Box<dyn std::any::Any>, web_sys::Element) {
    with_styles();
    let document = web_sys::window().unwrap().document().unwrap();
    let host = document.create_element("div").unwrap();
    document.body().unwrap().append_child(&host).unwrap();
    let app = leptos::mount::mount_to(host.clone().unchecked_into(), move || {
        provide_context(house);
        provide_context(RwSignal::new(Theme::Auto));
        provide_context(RwSignal::new(Lang::En));
        provide_context(nidoo_web::components::toast::Toasts::new());
        provide_context(nidoo_web::commands::Pending::new());
        provide_context(nidoo_web::components::confirm::Confirming::new());
        nidoo_web::nav::install_nav();
        let badge: Signal<Option<String>> = Signal::stored(None);
        let widgets = Signal::stored(vec![Widget {
            id: "w1".into(),
            kind: WidgetKind::Light,
            span: Span::X1x1,
            config: WidgetConfig::Entity {
                entity_id: "light.k".into(),
                title: None,
            },
            pos: None,
        }]);
        view! {
            <Router>
                <Shell
                    climate_on=Signal::from(false)
                    alarm_armed=Signal::from(false)
                    solar_active=Signal::from(false)
                    alerts_badge=badge
                >
                    <Grid widgets />
                </Shell>
            </Router>
        }
    });
    tick().await;
    (Box::new(app), host)
}

/// The app's stylesheets, so the idle banner's computed style can be read.
fn with_styles() {
    let document = web_sys::window().unwrap().document().unwrap();
    if document
        .get_element_by_id("connection-banner-test-styles")
        .is_some()
    {
        return;
    }
    let style = document.create_element("style").unwrap();
    style.set_id("connection-banner-test-styles");
    style.set_text_content(Some(concat!(
        include_str!("../styles/tokens.css"),
        include_str!("../styles/main.css"),
    )));
    document.head().unwrap().append_child(&style).unwrap();
}

fn banner(host: &web_sys::Element) -> web_sys::HtmlElement {
    host.query_selector(".connection-banner")
        .unwrap()
        .expect("the live region is always in the page")
        .unchecked_into()
}

fn banner_text(host: &web_sys::Element) -> Option<String> {
    banner(host).text_content().filter(|t| !t.is_empty())
}

fn shell_offline(host: &web_sys::Element) -> bool {
    host.query_selector(".shell--offline").unwrap().is_some()
}

fn widget_inert(host: &web_sys::Element) -> bool {
    host.query_selector(".dashboard-grid > .widget")
        .unwrap()
        .expect("the test dashboard has a widget")
        .has_attribute("inert")
}

fn computed(el: &web_sys::Element, property: &str) -> String {
    web_sys::window()
        .unwrap()
        .get_computed_style(el)
        .unwrap()
        .unwrap()
        .get_property_value(property)
        .unwrap()
}

#[wasm_bindgen_test]
async fn banner_follows_the_connection() {
    let house = House::new();
    let (_app, host) = mount(house).await;

    // The first connect is not a loss.
    assert_eq!(banner_text(&host), None);
    assert!(!shell_offline(&host));

    house.link.set(ConnectionStatus::Online);
    tick().await;
    assert_eq!(banner_text(&host), None);

    house.link.set(ConnectionStatus::Offline {
        reason: "closed".into(),
    });
    tick().await;
    assert_eq!(
        banner_text(&host).as_deref(),
        Some("Offline: reconnecting to the house…")
    );
    assert!(shell_offline(&host));

    // A retry in flight is still a loss once the house has been up.
    house.link.set(ConnectionStatus::Connecting);
    tick().await;
    assert!(banner_text(&host).is_some());
    assert!(shell_offline(&host));

    house.link.set(ConnectionStatus::Online);
    tick().await;
    assert_eq!(banner_text(&host), None);
    assert!(!shell_offline(&host));
}

#[wasm_bindgen_test]
async fn banner_shows_when_the_first_connect_fails() {
    let house = House::new();
    let (_app, host) = mount(house).await;
    house.link.set(ConnectionStatus::Offline {
        reason: "refused".into(),
    });
    tick().await;
    assert!(banner_text(&host).is_some());
    assert!(shell_offline(&host));

    // The back-off retry sets Connecting again: the hub has still never been reached, so the
    // banner must not flicker away while the connect times out.
    house.link.set(ConnectionStatus::Connecting);
    tick().await;
    assert!(banner_text(&host).is_some());
    assert!(shell_offline(&host));

    house.link.set(ConnectionStatus::Online);
    tick().await;
    assert_eq!(banner_text(&host), None);
    assert!(!shell_offline(&host));
}

#[wasm_bindgen_test]
async fn the_live_region_stays_in_the_accessibility_tree_while_idle() {
    // A region that enters the tree and gets its text in the same update is often not announced:
    // the box is never `hidden` (display: none), only visually hidden while it has nothing to say.
    let house = House::new();
    let (_app, host) = mount(house).await;
    house.link.set(ConnectionStatus::Online);
    tick().await;
    let idle = banner(&host);
    assert!(!idle.hidden());
    assert_eq!(idle.get_attribute("role").as_deref(), Some("status"));
    assert_ne!(computed(&idle, "display"), "none");
    assert_ne!(computed(&idle, "visibility"), "hidden");

    house.link.set(ConnectionStatus::Offline {
        reason: "closed".into(),
    });
    tick().await;
    let shown = banner(&host);
    assert!(
        shown.is_same_node(Some(&idle)),
        "the same element, not a new one"
    );
    assert!(!shown.hidden());
    assert_ne!(computed(&shown, "display"), "none");
}

#[wasm_bindgen_test]
async fn dashboard_widgets_take_no_input_while_offline() {
    // pointer-events alone left the edit overlay clickable and the buttons reachable by Tab.
    let house = House::new();
    let (_app, host) = mount(house).await;
    house.link.set(ConnectionStatus::Online);
    tick().await;
    assert!(!widget_inert(&host));

    house.link.set(ConnectionStatus::Offline {
        reason: "closed".into(),
    });
    tick().await;
    assert!(widget_inert(&host));

    house.link.set(ConnectionStatus::Online);
    tick().await;
    assert!(!widget_inert(&host));
}

#[wasm_bindgen_test]
async fn a_broker_outage_is_not_a_lost_link_to_the_house() {
    // The hub's own MQTT link lands in `connection` (the sidebar pill, the Broker page); the page
    // is still connected to the hub, so there is nothing to reconnect.
    let house = House::new();
    let (_app, host) = mount(house).await;
    house.link.set(ConnectionStatus::Online);
    house.connection.set(ConnectionStatus::Offline {
        reason: "broker down".into(),
    });
    tick().await;
    assert_eq!(banner_text(&host), None);
    assert!(!shell_offline(&host));
    assert!(!widget_inert(&host));
}
