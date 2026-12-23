use super::super::value_field::IfValueField;
use super::fields::TextField;
use super::if_node::op_label;
use super::trigger::ValueOfField;
use super::{Form, number_or_zero, result_names, word};
use crate::components::glyph::Glyph;
use crate::entity_picker::EntityPickField;
use crate::flow_edit::{add_rule, delete_rule, move_rule, set_otherwise};
use crate::house::House;
use crate::i18n::flows::{FlowText, flow_text, removed_wires, use_flow_text};
use crate::i18n::format::parse_decimal;
use crate::i18n::{Lang, use_lang};
use crate::icons;
use crate::if_value::{
    ValueInput, ValueOf, after_entity_change, average_allowed, compared_input,
    upstream_trigger_entity, upstream_trigger_field, upstream_value_input, value_input_of,
};
use leptos::prelude::*;
use nidoo_core::flow::{MAX_SWITCH_RULES, NodeKind, RuleOp, Scalar, SwitchParams, SwitchRule};

pub(super) const RULE_OPS: [RuleOp; 7] = [
    RuleOp::Eq,
    RuleOp::Ne,
    RuleOp::Gt,
    RuleOp::Lt,
    RuleOp::Gte,
    RuleOp::Lte,
    RuleOp::Between,
];

pub(super) fn rule_op_label(lang: Lang, op: RuleOp) -> &'static str {
    match op {
        RuleOp::Between => flow_text(lang, FlowText::OpBetween),
        other => op_label(lang, other.wire_name()),
    }
}

pub(super) fn rule_op_from(s: &str) -> Option<RuleOp> {
    RULE_OPS.into_iter().find(|o| o.wire_name() == s)
}

/// Gives `rule` a new operator: `between` starts with an upper bound equal to the lower one,
/// every other operator has none.
pub(super) fn set_rule_op(rule: &mut SwitchRule, op: RuleOp) {
    rule.op = op;
    if op == RuleOp::Between {
        if rule.to.is_none() {
            rule.to = Some(rule.value.clone());
        }
    } else {
        rule.to = None;
    }
}

/// The rule "Add rule" appends: equal to the value the last rule tests, or `true`.
pub(super) fn next_rule(last: Option<&SwitchRule>) -> SwitchRule {
    SwitchRule {
        op: RuleOp::Eq,
        value: last.map_or(serde_json::Value::Bool(true), |r| r.value.clone()),
        to: None,
        extra: Default::default(),
    }
}

/// The rule at `index` of switch `id` in the draft.
pub(super) fn rule_at(form: Form, id: &str, index: usize) -> Option<SwitchRule> {
    form.editor
        .draft
        .with_untracked(|f| match f.node(id).map(|n| &n.kind) {
            Some(NodeKind::Switch(p)) => p.rules.get(index).cloned(),
            _ => None,
        })
}

/// Writes `mutate` into rule `index` of switch `id`.
pub(super) fn update_rule(
    form: Form,
    id: &str,
    index: usize,
    mutate: impl FnOnce(&mut SwitchRule),
) {
    form.update(id, |n| {
        if let NodeKind::Switch(ref mut p) = n.kind
            && let Some(r) = p.rules.get_mut(index)
        {
            mutate(r);
        }
    });
}

/// One rule of a switch: operator, value (and upper bound for `between`), move and delete.
/// What a switch's rules compare with: the entity, its field and, without an entity, the input
/// a Manual card upstream gives.
#[derive(Clone, Copy)]
pub(super) struct Compared {
    entity: Memo<Option<nidoo_api::EntityView>>,
    field: Memo<Option<String>>,
    manual: Signal<Option<ValueInput>>,
}

pub(super) fn rule_row(
    form: Form,
    id: String,
    index: usize,
    count: usize,
    compared: Compared,
    bump: Callback<usize>,
) -> impl IntoView {
    let lang = use_lang();
    let t = use_flow_text();
    let rule = rule_at(form, &id, index).unwrap_or_else(|| next_rule(None));
    let is_between = RwSignal::new(rule.op == RuleOp::Between);
    let current_op = rule.op;
    let draft = form.editor.draft;
    let read = {
        let id = id.clone();
        move |pick: fn(&SwitchRule) -> Option<serde_json::Value>| {
            draft.with(|f| match f.node(&id).map(|n| &n.kind) {
                Some(NodeKind::Switch(p)) => p.rules.get(index).and_then(pick),
                _ => None,
            })
        }
    };
    let value = Signal::derive({
        let read = read.clone();
        move || read(|r| Some(r.value.clone()))
    });
    let upper = {
        let read = read.clone();
        move || {
            read(|r| r.to.clone())
                .as_ref()
                .and_then(serde_json::Value::as_f64)
                .map(|n| n.to_string())
                .unwrap_or_default()
        }
    };
    let op_id = id.clone();
    let on_op = move |ev: web_sys::Event| {
        if let Some(op) = rule_op_from(&event_target_value(&ev)) {
            is_between.set(op == RuleOp::Between);
            update_rule(form, &op_id, index, |r| set_rule_op(r, op));
        }
    };
    let value_id = id.clone();
    let value_write = Callback::new(move |v: serde_json::Value| {
        update_rule(form, &value_id, index, |r| r.value = v);
    });
    let to_id = id.clone();
    let on_to = move |ev: web_sys::Event| {
        if let Some(n) = parse_decimal(event_target_value(&ev).trim()) {
            update_rule(form, &to_id, index, |r| {
                r.to = Some(Scalar::Number(n).to_json())
            });
        }
    };
    let up_id = id.clone();
    let up = move |_: web_sys::MouseEvent| {
        form.editor.edit(|f| move_rule(f, &up_id, index, index - 1));
        bump.run(0);
    };
    let down_id = id.clone();
    let down = move |_: web_sys::MouseEvent| {
        form.editor
            .edit(|f| move_rule(f, &down_id, index, index + 1));
        bump.run(0);
    };
    let delete_id = id;
    let delete = move |_: web_sys::MouseEvent| {
        let removed = form.editor.edit(|f| delete_rule(f, &delete_id, index));
        bump.run(removed);
    };
    view! {
        <fieldset class="rule-row">
            <legend class="node-editor__label">
                {move || format!("{} {}", t(FlowText::RuleLabel), index + 1)}
            </legend>
            <select class="field" on:change=on_op>
                {RULE_OPS
                    .into_iter()
                    .map(|o| {
                        view! {
                            <option value=o.wire_name() selected=o == current_op>
                                {move || rule_op_label(lang(), o)}
                            </option>
                        }
                    })
                    .collect_view()}
            </select>
            <IfValueField
                value=value
                entity=Signal::from(compared.entity)
                write=value_write
                fallback=compared.manual
                field=compared.field
            />
            <Show when=move || is_between.get()>
                <span class="command-field__number">
                    <span class="command-field__unit">{move || t(FlowText::RuleAnd)}</span>
                    <input
                        type="number"
                        class="field command-field__input"
                        step="any"
                        prop:value=upper.clone()
                        on:change=on_to.clone()
                    />
                </span>
            </Show>
            <span class="rule-row__buttons">
                <button
                    type="button"
                    class="btn btn--ghost"
                    aria-label=move || t(FlowText::MoveRuleUp)
                    disabled=index == 0
                    on:click=up
                >
                    <Glyph svg=icons::ARROW_UP />
                </button>
                <button
                    type="button"
                    class="btn btn--ghost"
                    aria-label=move || t(FlowText::MoveRuleDown)
                    disabled={index + 1 >= count}
                    on:click=down
                >
                    <Glyph svg=icons::ARROW_DOWN />
                </button>
                <button
                    type="button"
                    class="btn btn--ghost"
                    aria-label=move || t(FlowText::DeleteRule)
                    title=move || t(FlowText::DeleteRule)
                    disabled={count <= 1}
                    on:click=delete
                >
                    <Glyph svg=icons::X_MARK />
                </button>
            </span>
        </fieldset>
    }
}

/// The input a Manual or Alarm card upstream of `id` calls for, read from the draft as it changes.
pub(super) fn manual_input(
    draft: RwSignal<nidoo_core::flow::Flow>,
    id: String,
) -> Signal<Option<ValueInput>> {
    let lang = use_lang();
    Signal::derive(move || draft.with(|f| upstream_value_input(lang(), f, &id)))
}

/// The `switch` editor: what it compares, then one row per rule, then the exits.
pub(super) fn switch_fields(form: Form, id: String, p: SwitchParams) -> impl IntoView {
    let t = use_flow_text();
    let lang = use_lang();
    let draft = form.editor.draft;
    let house = expect_context::<House>();
    let entity_value = Signal::derive({
        let id = id.clone();
        move || {
            draft.with(|f| match f.node(&id).map(|n| &n.kind) {
                Some(NodeKind::Switch(s)) => s.entity.clone().filter(|e| !e.is_empty()),
                _ => None,
            })
        }
    });
    let resolved = {
        let id = id.clone();
        move |own: Option<String>| {
            let target = own.or_else(|| draft.with(|f| upstream_trigger_entity(f, &id)))?;
            house.entities.with(|m| m.get(&target).cloned())
        }
    };
    let names = result_names(draft);
    // The math result the card switches on, when it does.
    let result_value = Signal::derive({
        let id = id.clone();
        move || {
            draft.with(|f| match f.node(&id).map(|n| &n.kind) {
                Some(NodeKind::Switch(s)) => s.result.clone().filter(|r| !r.is_empty()),
                _ => None,
            })
        }
    });
    let source_value = Signal::derive(move || result_value.get().or_else(|| entity_value.get()));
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
                Some(NodeKind::Switch(s)) => s.field.clone(),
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
            // A result stands in for the entity, so the field and the average go.
            form.update(&entity_id, |n| {
                if let NodeKind::Switch(ref mut s) = n.kind {
                    s.result = Some(name.clone());
                    for r in &mut s.rules {
                        r.value = number_or_zero(Some(&r.value));
                    }
                    s.entity = None;
                    s.field = None;
                    s.average = None;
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
            if let NodeKind::Switch(ref mut s) = n.kind {
                for r in &mut s.rules {
                    if let Some(v) = after_entity_change(Some(&r.value), &input) {
                        r.value = v;
                    }
                }
                s.entity = value;
                s.result = None;
                s.field = None;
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
            if let NodeKind::Switch(ref mut s) = n.kind {
                for r in &mut s.rules {
                    if let Some(v) = after_entity_change(Some(&r.value), &input) {
                        r.value = v;
                    }
                }
                if !averages {
                    s.average = None;
                }
                s.field = field;
            }
        });
    });
    // An average the value cannot have stays on screen until cleared; the hub refuses it.
    let average_set = Signal::derive({
        let id = id.clone();
        move || {
            draft.with(|f| {
                matches!(f.node(&id).map(|n| &n.kind), Some(NodeKind::Switch(s)) if s.average.is_some())
            })
        }
    });
    let averages = move || {
        average_set.get()
            || compared.with(|e| compared_field.with(|f| average_allowed(e.as_ref(), f.as_deref())))
    };
    let average_initial = {
        let id = id.clone();
        move || {
            draft.with_untracked(|f| match f.node(&id).map(|n| &n.kind) {
                Some(NodeKind::Switch(s)) => s.average.clone().unwrap_or_default(),
                _ => String::new(),
            })
        }
    };
    let average_id = id.clone();
    let average_write = Callback::new(move |value: Option<String>| {
        form.update(&average_id, |n| {
            if let NodeKind::Switch(ref mut s) = n.kind {
                s.average = value;
            }
        });
    });
    let rules_compare = Compared {
        entity: compared,
        field: compared_field,
        manual,
    };
    // Rows are rebuilt when the rules change in number or order, not on every value edit.
    let version = RwSignal::new(0_u32);
    let removed = RwSignal::new(0_usize);
    let bump = Callback::new(move |n: usize| {
        removed.set(n);
        version.update(|v| *v += 1);
    });
    let count = Signal::derive({
        let id = id.clone();
        move || {
            draft.with(|f| match f.node(&id).map(|n| &n.kind) {
                Some(NodeKind::Switch(s)) => s.rules.len(),
                _ => 0,
            })
        }
    });
    let rows = {
        let id = id.clone();
        move || {
            version.track();
            let n = count.get_untracked();
            (0..n)
                .map(|i| rule_row(form, id.clone(), i, n, rules_compare, bump))
                .collect_view()
        }
    };
    let add_id = id.clone();
    let add = move |_: web_sys::MouseEvent| {
        let last = rule_at(form, &add_id, count.get_untracked().saturating_sub(1));
        form.editor
            .edit(|f| add_rule(f, &add_id, next_rule(last.as_ref())));
        bump.run(0);
    };
    let otherwise_id = id.clone();
    let on_otherwise = move |ev: web_sys::Event| {
        let on = event_target_checked(&ev);
        let removed_now = form.editor.edit(|f| set_otherwise(f, &otherwise_id, on));
        removed.set(removed_now);
    };
    let all_id = id;
    let on_all = move |ev: web_sys::Event| {
        let on = event_target_checked(&ev);
        form.update(&all_id, |n| {
            if let NodeKind::Switch(ref mut s) = n.kind {
                s.all = on;
            }
        });
    };
    let has_removed = move || removed.get() > 0;
    view! {
        <EntityPickField
            label=word(FlowText::EntityDefaults)
            value=source_value
            on_change=entity_write
            pinned=Some(word(FlowText::TriggerValue))
            results=Some(Signal::from(names))
            compact=true
            class=Some("node-editor__field".to_owned())
        />
        <ValueOfField entity=entity_value field=field_value on_pick=pick />
        <Show when=averages>
            <TextField
                label=word(FlowText::AverageOver)
                initial=average_initial()
                placeholder=word(FlowText::AverageHint)
                optional=true
                write=average_write
            />
        </Show>
        <div class="rule-list">{rows}</div>
        <button
            type="button"
            class="btn btn--ghost"
            disabled=move || { count.get() >= MAX_SWITCH_RULES }
            on:click=add
        >
            {move || t(FlowText::AddRule)}
        </button>
        <label class="node-editor__check">
            <input type="checkbox" prop:checked=p.otherwise on:change=on_otherwise />
            <span>{move || t(FlowText::OtherwiseExit)}</span>
        </label>
        <label class="node-editor__check">
            <input type="checkbox" prop:checked=p.all on:change=on_all />
            <span>{move || t(FlowText::FireAll)}</span>
        </label>
        <Show when=has_removed>
            <p class="node-editor__hint" role="status">
                {move || removed_wires(lang(), removed.get())}
            </p>
        </Show>
    }
}
