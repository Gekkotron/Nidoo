use super::fields::{JsonField, TextField};
use super::{Form, node_entity, plain, result_names, word};
use crate::command_form::{CommandFields, FieldStyle, entity_actions, retarget};
use crate::entity_picker::needs::{is_commandable, keep};
use crate::entity_picker::{EntityPickField, Suggest};
use crate::house::House;
use crate::i18n::flows::{FlowText, use_flow_text};
use crate::i18n::format::parse_decimal;
use crate::i18n::picker::PickerText;
use leptos::prelude::*;
use nidoo_core::flow::{NodeKind, command_with_number};
use nidoo_core::model::Command;

pub(super) fn command_fields(
    form: Form,
    id: String,
    p: nidoo_core::flow::CommandParams,
) -> impl IntoView {
    let t = use_flow_text();
    let entity_value = node_entity(form, id.clone(), |k| match k {
        NodeKind::Command(t) => Some(t.entity.clone()),
        _ => None,
    });
    let house = expect_context::<House>();
    let entity = Memo::new(move |_| {
        let id = entity_value.get()?;
        house.entities.with(|m| m.get(&id).cloned())
    });
    let entity_id = id.clone();
    let entity_write = Callback::new(move |value: Option<String>| {
        let actions = value.as_ref().and_then(|v| {
            house
                .entities
                .with_untracked(|m| m.get(v).map(entity_actions))
        });
        form.update(&entity_id, |n| {
            if let NodeKind::Command(ref mut c) = n.kind {
                c.entity = value.unwrap_or_default();
                if let Some(actions) = &actions {
                    c.command = retarget(&c.command, actions);
                    if command_with_number(&c.command, 0.0).is_none() {
                        c.value_from = None;
                    }
                }
            }
        });
    });
    let draft = form.editor.draft;
    let command_id = id.clone();
    let command = Signal::derive(move || {
        draft.with(|f| match f.node(&command_id).map(|n| &n.kind) {
            Some(NodeKind::Command(c)) => c.command.clone(),
            _ => p.command.clone(),
        })
    });
    let value_from_id = id.clone();
    let cmd_id = id;
    let command_write = Callback::new(move |cmd: Command| {
        form.update(&cmd_id, |n| {
            if let NodeKind::Command(ref mut c) = n.kind {
                // A link to a result only fits a command that has a number.
                if command_with_number(&cmd, 0.0).is_none() {
                    c.value_from = None;
                }
                c.command = cmd;
            }
        });
    });
    let json_write = Callback::new(move |value: Option<serde_json::Value>| {
        if let Some(cmd) = value.and_then(|v| serde_json::from_value(v).ok()) {
            command_write.run(cmd);
        }
    });
    let json_box = move || {
        let initial = command
            .with_untracked(|c| serde_json::to_value(c))
            .unwrap_or(serde_json::Value::Null);
        view! {
            <JsonField
                label=word(FlowText::CommandJson)
                initial=initial
                optional=false
                write=json_write
            />
        }
    };
    let names = result_names(draft);
    let from_id = value_from_id;
    let value_from = Signal::derive({
        let from_id = from_id.clone();
        move || {
            draft.with(|f| match f.node(&from_id).map(|n| &n.kind) {
                Some(NodeKind::Command(c)) => c.value_from.clone().filter(|v| !v.is_empty()),
                _ => None,
            })
        }
    });
    // Only a command with a number can take one from a result.
    let takes_number = Memo::new(move |_| command.with(|c| command_with_number(c, 0.0).is_some()));
    let on_value_from = move |ev: web_sys::Event| {
        let value = Some(event_target_value(&ev)).filter(|v| !v.is_empty());
        form.update(&from_id, |n| {
            if let NodeKind::Command(ref mut c) = n.kind {
                c.value_from = value;
            }
        });
    };
    let replaced = Signal::derive(move || value_from.with(Option::is_some) && takes_number.get());
    view! {
                <EntityPickField
                    label=word(FlowText::Entity)
                    value=entity_value
                    on_change=entity_write
                    suggest=Some(Suggest {
                        text: PickerText::Commandable,
                        keep: keep(is_commandable),
                    })
                    compact=true
                    class=Some("node-editor__field".to_owned())
                />
                <Show when=move || takes_number.get() && (names.with(|n| !n.is_empty()) || value_from.with(Option::is_some))>
                    <label class="node-editor__field">
                        <span class="node-editor__label">{move || t(FlowText::ValueFromResult)}</span>
                        <select class="field value-from" on:change=on_value_from.clone()>
                            <option value="" selected=move || value_from.with(Option::is_none)>
                                "—"
                            </option>
                            // A link to a card that is gone stays visible, so it can be cleared.
                            {move || {
                                let mut all = names.get();
                                if let Some(v) = value_from.get().filter(|v| !all.contains(v)) {
                                    all.push(v);
                                }
                                all.into_iter()
                                    .map(|n| {
                                        let is = n.clone();
                                        let text = n.clone();
                                        view! {
                                            <option
                                                value=n
                                                selected=move || value_from.get().as_deref() == Some(is.as_str())
                                            >
                                                {text}
                                            </option>
                                        }
                                    })
                                    .collect_view()
                            }}
                        </select>
                    </label>
                </Show>
                <Show when=move || entity.with(Option::is_some) fallback=json_box>
                    <CommandFields
                        command=command
                        entity=Signal::from(entity)
                        write=command_write
                        style=FieldStyle::Node
                        advanced=ViewFn::from(json_box)
                        numbers_replaced=replaced
                    />
                </Show>
            }
            .into_any()
}

pub(super) fn delay_fields(
    form: Form,
    id: String,
    p: nidoo_core::flow::DelayParams,
) -> impl IntoView {
    let for_id = id.clone();
    let for_write = Callback::new(move |value: Option<String>| {
        form.update(&for_id, |n| {
            if let NodeKind::Delay(ref mut d) = n.kind {
                d.for_ = value.unwrap_or_default();
            }
        });
    });
    let up_to_id = id;
    let up_to_write = Callback::new(move |value: Option<String>| {
        form.update(&up_to_id, |n| {
            if let NodeKind::Delay(ref mut d) = n.kind {
                d.up_to = value;
            }
        });
    });
    view! {
        <TextField
            label=word(FlowText::Duration)
            initial=p.for_
            placeholder=plain("5m, 1h30m, 45s")
            optional=false
            write=for_write
        />
        <TextField
            label=word(FlowText::UpToRandom)
            initial=p.up_to.unwrap_or_default()
            placeholder=word(FlowText::ExactDuration)
            optional=true
            write=up_to_write
        />
    }
    .into_any()
}

pub(super) fn limit_fields(
    form: Form,
    id: String,
    p: nidoo_core::flow::LimitParams,
) -> impl IntoView {
    let t = use_flow_text();
    let max_id = id.clone();
    let on_max = move |ev: web_sys::Event| {
        let Some(m) = parse_decimal(&event_target_value(&ev)) else {
            return;
        };
        let m = (m as u32).clamp(1, nidoo_core::flow::MAX_LIMIT);
        // Show the value that was kept, so a typed 500 reads 100 in the field.
        let input = event_target::<web_sys::HtmlInputElement>(&ev);
        if input.value() != m.to_string() {
            input.set_value(&m.to_string());
        }
        form.update(&max_id, |n| {
            if let NodeKind::Limit(ref mut l) = n.kind {
                l.max = m;
            }
        });
    };
    let per_write = Callback::new(move |value: Option<String>| {
        form.update(&id, |n| {
            if let NodeKind::Limit(ref mut l) = n.kind {
                l.per = value.unwrap_or_default();
            }
        });
    });
    view! {
        <label class="node-editor__field">
            <span class="node-editor__label">{move || t(FlowText::LimitMax)}</span>
            <input
                type="number"
                class="field"
                min="1"
                max=nidoo_core::flow::MAX_LIMIT.to_string()
                step="1"
                prop:value=p.max.to_string()
                on:input=on_max
            />
        </label>
        <TextField
            label=word(FlowText::LimitPer)
            initial=p.per
            placeholder=plain("24h, 1h30m")
            optional=false
            write=per_write
        />
    }
    .into_any()
}
