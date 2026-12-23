//! The empty, loading and error states every screen shares.

use leptos::prelude::*;
use leptos::text_prop::TextProp;

use crate::i18n::setup::{SetupText, setup_text};
use crate::i18n::use_lang;

/// What a list or page shows when it has nothing: a title, and optionally an icon (inline SVG),
/// a line of advice and one thing to do about it.
#[component]
pub fn EmptyState(
    #[prop(into)] title: TextProp,
    #[prop(optional)] icon: Option<&'static str>,
    #[prop(optional, into)] hint: Option<TextProp>,
    #[prop(optional, into)] action: Option<ViewFn>,
    /// An extra class, for where the screen places it.
    #[prop(optional)]
    class: &'static str,
) -> impl IntoView {
    view! {
        <div class=["empty-state", class].join(" ")>
            {icon.map(|svg| {
                view! { <span class="empty-state__icon" aria-hidden="true" inner_html=svg></span> }
            })}
            <p class="empty-state__title">{move || title.get()}</p>
            {hint.map(|hint| view! { <p class="empty-state__hint">{move || hint.get()}</p> })}
            {action.map(|action| view! { <div class="empty-state__action">{action.run()}</div> })}
        </div>
    }
}

/// Waiting for the hub: the label, or a pulsing bar where there are no words.
#[component]
pub fn Loading(#[prop(optional, into)] label: Option<TextProp>) -> impl IntoView {
    view! {
        <p class="loading-state" role="status" aria-busy="true">
            {match label {
                Some(label) => (move || label.get()).into_any(),
                None => {
                    view! { <span class="loading-state__bar" aria-hidden="true"></span> }.into_any()
                }
            }}
        </p>
    }
}

/// Why something failed, with a button to try again when the screen can.
#[component]
pub fn ErrorLine(
    #[prop(into)] message: TextProp,
    #[prop(optional, into)] retry: Option<Callback<()>>,
    /// An extra class, for where the screen places it.
    #[prop(optional)]
    class: &'static str,
) -> impl IntoView {
    let lang = use_lang();
    view! {
        <p class=["error-line", class].join(" ") role="alert">
            <span>{move || message.get()}</span>
            {retry.map(|retry| {
                view! {
                    <button
                        type="button"
                        class="btn btn--compact error-line__retry"
                        on:click=move |_| retry.run(())
                    >
                        {move || setup_text(lang(), SetupText::Retry)}
                    </button>
                }
            })}
        </p>
    }
}
