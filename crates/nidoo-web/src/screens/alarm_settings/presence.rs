use super::fields::{NumField, SwitchRow};
use super::{Draft, label_of};
use crate::components::glyph::Glyph;
use crate::entity_picker::EntityAddButton;
use crate::entity_picker::needs::{is_tracker, keep};
use crate::house::House;
use crate::i18n::{AlarmText, alarm_text, use_lang};
use crate::icons;
use leptos::prelude::*;

#[component]
pub(super) fn PresenceSection(draft: Draft, house: House) -> impl IntoView {
    let lang = use_lang();
    let t = move |k: AlarmText| alarm_text(lang(), k);
    let taken = Signal::derive(move || draft.with(|d| d.presence.trackers.clone()));
    view! {
        <section class="sheet__panel alarm-section">
            <h2 class="sheet__heading">{move || t(AlarmText::PresenceTitle)}</h2>
            <div class="climate-field">
                <span class="climate-field__label">{move || t(AlarmText::Trackers)}</span>
                <div class="chips climate-chips">
                    {move || {
                        draft
                            .with(|d| d.presence.trackers.clone())
                            .into_iter()
                            .map(|id| {
                                let text = label_of(house, lang(), &id);
                                view! {
                                    <button
                                        type="button"
                                        class="chip"
                                        title=move || t(AlarmText::Remove)
                                        on:click=move |_| {
                                            draft.update(|d| d.presence.trackers.retain(|i| i != &id));
                                        }
                                    >
                                        {text}
                                        " "
                                        <Glyph svg=icons::X_MARK />
                                    </button>
                                }
                            })
                            .collect_view()
                    }}
                </div>
                <EntityAddButton
                    label=Signal::derive(move || t(AlarmText::Trackers).to_owned())
                    taken=taken
                    on_toggle=Callback::new(move |id: String| {
                        draft
                            .update(|d| {
                                if d.presence.trackers.contains(&id) {
                                    d.presence.trackers.retain(|i| i != &id);
                                } else {
                                    d.presence.trackers.push(id);
                                }
                            });
                    })
                    pool=Some(keep(is_tracker))
                />
            </div>
            <SwitchRow
                label=Signal::derive(move || t(AlarmText::PresenceArm).to_owned())
                on=Signal::derive(move || draft.with(|d| d.presence.arm))
                on_toggle=Callback::new(move |v| draft.update(|d| d.presence.arm = v))
            />
            <SwitchRow
                label=Signal::derive(move || t(AlarmText::PresenceDisarm).to_owned())
                on=Signal::derive(move || draft.with(|d| d.presence.disarm))
                on_toggle=Callback::new(move |v| draft.update(|d| d.presence.disarm = v))
            />
            <NumField
                draft=draft
                label=AlarmText::ArmAfter
                get=|d| d.presence.arm_after_s
                set=|d, v| d.presence.arm_after_s = v
            />
        </section>
    }
}

#[component]
pub(super) fn TimingSection(draft: Draft) -> impl IntoView {
    let lang = use_lang();
    view! {
        <section class="sheet__panel alarm-section">
            <h2 class="sheet__heading">{move || alarm_text(lang(), AlarmText::TimingTitle)}</h2>
            <div class="alarm-timing">
                <NumField
                    draft=draft
                    label=AlarmText::EntryDelay
                    get=|d| d.entry_delay_s
                    set=|d, v| d.entry_delay_s = v
                />
                <NumField
                    draft=draft
                    label=AlarmText::ExitDelay
                    get=|d| d.exit_delay_s
                    set=|d, v| d.exit_delay_s = v
                />
                <NumField
                    draft=draft
                    label=AlarmText::SirenDuration
                    get=|d| d.siren_s
                    set=|d, v| d.siren_s = v
                />
                <NumField
                    draft=draft
                    label=AlarmText::MotionCount
                    get=|d| u32::from(d.motion.count)
                    set=|d, v| d.motion.count = u8::try_from(v).unwrap_or(u8::MAX)
                />
                <NumField
                    draft=draft
                    label=AlarmText::MotionWindow
                    get=|d| d.motion.window_s
                    set=|d, v| d.motion.window_s = v
                />
            </div>
        </section>
    }
}
