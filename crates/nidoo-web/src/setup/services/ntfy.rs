//! The ntfy form under the push key: a second channel for the same notifications, saved in the
//! push section. The access token is write-only, as every secret.

use leptos::prelude::*;
use nidoo_api::{NtfySends, NtfyView};
use serde_json::{Value, json};

use super::keys::{SaveRow, save};
use super::with_fields;
use crate::i18n::setup::{SetupText, use_setup_text};
use crate::setup::connection::TextField;

/// A labelled on/off switch.
#[component]
fn Switch(label: SetupText, on: RwSignal<bool>) -> impl IntoView {
    let t = use_setup_text();
    view! {
        <label class="override__flag svc__switch">
            <span class="override__label">{move || t(label)}</span>
            <button
                type="button"
                role="switch"
                class="switch"
                class:switch--on=move || on.get()
                aria-checked=move || on.get().to_string()
                on:click=move |_| on.update(|v| *v = !*v)
            >
                <span class="switch__knob"></span>
            </button>
        </label>
    }
}

#[component]
pub fn NtfyFields(base: Value, applying_target: String) -> impl IntoView {
    let t = use_setup_text();
    let view: NtfyView = serde_json::from_value(base["ntfy"].clone()).unwrap_or_default();
    let token_saved = view.token_set;
    let url = RwSignal::new(view.url.unwrap_or_default());
    let topic = RwSignal::new(view.topic);
    let token = RwSignal::new(String::new());
    let remove_token = RwSignal::new(false);
    let hub_url = RwSignal::new(view.hub_url.unwrap_or_default());
    let alarm = RwSignal::new(view.sends.alarm);
    let camera = RwSignal::new(view.sends.camera);
    let flow = RwSignal::new(view.sends.flow);
    let device_health = RwSignal::new(view.sends.device_health);
    let saving = RwSignal::new(false);
    let failure = RwSignal::new(None::<String>);
    let on_save = Callback::new(move |()| {
        // `""` keeps the stored token, `null` clears it.
        let token = if remove_token.get_untracked() {
            Value::Null
        } else {
            json!(token.get_untracked())
        };
        let ntfy = json!({
            "url": url.get_untracked(),
            "topic": topic.get_untracked(),
            "token": token,
            "hub_url": hub_url.get_untracked(),
            "sends": NtfySends {
                alarm: alarm.get_untracked(),
                camera: camera.get_untracked(),
                flow: flow.get_untracked(),
                device_health: device_health.get_untracked(),
            },
        });
        let body = with_fields(base.clone(), &[("ntfy", ntfy)]);
        save("push", body, &applying_target, saving, failure);
    });
    let placeholder = Signal::derive(move || token_saved.then(|| t(SetupText::SecretSaved)));
    view! {
        <div class="svc__form svc__ntfy">
            <h3 class="override__label">{move || t(SetupText::NtfyTitle)}</h3>
            <p class="settings__hint">{move || t(SetupText::NtfyHelp)}</p>
            <div class="loc__grid">
                <TextField id="ntfy-url" label=SetupText::NtfyUrl value=url wide=true />
                <TextField id="ntfy-topic" label=SetupText::NtfyTopic value=topic />
                <TextField
                    id="ntfy-token"
                    label=SetupText::NtfyToken
                    value=token
                    password=true
                    placeholder=placeholder
                />
                <TextField id="ntfy-hub" label=SetupText::NtfyHubUrl value=hub_url wide=true />
            </div>
            {token_saved.then(|| view! { <Switch label=SetupText::NtfyRemoveToken on=remove_token /> })}
            <p class="settings__hint">{move || t(SetupText::NtfyHubHint)}</p>
            <p class="override__label">{move || t(SetupText::NtfySends)}</p>
            <Switch label=SetupText::NtfyAlarm on=alarm />
            <Switch label=SetupText::NtfyCamera on=camera />
            <Switch label=SetupText::NtfyFlow on=flow />
            <Switch label=SetupText::NtfyHealth on=device_health />
            <SaveRow saving=saving failure=failure blocked=false on_save=on_save />
        </div>
    }
}
