use super::{Draft, label_of};
use crate::house::House;
use crate::i18n::{AlarmText, alarm_text, use_lang};
use leptos::prelude::*;
use nidoo_alarm::doc::{AlarmSettings, MqttSiren, Siren};

/// The name of a chosen entity: its title, and the device it belongs to on a second line.
#[component]
pub(super) fn EntityName(house: House, id: String) -> impl IntoView {
    let lang = use_lang();
    let device = {
        let id = id.clone();
        move || {
            house
                .entities
                .with(|m| m.get(&id).and_then(|e| e.device_name.clone()))
        }
    };
    view! {
        <span class="alarm-row__name">
            {move || label_of(house, lang(), &id)}
            {move || {
                device().map(|d| view! { <span class="alarm-row__device">{d}</span> })
            }}
        </span>
    }
}

/// An on/off switch row.
#[component]
pub(crate) fn SwitchRow(
    #[prop(into)] label: Signal<String>,
    #[prop(into)] on: Signal<bool>,
    on_toggle: Callback<bool>,
    /// While true the switch ignores clicks.
    #[prop(into, optional)]
    busy: Signal<bool>,
) -> impl IntoView {
    view! {
        <label class="override__flag">
            <span class="override__label">{move || label.get()}</span>
            <button
                type="button"
                role="switch"
                class="switch"
                class:switch--on=move || on.get()
                aria-checked=move || on.get().to_string()
                disabled=move || busy.get()
                on:click=move |_| on_toggle.run(!on.get_untracked())
            >
                <span class="switch__knob"></span>
            </button>
        </label>
    }
}

/// A whole-number field that commits when it loses focus.
#[component]
pub(super) fn NumField(
    draft: Draft,
    label: AlarmText,
    get: fn(&AlarmSettings) -> u32,
    set: fn(&mut AlarmSettings, u32),
) -> impl IntoView {
    let lang = use_lang();
    view! {
        <label class="climate-field">
            <span class="climate-field__label">{move || alarm_text(lang(), label)}</span>
            <input
                class="field"
                type="number"
                inputmode="numeric"
                min="0"
                prop:value=move || draft.with(|d| get(d).to_string())
                on:change=move |ev| {
                    if let Ok(v) = event_target_value(&ev).trim().parse::<u32>() {
                        draft.update(|d| set(d, v));
                    }
                }
            />
        </label>
    }
}

/// A text field of an MQTT siren, on siren `i`.
#[component]
pub(super) fn MqttField(
    draft: Draft,
    i: usize,
    label: AlarmText,
    get: fn(&MqttSiren) -> String,
    set: fn(&mut MqttSiren, String),
) -> impl IntoView {
    let lang = use_lang();
    view! {
        <label class="climate-field">
            <span class="climate-field__label">{move || alarm_text(lang(), label)}</span>
            <input
                class="field"
                type="text"
                autocomplete="off"
                spellcheck="false"
                prop:value=move || {
                    draft
                        .with(|d| match d.sirens.get(i) {
                            Some(Siren::Mqtt { mqtt }) => get(mqtt),
                            _ => String::new(),
                        })
                }
                on:input=move |ev| {
                    let v = event_target_value(&ev);
                    draft
                        .update(|d| {
                            if let Some(Siren::Mqtt { mqtt }) = d.sirens.get_mut(i) {
                                set(mqtt, v);
                            }
                        });
                }
            />
        </label>
    }
}
