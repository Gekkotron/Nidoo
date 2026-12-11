use crate::energy_view::{EnergyView, energy_view, set_energy_view};
use crate::house::House;
use crate::i18n::settings::{SettingsText as T, settings_text};
use crate::i18n::setup::{SetupText, setup_text};
use crate::i18n::{Lang, use_lang};
use crate::theme::Theme;
use leptos::prelude::*;
use leptos::task::spawn_local;
use nidoo_api::SetupStatus;

pub(super) const DASH: &str = "—";

#[component]
pub(super) fn Panel(title: T, children: Children) -> impl IntoView {
    let lang = use_lang();
    view! {
        <section class="sheet__panel">
            <h2 class="sheet__heading">{move || settings_text(lang(), title)}</h2>
            {children()}
        </section>
    }
}

#[component]
pub(super) fn Row(label: T, #[prop(into)] value: Signal<String>) -> impl IntoView {
    let lang = use_lang();
    view! {
        <div class="sheet__row">
            <dt>{move || settings_text(lang(), label)}</dt>
            <dd>{value}</dd>
        </div>
    }
}

pub(super) fn yes_no(lang: Lang, value: bool) -> String {
    settings_text(lang, if value { T::Yes } else { T::No }).to_owned()
}

#[component]
pub(super) fn ThemeSwitch() -> impl IntoView {
    let theme = expect_context::<RwSignal<Theme>>();
    let lang = use_lang();
    let segment = move |value: Theme| {
        view! {
            <button
                type="button"
                class="chip segmented__option"
                class:chip--selected=move || theme.get() == value
                aria-pressed=move || (theme.get() == value).to_string()
                on:click=move |_| theme.set(value)
            >
                {value.label()}
            </button>
        }
    };
    view! {
        <div class="segmented" role="group" aria-label=move || settings_text(lang(), T::Theme)>
            {segment(Theme::Auto)} {segment(Theme::Night)} {segment(Theme::Ivoire)}
        </div>
    }
}

#[component]
pub(super) fn EnergyViewSwitch() -> impl IntoView {
    let house = expect_context::<House>();
    let lang = use_lang();
    let segment = move |value: EnergyView, text: T| {
        view! {
            <button
                type="button"
                class="chip segmented__option"
                class:chip--selected=move || energy_view(house) == value
                aria-pressed=move || (energy_view(house) == value).to_string()
                on:click=move |_| set_energy_view(house, value)
            >
                {move || settings_text(lang(), text)}
            </button>
        }
    };
    view! {
        <div class="segmented" role="group" aria-label=move || settings_text(lang(), T::EnergyView)>
            {segment(EnergyView::Classic, T::EnergyViewClassic)}
            {segment(EnergyView::Flux, T::EnergyViewFlux)}
            {segment(EnergyView::Orbite, T::EnergyViewOrbite)}
        </div>
    }
}

/// The hub's setup status, read once. A failed read keeps the hub's wording so the page can
/// show it instead of a form that would save over the stored values.
pub(super) fn load_status() -> RwSignal<Option<Result<SetupStatus, String>>> {
    let status = RwSignal::new(None);
    spawn_local(async move {
        let result = crate::api::setup::get_setup().await.map_err(|e| e.error);
        status.try_set(Some(result));
    });
    status
}

/// Why the stored values could not be read.
pub(super) fn load_failed(lang: Lang, error: String) -> impl IntoView {
    view! {
        <p class="settings__empty" role="alert">
            {format!("{} {error}", setup_text(lang, SetupText::LoadFailed))}
        </p>
    }
}
