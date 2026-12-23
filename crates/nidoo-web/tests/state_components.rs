//! The shared empty, loading and error states.
#![cfg(target_arch = "wasm32")]

use leptos::prelude::*;
use leptos::task::tick;
use nidoo_web::components::state::{EmptyState, ErrorLine, Loading};
use nidoo_web::i18n::Lang;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

fn host() -> web_sys::Element {
    let document = web_sys::window().unwrap().document().unwrap();
    let host = document.create_element("div").unwrap();
    document.body().unwrap().append_child(&host).unwrap();
    host
}

fn find(host: &web_sys::Element, selector: &str) -> Option<web_sys::Element> {
    host.query_selector(selector).unwrap()
}

fn text(host: &web_sys::Element, selector: &str) -> String {
    find(host, selector)
        .unwrap_or_else(|| panic!("no {selector}"))
        .text_content()
        .unwrap_or_default()
}

#[wasm_bindgen_test]
async fn empty_state_shows_only_what_it_was_given() {
    let host = host();
    let _m = leptos::mount::mount_to(host.clone().unchecked_into(), || {
        view! { <EmptyState title="Nothing here" /> }
    });
    tick().await;
    assert_eq!(text(&host, ".empty-state__title"), "Nothing here");
    assert!(find(&host, ".empty-state__icon").is_none());
    assert!(find(&host, ".empty-state__hint").is_none());
    assert!(find(&host, ".empty-state__action").is_none());
}

#[wasm_bindgen_test]
async fn empty_state_shows_icon_hint_and_action_and_follows_the_title() {
    let host = host();
    let title = RwSignal::new("No rooms");
    let _m = leptos::mount::mount_to(host.clone().unchecked_into(), move || {
        view! {
            <EmptyState
                icon=r#"<svg viewBox="0 0 1 1"></svg>"#
                title=move || title.get()
                hint="Add one"
                action=|| view! { <button type="button">"Add"</button> }
            />
        }
    });
    tick().await;
    assert!(find(&host, ".empty-state__icon svg").is_some());
    assert_eq!(text(&host, ".empty-state__hint"), "Add one");
    assert_eq!(text(&host, ".empty-state__action button"), "Add");
    title.set("Aucune pièce");
    tick().await;
    assert_eq!(text(&host, ".empty-state__title"), "Aucune pièce");
}

#[wasm_bindgen_test]
async fn loading_is_a_busy_status_with_or_without_a_label() {
    let host = host();
    let _m = leptos::mount::mount_to(host.clone().unchecked_into(), || {
        view! {
            <div class="bare">
                <Loading />
            </div>
            <div class="named">
                <Loading label="Loading…" />
            </div>
        }
    });
    tick().await;
    let bare = find(&host, ".bare .loading-state").unwrap();
    assert_eq!(bare.get_attribute("aria-busy").as_deref(), Some("true"));
    assert_eq!(bare.get_attribute("role").as_deref(), Some("status"));
    assert!(find(&host, ".bare .loading-state__bar").is_some());
    assert_eq!(text(&host, ".named .loading-state"), "Loading…");
    assert!(find(&host, ".named .loading-state__bar").is_none());
}

#[wasm_bindgen_test]
async fn error_line_is_an_alert_and_retries_in_the_screen_language() {
    let host = host();
    let lang = RwSignal::new(Lang::En);
    let tries = RwSignal::new(0);
    let _m = leptos::mount::mount_to(host.clone().unchecked_into(), move || {
        provide_context(lang);
        view! {
            <div class="plain">
                <ErrorLine message="Broken" class="backup__z2m-error" />
            </div>
            <div class="again">
                <ErrorLine
                    message="Broken"
                    retry=Callback::new(move |()| tries.update(|n| *n += 1))
                />
            </div>
        }
    });
    tick().await;
    let plain = find(&host, ".plain .error-line.backup__z2m-error").unwrap();
    assert_eq!(plain.get_attribute("role").as_deref(), Some("alert"));
    assert_eq!(plain.text_content().as_deref(), Some("Broken"));
    assert_eq!(text(&host, ".again .error-line__retry"), "Retry");
    find(&host, ".again .error-line__retry")
        .unwrap()
        .unchecked_into::<web_sys::HtmlElement>()
        .click();
    assert_eq!(tries.get_untracked(), 1);
    lang.set(Lang::Fr);
    tick().await;
    assert_eq!(text(&host, ".again .error-line__retry"), "Réessayer");
}
