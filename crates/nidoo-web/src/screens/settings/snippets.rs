#[cfg(target_arch = "wasm32")]
use super::widgets::DASH;
use crate::i18n::settings::{
    CLAUDE_CODE_SNIPPET, CLAUDE_DESKTOP_SNIPPET, CODEX_SNIPPET, SettingsText as T, settings_text,
};
use crate::i18n::use_lang;
use leptos::prelude::*;
#[cfg(target_arch = "wasm32")]
use leptos::task::spawn_local;

/// This page's origin, where the hub lives.
pub(super) fn origin() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|w| w.location().origin().ok())
            .unwrap_or_else(|| DASH.to_owned())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        crate::i18n::settings::NO_ORIGIN.to_owned()
    }
}

pub(super) fn claude_code_snippet(origin: &str) -> String {
    CLAUDE_CODE_SNIPPET.replace("{origin}", origin)
}

pub(super) fn codex_snippet(origin: &str) -> String {
    CODEX_SNIPPET.replace("{origin}", origin)
}

pub(super) fn claude_desktop_snippet(origin: &str) -> String {
    // Written by hand so the keys keep the order of docs/users/assistants-mcp.md (`command` before `args`).
    CLAUDE_DESKTOP_SNIPPET.replace(
        "{origin}",
        &serde_json::Value::String(origin.to_owned()).to_string(),
    )
}

/// Whether the async clipboard API is there: browsers only expose it in a secure context, so a
/// hub opened over plain http from a LAN address (`http://192.168.1.10:8081`) has none.
#[cfg(target_arch = "wasm32")]
pub(super) fn clipboard_api() -> Option<web_sys::Clipboard> {
    let navigator = web_sys::window()?.navigator();
    let clipboard = js_sys::Reflect::get(&navigator, &"clipboard".into()).ok()?;
    (!clipboard.is_undefined() && !clipboard.is_null()).then(|| navigator.clipboard())
}

/// Copies `text` through a hidden textarea and `execCommand("copy")`, the path left when the
/// clipboard API is missing. Must run inside the click, while the page still has the gesture.
#[cfg(target_arch = "wasm32")]
pub(super) fn copy_with_textarea(text: &str) -> bool {
    use wasm_bindgen::JsCast;
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return false;
    };
    let Some(body) = document.body() else {
        return false;
    };
    let Some(area) = document
        .create_element("textarea")
        .ok()
        .and_then(|e| e.dyn_into::<web_sys::HtmlTextAreaElement>().ok())
    else {
        return false;
    };
    let focused = document
        .active_element()
        .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok());
    area.set_value(text);
    let _ = area.set_attribute("readonly", "");
    let _ = area.set_attribute("aria-hidden", "true");
    let style = web_sys::HtmlElement::style(&area);
    for (name, value) in [
        ("position", "fixed"),
        ("top", "0"),
        ("left", "0"),
        ("opacity", "0"),
        ("pointer-events", "none"),
    ] {
        let _ = style.set_property(name, value);
    }
    if body.append_child(&area).is_err() {
        return false;
    }
    area.select();
    let copied = document
        .dyn_ref::<web_sys::HtmlDocument>()
        .and_then(|d| d.exec_command("copy").ok())
        .unwrap_or(false);
    area.remove();
    if let Some(focused) = focused {
        let _ = focused.focus();
    }
    copied
}

/// A copy button's state: `None` at rest, then whether the last copy worked, for a moment.
pub(super) type CopyOutcome = Option<bool>;

#[component]
pub(crate) fn CopyButton(text: String) -> impl IntoView {
    let lang = use_lang();
    let outcome = RwSignal::new(None::<bool>);
    let on_click = move |_| {
        #[cfg(target_arch = "wasm32")]
        {
            let text = text.clone();
            // The fallback runs now, inside the click; the clipboard API is async.
            let api = clipboard_api();
            let sync = api.is_none().then(|| copy_with_textarea(&text));
            spawn_local(async move {
                let ok = match (sync, api) {
                    (Some(ok), _) => ok,
                    (None, Some(api)) => {
                        wasm_bindgen_futures::JsFuture::from(api.write_text(&text))
                            .await
                            .is_ok()
                            || copy_with_textarea(&text)
                    }
                    (None, None) => false,
                };
                outcome.set(Some(ok));
                gloo_timers::future::TimeoutFuture::new(if ok { 1500 } else { 3000 }).await;
                outcome.try_set(None);
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = &text;
    };
    let label = move |o: CopyOutcome| match o {
        None => T::Copy,
        Some(true) => T::Copied,
        Some(false) => T::CopyFailed,
    };
    view! {
        <button
            type="button"
            class="chip snippet__copy"
            class:snippet__copy--done=move || outcome.get() == Some(true)
            class:snippet__copy--failed=move || outcome.get() == Some(false)
            on:click=on_click
        >
            <span
                class="snippet__copy-glyph"
                inner_html=move || {
                    if outcome.get() == Some(true) { crate::icons::CHECK } else { crate::icons::COPY }
                }
            ></span>
            <span aria-live="polite">{move || settings_text(lang(), label(outcome.get()))}</span>
        </button>
    }
}

/// A block of text to paste somewhere, with its copy button in the corner. Without a title the
/// button sits on the text's own line (a one-line value such as the endpoint).
#[component]
pub(super) fn Snippet(#[prop(optional)] title: Option<T>, text: String) -> impl IntoView {
    let lang = use_lang();
    match title {
        Some(title) => view! {
            <div class="snippet">
                <div class="snippet__bar">
                    <h3 class="snippet__title">{move || settings_text(lang(), title)}</h3>
                    <CopyButton text=text.clone() />
                </div>
                <pre class="snippet__code">{text}</pre>
            </div>
        }
        .into_any(),
        None => view! {
            <div class="snippet snippet--inline">
                <pre class="snippet__code">{text.clone()}</pre>
                <CopyButton text=text />
            </div>
        }
        .into_any(),
    }
}
