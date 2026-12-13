#![cfg(target_arch = "wasm32")]
//! The "offline, reconnecting" banner and the greyed-out dashboard while the hub is out of reach.

use leptos::prelude::*;
use leptos::task::tick;
use leptos_router::components::Router;
use nidoo_api::ConnectionStatus;
use nidoo_web::house::House;
use nidoo_web::i18n::Lang;
use nidoo_web::shell::Shell;
use nidoo_web::theme::Theme;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

async fn mount(house: House) -> (Box<dyn std::any::Any>, web_sys::Element) {
    let document = web_sys::window().unwrap().document().unwrap();
    let host = document.create_element("div").unwrap();
    document.body().unwrap().append_child(&host).unwrap();
    let app = leptos::mount::mount_to(host.clone().unchecked_into(), move || {
        provide_context(house);
        provide_context(RwSignal::new(Theme::Auto));
        provide_context(RwSignal::new(Lang::En));
        nidoo_web::nav::install_nav();
        let badge: Signal<Option<String>> = Signal::stored(None);
        view! {
            <Router>
                <Shell
                    climate_on=Signal::from(false)
                    alarm_armed=Signal::from(false)
                    solar_active=Signal::from(false)
                    alerts_badge=badge
                >
                    ()
                </Shell>
            </Router>
        }
    });
    tick().await;
    (Box::new(app), host)
}

fn banner_text(host: &web_sys::Element) -> Option<String> {
    let banner = host.query_selector(".connection-banner").unwrap()?;
    let el: web_sys::HtmlElement = banner.unchecked_into();
    if el.hidden() {
        None
    } else {
        el.text_content().filter(|t| !t.is_empty())
    }
}

fn shell_offline(host: &web_sys::Element) -> bool {
    host.query_selector(".shell--offline").unwrap().is_some()
}

#[wasm_bindgen_test]
async fn banner_follows_the_connection() {
    let house = House::new();
    let (_app, host) = mount(house).await;

    // The first connect is not a loss.
    assert_eq!(banner_text(&host), None);
    assert!(!shell_offline(&host));

    house.connection.set(ConnectionStatus::Online);
    tick().await;
    assert_eq!(banner_text(&host), None);

    house.connection.set(ConnectionStatus::Offline {
        reason: "closed".into(),
    });
    tick().await;
    assert_eq!(
        banner_text(&host).as_deref(),
        Some("Offline: reconnecting to the house…")
    );
    assert!(shell_offline(&host));

    // A retry in flight is still a loss once the house has been up.
    house.connection.set(ConnectionStatus::Connecting);
    tick().await;
    assert!(banner_text(&host).is_some());
    assert!(shell_offline(&host));

    house.connection.set(ConnectionStatus::Online);
    tick().await;
    assert_eq!(banner_text(&host), None);
    assert!(!shell_offline(&host));
}

#[wasm_bindgen_test]
async fn banner_shows_when_the_first_connect_fails() {
    let house = House::new();
    let (_app, host) = mount(house).await;
    house.connection.set(ConnectionStatus::Offline {
        reason: "refused".into(),
    });
    tick().await;
    assert!(banner_text(&host).is_some());
    assert!(shell_offline(&host));

    // The back-off retry sets Connecting again: the hub has still never been reached, so the
    // banner must not flicker away while the connect times out.
    house.connection.set(ConnectionStatus::Connecting);
    tick().await;
    assert!(banner_text(&host).is_some());
    assert!(shell_offline(&host));

    house.connection.set(ConnectionStatus::Online);
    tick().await;
    assert_eq!(banner_text(&host), None);
    assert!(!shell_offline(&host));
}
