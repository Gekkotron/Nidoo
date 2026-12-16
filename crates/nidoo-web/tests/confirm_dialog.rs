#![cfg(target_arch = "wasm32")]

use leptos::prelude::*;
use leptos::task::tick;
use nidoo_web::components::confirm::ConfirmDialog;
use nidoo_web::components::popup::{Popup, PopupSize};
use wasm_bindgen::JsCast;
use wasm_bindgen_test::*;
use web_sys::Element;
wasm_bindgen_test_configure!(run_in_browser);

fn host() -> Element {
    let document = web_sys::window().unwrap().document().unwrap();
    let host = document.create_element("div").unwrap();
    document.body().unwrap().append_child(&host).unwrap();
    host
}

async fn settle() {
    tick().await;
    gloo_timers::future::TimeoutFuture::new(50).await;
    tick().await;
}

fn one(host: &Element, selector: &str) -> Element {
    host.query_selector(selector)
        .unwrap()
        .unwrap_or_else(|| panic!("no {selector}"))
}

#[wasm_bindgen_test]
async fn confirm_dialog_is_named_by_its_prompt_and_reports_both_buttons() {
    let host = host();
    let confirmed = RwSignal::new(0);
    let cancelled = RwSignal::new(0);
    let mounted = leptos::mount::mount_to(host.clone().unchecked_into(), move || {
        view! {
            <ConfirmDialog
                class="host-a"
                actions_class="host-a__actions"
                prompt="Delete A?"
                cancel="Cancel"
                confirm="Delete"
                on_confirm=Callback::new(move |()| confirmed.update(|n| *n += 1))
                on_cancel=Callback::new(move |()| cancelled.update(|n| *n += 1))
            >
                "Gone for good."
            </ConfirmDialog>
            <ConfirmDialog
                class="host-b"
                actions_class="host-b__actions"
                prompt="Delete B?"
                cancel="Cancel"
                confirm="Delete"
                busy=true
                on_confirm=Callback::new(|()| {})
                on_cancel=Callback::new(|()| {})
            />
        }
    });
    std::mem::forget(mounted);
    settle().await;

    let a = one(&host, ".host-a");
    assert_eq!(a.get_attribute("role").as_deref(), Some("alertdialog"));
    let id = a.get_attribute("aria-labelledby").expect("labelled");
    let label = web_sys::window()
        .unwrap()
        .document()
        .unwrap()
        .get_element_by_id(&id)
        .expect("the prompt carries the id");
    assert_eq!(label.text_content().as_deref(), Some("Delete A?"));
    assert!(a.text_content().unwrap().contains("Gone for good."));
    assert_ne!(
        id,
        one(&host, ".host-b")
            .get_attribute("aria-labelledby")
            .unwrap(),
        "two dialogs never share a label id"
    );

    one(&host, ".host-a__actions .btn--danger")
        .unchecked_into::<web_sys::HtmlElement>()
        .click();
    one(&host, ".host-a__actions .btn--ghost")
        .unchecked_into::<web_sys::HtmlElement>()
        .click();
    assert_eq!(
        (confirmed.get_untracked(), cancelled.get_untracked()),
        (1, 1)
    );

    let busy = one(&host, ".host-b__actions .btn--danger");
    assert!(
        busy.has_attribute("disabled"),
        "busy disables the confirm button"
    );
}

#[wasm_bindgen_test]
async fn popup_is_named_by_its_title() {
    let host = host();
    let open = RwSignal::new(true);
    let mounted = leptos::mount::mount_to(host.clone().unchecked_into(), move || {
        view! { <Popup open=open title="Room settings".to_string() size=PopupSize::Small>"x"</Popup> }
    });
    std::mem::forget(mounted);
    settle().await;
    let dialog = one(&host, "dialog");
    let id = dialog.get_attribute("aria-labelledby").expect("labelled");
    let title = one(&host, ".popup__title");
    assert_eq!(title.id(), id);
}
