use super::super::sun::FallbackBadge;
use super::super::value_field::IfValueField;
use super::fields::TextField;
use super::switch::manual_input;
use super::trigger::ValueOfField;
use super::{Form, number_or_zero, result_names, word};
use crate::entity_picker::EntityPickField;
use crate::house::House;
use crate::i18n::flows::{FlowText, flow_text, use_flow_text};
use crate::i18n::format::parse_decimal;
use crate::i18n::{Lang, use_lang};
use crate::if_value::{
    ValueInput, ValueOf, after_entity_change, average_allowed, compared_input,
    upstream_trigger_entity, upstream_trigger_field, upstream_value_input, value_input_of,
};
use leptos::prelude::*;
use nidoo_core::flow::{IfParams, Missing, NodeKind, Op};

pub(super) fn op_str(op: Op) -> &'static str {
    match op {
        Op::Eq => "eq",
        Op::Ne => "ne",
        Op::Gt => "gt",
        Op::Lt => "lt",
        Op::Gte => "gte",
        Op::Lte => "lte",
        Op::IsDark => "is_dark",
        Op::IsOffPeak => "is_off_peak",
    }
}

/// What a comparison reads as in the Compare list: a sign, or words for `is_dark` and
/// `is_off_peak`.
pub(super) fn op_label(lang: Lang, op: &str) -> &'static str {
    match op {
        "eq" => "=",
        "ne" => "≠",
        "gt" => ">",
        "lt" => "<",
        "gte" => "≥",
        "lte" => "≤",
        "is_off_peak" => flow_text(lang, FlowText::OpIsOffPeak),
        _ => flow_text(lang, FlowText::OpIsDark),
    }
}

/// Whether the card shows the value, entity, average and unknown fields for `op`.
pub(super) fn takes_operands(op: Op) -> bool {
    !matches!(op, Op::IsDark | Op::IsOffPeak)
}

pub(super) fn op_from(s: &str) -> Option<Op> {
    match s {
        "eq" => Some(Op::Eq),
        "ne" => Some(Op::Ne),
        "gt" => Some(Op::Gt),
        "lt" => Some(Op::Lt),
        "gte" => Some(Op::Gte),
        "lte" => Some(Op::Lte),
        "is_dark" => Some(Op::IsDark),
        "is_off_peak" => Some(Op::IsOffPeak),
        _ => None,
    }
}

/// What an `if` held before it switched to `is_dark` (and the `is_dark` shift before it switched
/// away), put back when it switches again so the fields on screen and the draft agree.
#[derive(Default)]
pub(super) struct IfStash {
    value: Option<serde_json::Value>,
    entity: Option<String>,
    missing: Option<Missing>,
    average: Option<String>,
    offset_minutes: Option<i32>,
}

/// Changes an `if`'s op. `is_dark` reads the sun and `is_off_peak` the tariff, so the
/// validator rejects any operand: they are set aside on the way in and restored on the way out.
/// The `is_dark` shift is set aside the same way when leaving `is_dark`.
pub(super) fn switch_op(i: &mut IfParams, op: Op, stash: &mut IfStash) {
    let bare = |op: Op| matches!(op, Op::IsDark | Op::IsOffPeak);
    if bare(op) && !bare(i.op) {
        stash.value = i.value.take();
        stash.entity = i.entity.take();
        stash.missing = i.missing.take();
        stash.average = i.average.take();
    } else if !bare(op) && bare(i.op) {
        i.value = stash.value.take();
        i.entity = stash.entity.take();
        i.missing = stash.missing.take();
        i.average = stash.average.take();
    }
    if i.op == Op::IsDark && op != Op::IsDark {
        stash.offset_minutes = i.offset_minutes.take();
    } else if op == Op::IsDark && i.op != Op::IsDark {
        i.offset_minutes = stash.offset_minutes.take();
    }
    i.op = op;
}

/// The select value of an `if`'s missing-value choice; absent reads as `fail`.
pub(super) fn missing_str(missing: Option<Missing>) -> &'static str {
    match missing {
        None | Some(Missing::Fail) => "fail",
        Some(Missing::True) => "true",
        Some(Missing::False) => "false",
    }
}

/// The choice behind a select value; `fail` is the default so it is stored as absent.
pub(super) fn missing_from(value: &str) -> Option<Missing> {
    match value {
        "true" => Some(Missing::True),
        "false" => Some(Missing::False),
        _ => None,
    }
}

pub(super) fn if_fields(form: Form, id: String, p: IfParams) -> impl IntoView {
    let t = use_flow_text();
    let lang = use_lang();
    let op_id = id.clone();
    let current_op = p.op;
    let op_signal = RwSignal::new(current_op);
    let stash = StoredValue::new(IfStash::default());
    let on_op = move |ev: web_sys::Event| {
        if let Some(op) = op_from(&event_target_value(&ev)) {
            op_signal.set(op);
            form.update(&op_id, |n| {
                if let NodeKind::If(ref mut i) = n.kind {
                    stash.update_value(|s| switch_op(i, op, s));
                }
            });
        }
    };
    let not_dark = move || takes_operands(op_signal.get());
    let value_id = id.clone();
    let value_write = Callback::new(move |value: Option<serde_json::Value>| {
        if let Some(v) = value {
            form.update(&value_id, |n| {
                if let NodeKind::If(ref mut i) = n.kind {
                    i.value = Some(v);
                }
            });
        }
    });
    let missing_id = id.clone();
    let on_missing = Callback::new(move |ev: web_sys::Event| {
        let missing = missing_from(&event_target_value(&ev));
        form.update(&missing_id, |n| {
            if let NodeKind::If(ref mut i) = n.kind {
                i.missing = missing;
            }
        });
    });
    let live_id = id.clone();
    // The fields re-mount when leaving `is_dark`: they read the draft as it is then.
    let live = Callback::new(move |()| {
        form.editor
            .draft
            .with_untracked(|f| match f.node(&live_id).map(|n| &n.kind) {
                Some(NodeKind::If(i)) => Some(i.clone()),
                _ => None,
            })
    });
    let entity_value = Signal::derive({
        let id = id.clone();
        move || {
            form.editor
                .draft
                .with(|f| match f.node(&id).map(|n| &n.kind) {
                    Some(NodeKind::If(i)) => i.entity.clone().filter(|e| !e.is_empty()),
                    _ => None,
                })
        }
    });
    let house = expect_context::<House>();
    let draft = form.editor.draft;
    let names = result_names(draft);
    // The math result the card compares, when it compares one.
    let result_value = Signal::derive({
        let id = id.clone();
        move || {
            draft.with(|f| match f.node(&id).map(|n| &n.kind) {
                Some(NodeKind::If(i)) => i.result.clone().filter(|r| !r.is_empty()),
                _ => None,
            })
        }
    });
    let source_value = Signal::derive(move || result_value.get().or_else(|| entity_value.get()));
    // The entity the value is compared with: the card's own, else its state trigger's.
    let resolved = {
        let id = id.clone();
        move |own: Option<String>| {
            let target = own.or_else(|| draft.with(|f| upstream_trigger_entity(f, &id)))?;
            house.entities.with(|m| m.get(&target).cloned())
        }
    };
    // A result is a number, whatever the trigger is.
    let compared = Memo::new({
        let resolved = resolved.clone();
        move |_| {
            result_value
                .with(Option::is_none)
                .then(|| resolved(entity_value.get()))
                .flatten()
        }
    });
    let field_value = Signal::derive({
        let id = id.clone();
        move || {
            draft.with(|f| match f.node(&id).map(|n| &n.kind) {
                Some(NodeKind::If(i)) => i.field.clone(),
                _ => None,
            })
        }
    });
    // The field compared: the card's own with its own entity, else its trigger's.
    let compared_field = Memo::new({
        let id = id.clone();
        move |_| match entity_value.get() {
            Some(_) => field_value.get(),
            None => draft.with(|f| upstream_trigger_field(f, &id)),
        }
    });
    let manual = {
        let manual = manual_input(draft, id.clone());
        Signal::derive(move || {
            if result_value.with(Option::is_some) {
                Some(ValueInput::Number { unit: None })
            } else {
                manual.get()
            }
        })
    };
    let entity_id = id.clone();
    let entity_write = Callback::new(move |value: Option<String>| {
        if untrack(|| source_value.get()) == value {
            return;
        }
        if let Some(name) = value
            .as_ref()
            .filter(|v| names.with_untracked(|n| n.contains(v)))
        {
            // A result stands in for the entity, so what only an entity has goes.
            form.update(&entity_id, |n| {
                if let NodeKind::If(ref mut i) = n.kind {
                    i.result = Some(name.clone());
                    // A result is a number: text or on/off values do not compare.
                    i.value = Some(number_or_zero(i.value.as_ref()));
                    i.entity = None;
                    i.field = None;
                    i.average = None;
                    i.missing = None;
                }
            });
            return;
        }
        let next = untrack(|| resolved(value.clone()));
        let input = untrack(|| {
            compared_input(
                lang(),
                next.as_ref(),
                draft.with(|f| upstream_value_input(lang(), f, &entity_id)),
            )
        });
        form.update(&entity_id, |n| {
            if let NodeKind::If(ref mut i) = n.kind {
                i.value = after_entity_change(i.value.as_ref(), &input);
                i.entity = value;
                i.result = None;
                i.field = None;
            }
        });
    });
    let pick_id = id.clone();
    let pick = Callback::new(move |of: ValueOf| {
        let field = match of {
            ValueOf::Sibling(sibling) => return entity_write.run(Some(sibling)),
            ValueOf::Headline => None,
            ValueOf::Field(name) => Some(name),
        };
        let e = untrack(|| compared.get());
        let input = untrack(|| value_input_of(lang(), e.as_ref(), field.as_deref()));
        let averages = average_allowed(e.as_ref(), field.as_deref());
        form.update(&pick_id, |n| {
            if let NodeKind::If(ref mut i) = n.kind {
                i.value = after_entity_change(i.value.as_ref(), &input);
                if !averages {
                    i.average = None;
                }
                i.field = field;
            }
        });
    });
    // An average the value cannot have stays on screen until cleared; the hub refuses it.
    let average_set = Signal::derive({
        let id = id.clone();
        move || {
            draft.with(|f| {
                        matches!(f.node(&id).map(|n| &n.kind), Some(NodeKind::If(i)) if i.average.is_some())
                    })
        }
    });
    let averages = move || {
        average_set.get()
            || compared.with(|e| compared_field.with(|f| average_allowed(e.as_ref(), f.as_deref())))
    };
    let value_id = id.clone();
    let stored_value = Signal::derive(move || {
        draft.with(|f| match f.node(&value_id).map(|n| &n.kind) {
            Some(NodeKind::If(i)) => i.value.clone(),
            _ => None,
        })
    });
    let shift_id = id.clone();
    let shift_write = Callback::new(move |ev: web_sys::Event| {
        let Some(m) = parse_decimal(&event_target_value(&ev)) else {
            return;
        };
        let m = (m as i32).clamp(-720, 720);
        form.update(&shift_id, |n| {
            if let NodeKind::If(ref mut i) = n.kind {
                i.offset_minutes = (m != 0).then_some(m);
            }
        });
    });
    let average_id = id;
    let average_write = Callback::new(move |value: Option<String>| {
        form.update(&average_id, |n| {
            if let NodeKind::If(ref mut i) = n.kind {
                i.average = value;
            }
        });
    });
    let cfg = Signal::from(expect_context::<House>().flows_config);
    view! {
                <label class="node-editor__field">
                    <span class="node-editor__label">{move || t(FlowText::NodeCompare)}</span>
                    <select class="field" on:change=on_op>
                        {["eq", "ne", "gt", "lt", "gte", "lte", "is_dark", "is_off_peak"]
                            .into_iter()
                            .map(|o| {
                                let selected = op_str(current_op) == o;
                                view! {
                                    <option value=o selected=selected>
                                        {move || op_label(lang(), o)}
                                    </option>
                                }
                            })
                            .collect_view()}
                    </select>
                </label>
                <Show
                    when=not_dark
                    fallback=move || if op_signal.get() == Op::IsOffPeak {
                        view! {
                            <p class="node-editor__hint">{move || t(FlowText::IsOffPeakSub)}</p>
                        }
                        .into_any()
                    } else { view! {
                        <p class="node-editor__hint">{move || t(FlowText::IsDark)}</p>
                        <label class="node-editor__field">
                            <span class="node-editor__label">{move || t(FlowText::DarkShift)}</span>
                            <input
                                type="number"
                                class="field"
                                min="-720"
                                max="720"
                                step="5"
                                prop:value=live
                                    .run(())
                                    .and_then(|i| i.offset_minutes)
                                    .unwrap_or(0)
                                    .to_string()
                                on:input=move |ev| shift_write.run(ev)
                            />
                        </label>
                        <p class="node-editor__hint">{move || t(FlowText::DarkShiftHint)}</p>
                        <FallbackBadge cfg=cfg />
                    }
                    .into_any() }
                >
                    <IfValueField
                        value=stored_value
                        entity=Signal::from(compared)
                        write=Callback::new(move |v| value_write.run(Some(v)))
                        fallback=manual
                        field=compared_field
                    />
                    <EntityPickField
                        label=word(FlowText::EntityDefaults)
                        value=source_value
                        on_change=entity_write
                        pinned=Some(word(FlowText::TriggerValue))
                        results=Some(Signal::from(names))
                        compact=true
                        class=Some("node-editor__field".to_owned())
                    />
                    <Show when=move || result_value.with(Option::is_none)>
                    <ValueOfField entity=entity_value field=field_value on_pick=pick />
                    <Show when=averages>
                        <TextField
                            label=word(FlowText::AverageOver)
                            initial=live.run(()).and_then(|i| i.average).unwrap_or_default()
                            placeholder=word(FlowText::AverageHint)
                            optional=true
                            write=average_write
                        />
                    </Show>
                    <label class="node-editor__field">
                        <span class="node-editor__label">{move || t(FlowText::WhenUnknown)}</span>
                        <select class="field" on:change=move |ev| on_missing.run(ev)>
                            {[
                                ("fail", FlowText::MissingFail),
                                ("true", FlowText::MissingTrue),
                                ("false", FlowText::MissingFalse),
                            ]
                                .into_iter()
                                .map(|(value, label)| {
                                    let selected = missing_str(live.run(()).and_then(|i| i.missing)) == value;
                                    view! {
                                        <option value=value selected=selected>
                                            {move || t(label)}
                                        </option>
                                    }
                                })
                                .collect_view()}
                        </select>
                    </label>
                    </Show>
                </Show>
            }
            .into_any()
}
