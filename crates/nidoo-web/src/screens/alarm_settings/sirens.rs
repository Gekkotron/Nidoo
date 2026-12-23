use super::fields::{EntityName, MqttField};
use super::{Draft, siren_has_chirp};
use crate::components::state::EmptyState;
use crate::components::toast::Toasts;
use crate::entity_picker::EntityAddButton;
use crate::entity_picker::needs::{is_siren, keep};
use crate::house::House;
use crate::i18n::{AlarmText, alarm_text, use_lang};
use leptos::prelude::*;
use leptos::task::spawn_local;
use nidoo_alarm::doc::{MqttSiren, Siren};

use crate::api::alarm as api;
#[component]
pub(super) fn SirensSection(
    draft: Draft,
    house: House,
    saved: Signal<Vec<Siren>>,
) -> impl IntoView {
    let lang = use_lang();
    let t = move |k: AlarmText| alarm_text(lang(), k);
    let taken = Signal::derive(move || {
        draft.with(|d| {
            d.sirens
                .iter()
                .filter_map(|s| match s {
                    Siren::Entity { entity, .. } => Some(entity.clone()),
                    Siren::Mqtt { .. } => None,
                })
                .collect::<Vec<_>>()
        })
    });
    let count = Memo::new(move |_| draft.with(|d| d.sirens.len()));
    let unsaved = Memo::new(move |_| draft.with(|d| saved.with(|s| d.sirens != *s)));
    let toasts = use_context::<Toasts>();
    view! {
        <section class="sheet__panel alarm-section">
            <h2 class="sheet__heading">{move || t(AlarmText::SirensTitle)}</h2>
            <p class="settings__hint">{move || t(AlarmText::SirensHint)}</p>
            <Show when=move || count.get() == 0>
                <EmptyState title=move || t(AlarmText::NoSirens) />
            </Show>
            <ul class="alarm-rows">
                {move || {
                    (0..count.get())
                        .map(|i| {
                            let siren = draft.with_untracked(|d| d.sirens[i].clone());
                            let has_chirp = move || {
                                draft.with(|d| d.sirens.get(i).is_some_and(siren_has_chirp))
                            };
                            let test = view! {
                                <button
                                    type="button"
                                    class="btn btn--compact"
                                    prop:disabled=move || unsaved.get() || !has_chirp()
                                    on:click=move |_| {
                                        spawn_local(async move {
                                            let text = match api::test_chirp(i).await {
                                                Ok(()) => t(AlarmText::TestChirpSent).to_owned(),
                                                Err(e) => e.error,
                                            };
                                            if let Some(toasts) = toasts {
                                                toasts.push(text);
                                            }
                                        });
                                    }
                                >
                                    {move || t(AlarmText::TestChirp)}
                                </button>
                            };
                            let remove = view! {
                                <button
                                    type="button"
                                    class="btn btn--compact"
                                    on:click=move |_| {
                                        draft
                                            .update(|d| {
                                                if i < d.sirens.len() {
                                                    d.sirens.remove(i);
                                                }
                                            });
                                    }
                                >
                                    {move || t(AlarmText::Remove)}
                                </button>
                            };
                            match siren {
                                Siren::Entity { entity, .. } => {
                                    view! {
                                        <li class="alarm-row">
                                            <div class="alarm-row__head">
                                                <EntityName house=house id=entity />
                                                {remove}
                                            </div>
                                            <div class="alarm-row__body">
                                                <label class="climate-field">
                                                    <span class="climate-field__label">
                                                        {move || t(AlarmText::ChirpMs)}
                                                    </span>
                                                    <input
                                                        class="field"
                                                        type="number"
                                                        inputmode="numeric"
                                                        min="0"
                                                        prop:value=move || {
                                                            draft
                                                                .with(|d| match d.sirens.get(i) {
                                                                    Some(Siren::Entity { chirp_ms: Some(ms), .. }) => {
                                                                        ms.to_string()
                                                                    }
                                                                    _ => String::new(),
                                                                })
                                                        }
                                                        on:change=move |ev| {
                                                            let text = event_target_value(&ev);
                                                            let text = text.trim();
                                                            let value = if text.is_empty() {
                                                                Some(None)
                                                            } else {
                                                                text.parse::<u32>().ok().map(Some)
                                                            };
                                                            if let Some(value) = value {
                                                                draft
                                                                    .update(|d| {
                                                                        if let Some(Siren::Entity { chirp_ms, .. }) = d
                                                                            .sirens
                                                                            .get_mut(i)
                                                                        {
                                                                            *chirp_ms = value;
                                                                        }
                                                                    });
                                                            }
                                                        }
                                                    />
                                                </label>
                                                {test}
                                            </div>
                                        </li>
                                    }
                                        .into_any()
                                }
                                Siren::Mqtt { .. } => {
                                    view! {
                                        <li class="alarm-row">
                                            <div class="alarm-row__head">
                                                <span class="alarm-row__name">
                                                    {move || t(AlarmText::MqttSiren)}
                                                </span>
                                                {remove}
                                            </div>
                                            <div class="alarm-row__body alarm-row__body--form">
                                                <MqttField
                                                    draft=draft
                                                    i=i
                                                    label=AlarmText::Topic
                                                    get=|m| m.topic.clone()
                                                    set=|m, v| m.topic = v
                                                />
                                                <MqttField
                                                    draft=draft
                                                    i=i
                                                    label=AlarmText::PayloadOn
                                                    get=|m| m.on.clone()
                                                    set=|m, v| m.on = v
                                                />
                                                <MqttField
                                                    draft=draft
                                                    i=i
                                                    label=AlarmText::PayloadOff
                                                    get=|m| m.off.clone()
                                                    set=|m, v| m.off = v
                                                />
                                                <MqttField
                                                    draft=draft
                                                    i=i
                                                    label=AlarmText::PayloadChirp
                                                    get=|m| m.chirp.clone().unwrap_or_default()
                                                    set=|m, v| m.chirp = (!v.is_empty()).then_some(v)
                                                />
                                                {test}
                                            </div>
                                        </li>
                                    }
                                        .into_any()
                                }
                            }
                        })
                        .collect_view()
                }}
            </ul>
            <Show when=move || unsaved.get() && (count.get() > 0)>
                <p class="settings__hint">{move || t(AlarmText::TestChirpUnsaved)}</p>
            </Show>
            <div class="alarm-section__actions">
                <EntityAddButton
                    label=Signal::derive(move || t(AlarmText::AddSiren).to_owned())
                    taken=taken
                    on_toggle=Callback::new(move |id: String| {
                        draft
                            .update(|d| {
                                let at = d
                                    .sirens
                                    .iter()
                                    .position(|s| matches!(s, Siren::Entity { entity, .. } if *entity == id));
                                match at {
                                    Some(at) => {
                                        d.sirens.remove(at);
                                    }
                                    None => d.sirens.push(Siren::Entity { entity: id, chirp_ms: None }),
                                }
                            });
                    })
                    pool=Some(keep(is_siren))
                />
                <button
                    type="button"
                    class="btn btn--compact"
                    on:click=move |_| {
                        draft
                            .update(|d| {
                                d.sirens
                                    .push(Siren::Mqtt {
                                        mqtt: MqttSiren {
                                            topic: String::new(),
                                            on: String::new(),
                                            off: String::new(),
                                            chirp: None,
                                        },
                                    });
                            });
                    }
                >
                    {move || t(AlarmText::AddMqttSiren)}
                </button>
            </div>
        </section>
    }
}
