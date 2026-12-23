use super::super::catch_up::CatchUpField;
use super::super::value_field::IfValueField;
use super::fields::{BoundField, TextField};
use super::{Form, node_entity, plain, trigger_entity_write, word};
use crate::entity_picker::EntityPickField;
use crate::entity_picker::needs::{is_signal, keep};
use crate::house::House;
use crate::i18n::flows::{FlowText, flow_text, signal_chip_label, use_flow_text};
use crate::i18n::format::parse_decimal;
use crate::i18n::states::{kind_word, on_off};
use crate::i18n::{Lang, use_lang};
use crate::if_value::{ValueInput, ValueOf, value_input_of, value_of_choices};
use crate::screens::flow_schedule::ScheduleField;
use leptos::prelude::*;
use nidoo_core::flow::{
    AlarmModeFilter, HealthReason, NodeKind, OffPeakEdge, Scalar, TimeBetweenParams,
    TriggerAlarmParams, TriggerDeviceHealthParams,
};
use nidoo_core::model::Kind;

/// The option value of a "Value of" entry.
pub(super) fn value_of_key(of: &ValueOf) -> String {
    match of {
        ValueOf::Headline => String::new(),
        ValueOf::Field(name) => format!("field:{name}"),
        ValueOf::Sibling(id) => format!("sibling:{id}"),
    }
}

/// "Value of": which value of the card's entity it reads, its headline value, a field of its
/// state or another entity of the same device. Shown once the entity reports more than one.
#[component]
pub(super) fn ValueOfField(
    entity: Signal<Option<String>>,
    field: Signal<Option<String>>,
    on_pick: Callback<ValueOf>,
) -> impl IntoView {
    let t = use_flow_text();
    let lang = use_lang();
    let house = expect_context::<House>();
    let choices = Memo::new(move |_| {
        let Some(id) = entity.get() else {
            return Vec::new();
        };
        house.entities.with(|m| {
            m.get(&id)
                .map(|e| value_of_choices(lang(), m, e))
                .unwrap_or_default()
        })
    });
    let on_change = move |ev: web_sys::Event| {
        let picked = event_target_value(&ev);
        let of = choices.with_untracked(|list| {
            list.iter()
                .find(|c| value_of_key(&c.of) == picked)
                .map(|c| c.of.clone())
        });
        if let Some(of) = of {
            on_pick.run(of);
        }
    };
    view! {
        <Show when=move || choices.with(|list| list.len() > 1)>
            <label class="node-editor__field">
                <span class="node-editor__label">{move || t(FlowText::ValueOf)}</span>
                <select class="field" aria-label=move || t(FlowText::ValueOf) on:change=on_change>
                    {move || {
                        let current = value_of_key(
                            &field.get().map_or(ValueOf::Headline, ValueOf::Field),
                        );
                        choices
                            .get()
                            .into_iter()
                            .map(|c| {
                                let key = value_of_key(&c.of);
                                let selected = key == current;
                                view! { <option value=key selected=selected>{c.label}</option> }
                            })
                            .collect_view()
                    }}
                </select>
            </label>
        </Show>
    }
}

/// Which kind of value a Manual card carries, as the select offers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ManualKind {
    Nothing,
    On,
    Off,
    Number,
    Text,
}

pub(super) const MANUAL_KINDS: [ManualKind; 5] = [
    ManualKind::Nothing,
    ManualKind::On,
    ManualKind::Off,
    ManualKind::Number,
    ManualKind::Text,
];

impl ManualKind {
    pub(super) fn of(value: Option<&Scalar>) -> Self {
        match value {
            None => Self::Nothing,
            Some(Scalar::Bool(true)) => Self::On,
            Some(Scalar::Bool(false)) => Self::Off,
            Some(Scalar::Number(_)) => Self::Number,
            Some(Scalar::Text(_)) => Self::Text,
        }
    }

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Nothing => "none",
            Self::On => "on",
            Self::Off => "off",
            Self::Number => "number",
            Self::Text => "text",
        }
    }

    pub(super) fn from_key(key: &str) -> Option<Self> {
        MANUAL_KINDS.into_iter().find(|k| k.key() == key)
    }

    fn has_box(self) -> bool {
        matches!(self, Self::Number | Self::Text)
    }

    /// The value for this kind with `raw` typed in the box; a number box that does not read as
    /// a number gives no value, so the draft always matches the kind shown.
    pub(super) fn value(self, raw: &str) -> Option<Option<Scalar>> {
        match self {
            Self::Nothing => Some(None),
            Self::On => Some(Some(Scalar::Bool(true))),
            Self::Off => Some(Some(Scalar::Bool(false))),
            Self::Number => Some(parse_decimal(raw.trim()).map(Scalar::Number)),
            Self::Text => Some(Some(Scalar::Text(raw.to_owned()))),
        }
    }
}

/// The word of a manual value kind in the select.
pub(super) fn manual_kind_label(lang: Lang, kind: ManualKind) -> String {
    match kind {
        ManualKind::Nothing => flow_text(lang, FlowText::ManualNoValue).to_owned(),
        ManualKind::On => on_off(lang, false, true).to_owned(),
        ManualKind::Off => on_off(lang, false, false).to_owned(),
        ManualKind::Number => kind_word(lang, Kind::Number).to_owned(),
        ManualKind::Text => flow_text(lang, FlowText::ManualText).to_owned(),
    }
}

/// The Manual card editor: one optional value, none, on/off, a number or text.
/// The off-peak trigger's sheet: fire when off-peak starts or when it ends.
pub(super) fn off_peak_fields(form: Form, id: String, initial: OffPeakEdge) -> impl IntoView {
    let lang = use_lang();
    let edge = RwSignal::new(initial);
    let choose = move |next: OffPeakEdge| {
        edge.set(next);
        form.update(&id, |n| {
            if let NodeKind::TriggerOffPeak(ref mut p) = n.kind {
                p.edge = next;
            }
        });
    };
    let chip = move |value: OffPeakEdge| {
        let choose = choose.clone();
        view! {
            <button
                type="button"
                class="chip"
                class:chip--selected=move || edge.get() == value
                aria-pressed=move || if edge.get() == value { "true" } else { "false" }
                on:click=move |_| choose(value)
            >
                {move || flow_text(lang(), crate::flow_text::off_peak_edge_text(value))}
            </button>
        }
    };
    view! {
        <div class="node-editor__field" role="group">
            <span class="node-editor__label">{move || flow_text(lang(), FlowText::OffPeakEdge)}</span>
            <div class="chip-row">
                {chip(OffPeakEdge::Start)}
                {chip(OffPeakEdge::End)}
            </div>
        </div>
    }
}

/// The alarm trigger's two mode filters: the mode it fires on and the mode it must leave.
pub(super) fn alarm_fields(form: Form, id: String, p: TriggerAlarmParams) -> impl IntoView {
    let lang = use_lang();
    let field = move |label: FlowText,
                      current: Option<AlarmModeFilter>,
                      write: fn(&mut TriggerAlarmParams, Option<AlarmModeFilter>)| {
        let id = id.clone();
        let on_change = move |ev: web_sys::Event| {
            let chosen = AlarmModeFilter::ALL
                .into_iter()
                .find(|m| m.as_str() == event_target_value(&ev));
            form.update(&id, |n| {
                if let NodeKind::TriggerAlarm(ref mut p) = n.kind {
                    write(p, chosen);
                }
            });
        };
        view! {
            <label class="node-editor__field">
                <span class="node-editor__label">{move || flow_text(lang(), label)}</span>
                <select class="field" on:change=on_change>
                    <option value="" selected=current.is_none()>
                        {move || flow_text(lang(), FlowText::AlarmAnyMode)}
                    </option>
                    {AlarmModeFilter::ALL
                        .into_iter()
                        .map(|mode| {
                            view! {
                                <option value=mode.as_str() selected=current == Some(mode)>
                                    {move || crate::flow_text::alarm_mode_label(lang(), mode)}
                                </option>
                            }
                        })
                        .collect_view()}
                </select>
            </label>
        }
    };
    view! {
        {field(FlowText::AlarmFiresWhen, p.to, |p, v| p.to = v)}
        {field(FlowText::AlarmOnlyAfter, p.from, |p, v| p.from = v)}
    }
}

/// The device health trigger's sheet: which reasons count, and an optional device and room.
pub(super) fn device_health_fields(
    form: Form,
    id: String,
    p: TriggerDeviceHealthParams,
) -> impl IntoView {
    let lang = use_lang();
    let house = expect_context::<House>();
    let reasons = RwSignal::new(p.reasons);
    let write = move |change: &dyn Fn(&mut TriggerDeviceHealthParams)| {
        form.update(&id, |n| {
            if let NodeKind::TriggerDeviceHealth(ref mut p) = n.kind {
                change(p);
            }
        });
    };
    let toggle = {
        let write = write.clone();
        move |reason: HealthReason| {
            let next: Vec<HealthReason> = HealthReason::ALL
                .into_iter()
                .filter(|r| reasons.with_untracked(|list| list.contains(r)) != (*r == reason))
                .collect();
            reasons.set(next.clone());
            write(&|p| p.reasons = next.clone());
        }
    };
    let chips = HealthReason::ALL
        .into_iter()
        .map(|reason| {
            let toggle = toggle.clone();
            let on = move || reasons.with(|list| list.contains(&reason));
            view! {
                <button
                    type="button"
                    class="chip"
                    class:chip--selected=on
                    aria-pressed=move || if on() { "true" } else { "false" }
                    on:click=move |_| toggle(reason)
                >
                    {move || crate::flow_text::health_reason_label(lang(), reason)}
                </button>
            }
        })
        .collect_view();
    let write_device = write.clone();
    let on_device = move |ev: web_sys::Event| {
        let chosen = Some(event_target_value(&ev)).filter(|v| !v.is_empty());
        write_device(&|p| p.device = chosen.clone());
    };
    let on_room = move |ev: web_sys::Event| {
        let chosen = Some(event_target_value(&ev)).filter(|v| !v.is_empty());
        write(&|p| p.area = chosen.clone());
    };
    // A device or room chosen earlier stays listed even once it is gone.
    let device = p.device.unwrap_or_default();
    let devices = {
        let device = device.clone();
        move || {
            let mut list: Vec<(String, String)> = house.devices.with(|d| {
                d.iter()
                    .map(|d| (d.id.clone(), d.friendly_name.clone()))
                    .collect()
            });
            list.sort_by_key(|(_, name)| name.to_lowercase());
            keep_chosen(list, &device)
        }
    };
    let area = p.area.unwrap_or_default();
    let rooms = {
        let area = area.clone();
        move || {
            let list = house.areas.with(|areas| {
                areas
                    .iter()
                    .map(|a| {
                        let name = crate::format::area_name(lang(), &a.id, &a.name);
                        (a.id.clone(), name)
                    })
                    .collect()
            });
            keep_chosen(list, &area)
        }
    };
    let options = |list: Vec<(String, String)>, current: &str| {
        list.into_iter()
            .map(|(value, label)| {
                let selected = value == current;
                view! { <option value=value selected=selected>{label}</option> }
            })
            .collect_view()
    };
    view! {
        <div class="node-editor__field" role="group">
            <span class="node-editor__label">
                {move || flow_text(lang(), FlowText::HealthReasons)}
            </span>
            <div class="chip-row">{chips}</div>
        </div>
        <label class="node-editor__field">
            <span class="node-editor__label">
                {move || flow_text(lang(), FlowText::HealthDevice)}
            </span>
            <select class="field health-device" on:change=on_device>
                <option value="" selected=device.is_empty()>
                    {move || flow_text(lang(), FlowText::HealthAnyDevice)}
                </option>
                {move || options(devices(), &device)}
            </select>
        </label>
        <label class="node-editor__field">
            <span class="node-editor__label">
                {move || flow_text(lang(), FlowText::HealthRoom)}
            </span>
            <select class="field health-room" on:change=on_room>
                <option value="" selected=area.is_empty()>
                    {move || flow_text(lang(), FlowText::HealthAnyRoom)}
                </option>
                {move || options(rooms(), &area)}
            </select>
        </label>
    }
}

/// `list` of `(value, label)`, with `chosen` added under its own id when it is not listed.
fn keep_chosen(mut list: Vec<(String, String)>, chosen: &str) -> Vec<(String, String)> {
    if !chosen.is_empty() && !list.iter().any(|(value, _)| value == chosen) {
        list.push((chosen.to_owned(), chosen.to_owned()));
    }
    list
}

pub(super) fn manual_fields(form: Form, id: String, initial: Option<Scalar>) -> impl IntoView {
    let lang = use_lang();
    let kind = RwSignal::new(ManualKind::of(initial.as_ref()));
    let raw = RwSignal::new(match &initial {
        Some(Scalar::Number(n)) => n.to_string(),
        Some(Scalar::Text(s)) => s.clone(),
        _ => String::new(),
    });
    let write = move |value: Option<Scalar>| {
        form.update(&id, |n| {
            if let NodeKind::TriggerManual(ref mut m) = n.kind {
                m.value = value;
            }
        });
    };
    let on_kind = {
        let write = write.clone();
        move |ev: web_sys::Event| {
            let Some(next) = ManualKind::from_key(&event_target_value(&ev)) else {
                return;
            };
            kind.set(next);
            if !next.has_box() {
                raw.set(String::new());
            }
            if let Some(v) = next.value(&raw.get_untracked()) {
                write(v);
            }
        }
    };
    let on_raw = move |ev: web_sys::Event| {
        let text = event_target_value(&ev);
        raw.set(text.clone());
        if let Some(v) = kind.get_untracked().value(&text) {
            write(v);
        }
    };
    let on_text = on_raw.clone();
    view! {
        <label class="node-editor__field">
            <span class="node-editor__label">{move || flow_text(lang(), FlowText::ManualValue)}</span>
            <select class="field" on:change=on_kind>
                {MANUAL_KINDS
                    .into_iter()
                    .map(|k| {
                        view! {
                            <option value=k.key() selected=k == kind.get_untracked()>
                                {move || manual_kind_label(lang(), k)}
                            </option>
                        }
                    })
                    .collect_view()}
            </select>
        </label>
        <Show when=move || kind.get() == ManualKind::Number>
            <input
                type="number"
                class="field"
                step="any"
                // Not reactive: mid-typing ("-", "2.") a number box reports "" and would be wiped.
                prop:value=raw.get_untracked()
                on:input=on_raw.clone()
            />
        </Show>
        <Show when=move || kind.get() == ManualKind::Text>
            <input
                type="text"
                class="field"
                spellcheck="false"
                autocomplete="off"
                prop:value=move || raw.get()
                on:input=on_text.clone()
            />
        </Show>
    }
}

/// The `time.between` editor: two `HH:MM` fields.
pub(super) fn time_fields(form: Form, id: String, p: TimeBetweenParams) -> impl IntoView {
    let field = |label: FlowText, initial: String, to: bool| {
        let id = id.clone();
        let on_input = move |ev: web_sys::Event| {
            let text = event_target_value(&ev);
            if text.is_empty() {
                return;
            }
            form.update(&id, |n| {
                if let NodeKind::TimeBetween(ref mut t) = n.kind {
                    if to {
                        t.to = text;
                    } else {
                        t.from = text;
                    }
                }
            });
        };
        view! {
            <label class="node-editor__field">
                <span class="node-editor__label">{word(label)}</span>
                <input type="time" class="field" prop:value=initial on:input=on_input />
            </label>
        }
    };
    view! {
        {field(FlowText::TimeFrom, p.from, false)}
        {field(FlowText::TimeTo, p.to, true)}
    }
}

pub(super) fn trigger_state_fields(form: Form, id: String) -> impl IntoView {
    let lang = use_lang();
    let entity_value = node_entity(form, id.clone(), |k| match k {
        NodeKind::TriggerState(t) => Some(t.entity.clone()),
        _ => None,
    });
    let entity_write = trigger_entity_write(form, id.clone());
    let field_value = Signal::derive({
        let id = id.clone();
        move || {
            form.editor
                .draft
                .with(|f| match f.node(&id).map(|n| &n.kind) {
                    Some(NodeKind::TriggerState(t)) => t.field.clone(),
                    _ => None,
                })
        }
    });
    let pick_id = id.clone();
    let pick = Callback::new(move |of: ValueOf| {
        form.update(&pick_id, |n| {
            if let NodeKind::TriggerState(ref mut t) = n.kind {
                match of {
                    ValueOf::Headline => t.field = None,
                    ValueOf::Field(name) => t.field = Some(name),
                    ValueOf::Sibling(id) => {
                        t.entity = id;
                        t.field = None;
                    }
                }
                t.to = None;
                t.from = None;
                t.above = None;
                t.below = None;
            }
        });
    });
    let to_id = id.clone();
    let to_write = Callback::new(move |value: Option<serde_json::Value>| {
        form.update(&to_id, |n| {
            if let NodeKind::TriggerState(ref mut t) = n.kind {
                if value.is_some() {
                    t.above = None;
                    t.below = None;
                }
                t.to = value;
            }
        });
    });
    let from_id = id.clone();
    let from_write = Callback::new(move |value: Option<serde_json::Value>| {
        form.update(&from_id, |n| {
            if let NodeKind::TriggerState(ref mut t) = n.kind {
                if value.is_some() {
                    t.above = None;
                    t.below = None;
                }
                t.from = value;
            }
        });
    });
    // The filters re-mount when what the card reads changes, showing the cleared values.
    let reads = Memo::new(move |_| (entity_value.get(), field_value.get()));
    let house = expect_context::<House>();
    let entity_view = Signal::derive(move || {
        let id = entity_value.get()?;
        house.entities.with(|m| m.get(&id).cloned())
    });
    let draft = form.editor.draft;
    let bounds_id = id.clone();
    let bounds_set = Signal::derive(move || {
        draft.with(|f| match f.node(&bounds_id).map(|n| &n.kind) {
            Some(NodeKind::TriggerState(t)) => t.above.is_some() || t.below.is_some(),
            _ => false,
        })
    });
    let numeric = Memo::new(move |_| {
        let field = field_value.get();
        entity_view.with(|e| {
            matches!(
                value_input_of(lang(), e.as_ref(), field.as_deref()),
                ValueInput::Number { .. }
            )
        })
    });
    let above_id = id.clone();
    let above_write = Callback::new(move |value: Option<f64>| {
        form.update(&above_id, |n| {
            if let NodeKind::TriggerState(ref mut t) = n.kind {
                if value.is_some() {
                    t.to = None;
                    t.from = None;
                }
                t.above = value;
            }
        });
    });
    let below_id = id.clone();
    let below_write = Callback::new(move |value: Option<f64>| {
        form.update(&below_id, |n| {
            if let NodeKind::TriggerState(ref mut t) = n.kind {
                if value.is_some() {
                    t.to = None;
                    t.from = None;
                }
                t.below = value;
            }
        });
    });
    let above_value = Signal::derive({
        let id = id.clone();
        move || {
            draft.with(|f| match f.node(&id).map(|n| &n.kind) {
                Some(NodeKind::TriggerState(t)) => t.above,
                _ => None,
            })
        }
    });
    let below_value = Signal::derive({
        let id = id.clone();
        move || {
            draft.with(|f| match f.node(&id).map(|n| &n.kind) {
                Some(NodeKind::TriggerState(t)) => t.below,
                _ => None,
            })
        }
    });
    let hold_initial = draft.with_untracked(|f| match f.node(&id).map(|n| &n.kind) {
        Some(NodeKind::TriggerState(t)) => t.for_.clone().unwrap_or_default(),
        _ => String::new(),
    });
    let hold_id = id.clone();
    let hold_write = Callback::new(move |value: Option<String>| {
        form.update(&hold_id, |n| {
            if let NodeKind::TriggerState(ref mut t) = n.kind {
                t.for_ = value;
            }
        });
    });
    let bounds = move || {
        reads.track();
        numeric.get().then(|| {
            view! {
                <BoundField label=FlowText::CrossAbove value=above_value write=above_write />
                <BoundField label=FlowText::CrossBelow value=below_value write=below_write />
            }
        })
    };
    let filters_id = id;
    let to_value = Signal::derive({
        let id = filters_id.clone();
        move || {
            draft.with(|f| match f.node(&id).map(|n| &n.kind) {
                Some(NodeKind::TriggerState(t)) => t.to.clone(),
                _ => None,
            })
        }
    });
    let from_value = Signal::derive(move || {
        draft.with(|f| match f.node(&filters_id).map(|n| &n.kind) {
            Some(NodeKind::TriggerState(t)) => t.from.clone(),
            _ => None,
        })
    });
    let filters = move || {
        reads.track();
        if bounds_set.get() {
            return ().into_any();
        }
        view! {
            <IfValueField
                value=to_value
                entity=entity_view
                field=field_value
                write=Callback::new(move |v| to_write.run(Some(v)))
                label=FlowText::FiresWhen
                any=FlowText::AnyChange
                clear=Callback::new(move |()| to_write.run(None))
            />
            <IfValueField
                value=from_value
                entity=entity_view
                field=field_value
                write=Callback::new(move |v| from_write.run(Some(v)))
                label=FlowText::OnlyAfter
                any=FlowText::AnyValue
                clear=Callback::new(move |()| from_write.run(None))
            />
        }
        .into_any()
    };
    view! {
        <EntityPickField
            label=word(FlowText::Entity)
            value=entity_value
            on_change=entity_write
            compact=true
            class=Some("node-editor__field".to_owned())
        />
        <ValueOfField entity=entity_value field=field_value on_pick=pick />
        {bounds}
        {filters}
        <TextField
            label=word(FlowText::HoldFor)
            initial=hold_initial
            placeholder=plain("30s, 5m")
            optional=true
            write=hold_write
        />
    }
    .into_any()
}

pub(super) fn trigger_silent_fields(
    form: Form,
    id: String,
    p: nidoo_core::flow::TriggerSilentParams,
) -> impl IntoView {
    let entity_value = node_entity(form, id.clone(), |k| match k {
        NodeKind::TriggerSilent(t) => Some(t.entity.clone()),
        _ => None,
    });
    let entity_id = id.clone();
    let entity_write = Callback::new(move |value: Option<String>| {
        form.update(&entity_id, |n| {
            if let NodeKind::TriggerSilent(ref mut t) = n.kind {
                t.entity = value.unwrap_or_default();
            }
        });
    });
    let for_write = Callback::new(move |value: Option<String>| {
        form.update(&id, |n| {
            if let NodeKind::TriggerSilent(ref mut t) = n.kind {
                t.for_ = value.unwrap_or_default();
            }
        });
    });
    view! {
        <EntityPickField
            label=word(FlowText::Entity)
            value=entity_value
            on_change=entity_write
            pool=Some(keep(|e| !is_signal(e)))
            compact=true
            class=Some("node-editor__field".to_owned())
        />
        <TextField
            label=word(FlowText::NodeSilent)
            initial=p.for_
            placeholder=plain("50m, 1h30m")
            optional=false
            write=for_write
        />
    }
    .into_any()
}

pub(super) fn trigger_signal_fields(form: Form, id: String) -> impl IntoView {
    let t = use_flow_text();
    let entity_value = node_entity(form, id.clone(), |k| match k {
        NodeKind::TriggerSignal(t) => Some(t.entity.clone()),
        _ => None,
    });
    let entity_write = trigger_entity_write(form, id.clone());
    let house = expect_context::<House>();
    let signals_of = move |entity: &str| -> Vec<String> {
        house.entities.with(|m| {
            m.get(entity)
                .and_then(|e| e.capabilities.generic.as_ref())
                .map(|g| g.signals.clone())
                .unwrap_or_default()
        })
    };
    let draft = form.editor.draft;
    let node_id = id.clone();
    let current = move || {
        draft.with(|f| match f.node(&node_id).map(|n| &n.kind) {
            Some(NodeKind::TriggerSignal(t)) => (t.entity.clone(), t.signal.clone()),
            _ => (String::new(), None),
        })
    };
    let chip_id = id;
    let lang = use_lang();
    let chips = move || {
        let (entity, selected) = current();
        let options: Vec<Option<String>> = std::iter::once(None)
            .chain(signals_of(&entity).into_iter().map(Some))
            .collect();
        options
            .into_iter()
            .map(|option| {
                let is_selected = selected == option;
                let label = option.clone();
                let chip_id = chip_id.clone();
                view! {
                    <button
                        type="button"
                        class="chip"
                        class:chip--selected=is_selected
                        aria-pressed=is_selected.to_string()
                        on:click=move |_| {
                            form.arm();
                            let option = option.clone();
                            form.update(&chip_id, |n| {
                                if let NodeKind::TriggerSignal(ref mut t) = n.kind {
                                    t.signal = option;
                                }
                            });
                        }
                    >
                        {move || {
                            label
                                .as_deref()
                                .map(|s| signal_chip_label(lang(), s))
                                .unwrap_or_else(|| t(FlowText::AnySignal).to_owned())
                        }}
                    </button>
                }
            })
            .collect_view()
    };
    view! {
        <EntityPickField
            label=word(FlowText::Entity)
            value=entity_value
            on_change=entity_write
            compact=true
            class=Some("node-editor__field".to_owned())
        />
        <div
            class="override__field"
            role="group"
            aria-label=move || t(FlowText::NodeSignal)
        >
            <span class="override__label">{move || t(FlowText::NodeSignal)}</span>
            <div class="override__chips signal-chips">{chips}</div>
        </div>
    }
    .into_any()
}

pub(super) fn schedule_fields(
    form: Form,
    id: String,
    p: nidoo_core::flow::TriggerScheduleParams,
) -> impl IntoView {
    let catch_up_id = id.clone();
    let write = Callback::new(move |cron: String| {
        form.update(&id, |n| {
            if let NodeKind::TriggerSchedule(ref mut s) = n.kind {
                s.cron = cron;
            }
        });
    });
    let catch_up = Callback::new(move |value: Option<u32>| {
        form.update(&catch_up_id, |n| {
            if let NodeKind::TriggerSchedule(ref mut s) = n.kind {
                s.catch_up_minutes = value;
            }
        });
    });
    view! {
        <ScheduleField initial=p.cron write=write />
        <CatchUpField initial=p.catch_up_minutes write=catch_up />
    }
    .into_any()
}
