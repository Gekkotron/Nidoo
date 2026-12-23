use super::fields::EntityName;
use super::{ACTIONS, Draft, action_from_key, action_text, next_signal};
use crate::components::state::EmptyState;
use crate::entity_picker::EntityAddButton;
use crate::entity_picker::needs::{is_remote, keep};
use crate::house::House;
use crate::i18n::{AlarmText, alarm_text, use_lang};
use leptos::prelude::*;
use nidoo_alarm::doc::{Remote, RemoteAction, default_signals};

#[component]
pub(super) fn RemotesSection(draft: Draft, house: House) -> impl IntoView {
    let lang = use_lang();
    let t = move |k: AlarmText| alarm_text(lang(), k);
    let taken = Signal::derive(move || {
        draft.with(|d| {
            d.remotes
                .iter()
                .map(|r| r.entity.clone())
                .collect::<Vec<_>>()
        })
    });
    let any_remote = Memo::new(move |_| house.entities.with(|m| m.values().any(is_remote)));
    let count = Memo::new(move |_| draft.with(|d| d.remotes.len()));
    let announced = move |id: &str| -> Vec<String> {
        house.entities.with(|m| {
            m.get(id)
                .and_then(|e| e.capabilities.generic.as_ref())
                .map(|g| g.signals.clone())
                .unwrap_or_default()
        })
    };
    view! {
        <section class="sheet__panel alarm-section">
            <h2 class="sheet__heading">{move || t(AlarmText::RemotesTitle)}</h2>
            <Show when=move || !any_remote.get()>
                <EmptyState title=move || t(AlarmText::RemotesEmpty) />
            </Show>
            <ul class="alarm-rows">
                {move || {
                    (0..count.get())
                        .map(|i| {
                            let entity = draft.with_untracked(|d| d.remotes[i].entity.clone());
                            let id = entity.clone();
                            let signal_count = Memo::new(move |_| {
                                draft.with(|d| d.remotes.get(i).map_or(0, |r| r.signals.len()))
                            });
                            let rows = move || {
                                (0..signal_count.get())
                                    .map(|j| {
                                        let name = move || {
                                            draft
                                                .with(|d| {
                                                    d.remotes
                                                        .get(i)
                                                        .and_then(|r| r.signals.keys().nth(j).cloned())
                                                        .unwrap_or_default()
                                                })
                                        };
                                        let action = move || {
                                            draft
                                                .with(|d| {
                                                    d.remotes
                                                        .get(i)
                                                        .and_then(|r| r.signals.values().nth(j).copied())
                                                })
                                        };
                                        view! {
                                            <div class="alarm-signal">
                                                <input
                                                    class="field"
                                                    type="text"
                                                    autocomplete="off"
                                                    spellcheck="false"
                                                    aria-label=move || t(AlarmText::Signal)
                                                    prop:value=name
                                                    on:change=move |ev| {
                                                        let new = event_target_value(&ev).trim().to_owned();
                                                        draft
                                                            .update(|d| {
                                                                let Some(r) = d.remotes.get_mut(i) else {
                                                                    return;
                                                                };
                                                                let Some(old) = r.signals.keys().nth(j).cloned() else {
                                                                    return;
                                                                };
                                                                if new.is_empty() || new == old
                                                                    || r.signals.contains_key(&new)
                                                                {
                                                                    return;
                                                                }
                                                                if let Some(a) = r.signals.remove(&old) {
                                                                    r.signals.insert(new, a);
                                                                }
                                                            });
                                                    }
                                                />
                                                <select
                                                    class="field"
                                                    aria-label=name
                                                    on:change=move |ev| {
                                                        let Some(a) = action_from_key(&event_target_value(&ev)) else {
                                                            return;
                                                        };
                                                        draft
                                                            .update(|d| {
                                                                if let Some(r) = d.remotes.get_mut(i)
                                                                    && let Some(key) = r.signals.keys().nth(j).cloned()
                                                                {
                                                                    r.signals.insert(key, a);
                                                                }
                                                            });
                                                    }
                                                >
                                                    {ACTIONS
                                                        .into_iter()
                                                        .map(|(a, key)| {
                                                            view! {
                                                                <option value=key selected=move || action() == Some(a)>
                                                                    {move || t(action_text(a))}
                                                                </option>
                                                            }
                                                        })
                                                        .collect_view()}
                                                </select>
                                                <button
                                                    type="button"
                                                    class="btn btn--compact"
                                                    on:click=move |_| {
                                                        draft
                                                            .update(|d| {
                                                                if let Some(r) = d.remotes.get_mut(i)
                                                                    && let Some(key) = r.signals.keys().nth(j).cloned()
                                                                {
                                                                    r.signals.remove(&key);
                                                                }
                                                            });
                                                    }
                                                >
                                                    {move || t(AlarmText::Remove)}
                                                </button>
                                            </div>
                                        }
                                    })
                                    .collect_view()
                            };
                            view! {
                                <li class="alarm-row">
                                    <div class="alarm-row__head">
                                        <EntityName house=house id=entity />
                                        <button
                                            type="button"
                                            class="btn btn--compact"
                                            on:click=move |_| {
                                                draft
                                                    .update(|d| {
                                                        if i < d.remotes.len() {
                                                            d.remotes.remove(i);
                                                        }
                                                    });
                                            }
                                        >
                                            {move || t(AlarmText::Remove)}
                                        </button>
                                    </div>
                                    <div class="alarm-row__body alarm-row__body--form">
                                        {rows}
                                        <button
                                            type="button"
                                            class="btn btn--compact alarm-row__add"
                                            on:click=move |_| {
                                                let names = announced(&id);
                                                draft
                                                    .update(|d| {
                                                        if let Some(r) = d.remotes.get_mut(i) {
                                                            let name = next_signal(&names, &r.signals);
                                                            r.signals.insert(name, RemoteAction::Away);
                                                        }
                                                    });
                                            }
                                        >
                                            {move || t(AlarmText::AddSignal)}
                                        </button>
                                    </div>
                                </li>
                            }
                        })
                        .collect_view()
                }}
            </ul>
            <EntityAddButton
                label=Signal::derive(move || t(AlarmText::AddRemote).to_owned())
                taken=taken
                on_toggle=Callback::new(move |id: String| {
                    draft
                        .update(|d| {
                            if d.remotes.iter().any(|r| r.entity == id) {
                                d.remotes.retain(|r| r.entity != id);
                            } else {
                                d.remotes.push(Remote { entity: id, signals: default_signals() });
                            }
                        });
                })
                pool=Some(keep(is_remote))
            />
        </section>
    }
}
