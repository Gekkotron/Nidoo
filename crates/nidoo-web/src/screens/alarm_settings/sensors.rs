use super::fields::EntityName;
use super::{Draft, is_alarm_sensor, mode_text, sensor_kind_of};
use crate::components::state::EmptyState;
use crate::entity_picker::EntityAddButton;
use crate::entity_picker::needs::keep;
use crate::house::House;
use crate::i18n::{AlarmText, alarm_text, delayed_with, use_lang};
use leptos::prelude::*;
use nidoo_alarm::doc::{ArmMode, Entry, SensorKind, default_sensor};

#[component]
pub(super) fn SensorsSection(draft: Draft, house: House) -> impl IntoView {
    let lang = use_lang();
    let t = move |k: AlarmText| alarm_text(lang(), k);
    let taken = Signal::derive(move || {
        draft.with(|d| {
            d.sensors
                .iter()
                .map(|r| r.entity.clone())
                .collect::<Vec<_>>()
        })
    });
    let count = Memo::new(move |_| draft.with(|d| d.sensors.len()));
    let toggle = Callback::new(move |id: String| {
        if draft.with_untracked(|d| d.sensors.iter().any(|r| r.entity == id)) {
            draft.update(|d| d.sensors.retain(|r| r.entity != id));
            return;
        }
        let kind = house.entities.with_untracked(|m| {
            m.get(&id)
                .and_then(|e| sensor_kind_of(e.device_class.as_deref()))
        });
        if let Some(kind) = kind {
            draft.update(|d| d.sensors.push(default_sensor(&id, kind)));
        }
    });
    view! {
        <section class="sheet__panel alarm-section">
            <h2 class="sheet__heading">{move || t(AlarmText::SensorsTitle)}</h2>
            <p class="settings__hint">{move || t(AlarmText::SensorsHint)}</p>
            <Show when=move || count.get() == 0>
                <EmptyState title=move || t(AlarmText::SensorsEmpty) />
            </Show>
            <ul class="alarm-rows">
                {move || {
                    (0..count.get())
                        .map(|i| {
                            let rule = draft.with_untracked(|d| d.sensors[i].clone());
                            let name = view! { <EntityName house=house id=rule.entity.clone() /> };
                            let kind_word = match rule.kind {
                                SensorKind::Opening => AlarmText::Opening,
                                SensorKind::Motion => AlarmText::Motion,
                            };
                            let modes = [ArmMode::Away, ArmMode::Home, ArmMode::Night]
                                .into_iter()
                                .map(|m| {
                                    let checked = move || {
                                        draft
                                            .with(|d| {
                                                d.sensors.get(i).is_some_and(|r| r.modes.contains(&m))
                                            })
                                    };
                                    view! {
                                        <label class="alarm-check">
                                            <input
                                                type="checkbox"
                                                prop:checked=checked
                                                on:change=move |ev| {
                                                    let on = event_target_checked(&ev);
                                                    draft
                                                        .update(|d| {
                                                            if let Some(r) = d.sensors.get_mut(i) {
                                                                if on {
                                                                    r.modes.insert(m);
                                                                } else {
                                                                    r.modes.remove(&m);
                                                                }
                                                            }
                                                        });
                                                }
                                            />
                                            <span>{move || t(mode_text(m))}</span>
                                        </label>
                                    }
                                })
                                .collect_view();
                            let entry = (rule.kind == SensorKind::Opening)
                                .then(|| {
                                    let option = move |value: Entry, word: AlarmText| {
                                        let on = move || {
                                            draft
                                                .with(|d| d.sensors.get(i).is_some_and(|r| r.entry == value))
                                        };
                                        view! {
                                            <button
                                                type="button"
                                                class="chip segmented__option"
                                                class:chip--selected=on
                                                aria-pressed=move || on().to_string()
                                                title=move || {
                                                    (value == Entry::Delayed)
                                                        .then(|| t(AlarmText::DelayedHint))
                                                }
                                                on:click=move |_| {
                                                    draft
                                                        .update(|d| {
                                                            if let Some(r) = d.sensors.get_mut(i) {
                                                                r.entry = value;
                                                            }
                                                        });
                                                }
                                            >
                                                {move || match value {
                                                    Entry::Delayed => {
                                                        delayed_with(
                                                            lang(),
                                                            draft.with(|d| d.entry_delay_s),
                                                        )
                                                    }
                                                    _ => t(word).to_owned(),
                                                }}
                                            </button>
                                        }
                                    };
                                    view! {
                                        <div class="segmented">
                                            {option(Entry::Instant, AlarmText::Instant)}
                                            {option(Entry::Delayed, AlarmText::Delayed)}
                                        </div>
                                    }
                                });
                            view! {
                                <li class="alarm-row">
                                    <div class="alarm-row__head">
                                        {name}
                                        <span class="alarm-row__kind">{move || t(kind_word)}</span>
                                        <button
                                            type="button"
                                            class="btn btn--compact"
                                            on:click=move |_| {
                                                draft
                                                    .update(|d| {
                                                        if i < d.sensors.len() {
                                                            d.sensors.remove(i);
                                                        }
                                                    });
                                            }
                                        >
                                            {move || t(AlarmText::Remove)}
                                        </button>
                                    </div>
                                    <div class="alarm-row__body">
                                        <div class="alarm-row__modes">{modes}</div>
                                        {entry}
                                    </div>
                                </li>
                            }
                        })
                        .collect_view()
                }}
            </ul>
            <EntityAddButton
                label=Signal::derive(move || t(AlarmText::AddSensor).to_owned())
                taken=taken
                on_toggle=toggle
                pool=Some(keep(is_alarm_sensor))
            />
        </section>
    }
}
