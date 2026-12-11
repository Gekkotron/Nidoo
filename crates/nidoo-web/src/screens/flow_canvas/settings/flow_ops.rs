use super::Form;
use crate::house::House;
use crate::i18n::flows::{FlowText, use_flow_text};
use crate::i18n::format::parse_decimal;
use crate::i18n::use_lang;
use leptos::prelude::*;
use nidoo_core::flow::NodeKind;

/// The `flow.enable` editor: which flow it switches ("This flow" or another by name) and
/// whether it enables or disables it.
pub(super) fn flow_enable_fields(
    form: Form,
    id: String,
    p: nidoo_core::flow::FlowEnableParams,
) -> impl IntoView {
    let house = expect_context::<House>();
    let t = use_flow_text();
    let own_id = form.editor.draft.with_untracked(|f| f.id.clone());
    let others: Vec<(String, String)> = house.flows.with_untracked(|flows| {
        flows
            .iter()
            .filter(|f| f.definition.id != own_id)
            .map(|f| (f.definition.id.clone(), f.definition.name.clone()))
            .collect()
    });
    let target = p.flow.clone();
    let known = target
        .as_ref()
        .is_none_or(|t| others.iter().any(|(id, _)| id == t));
    let target_id = id.clone();
    let on_target = move |ev: web_sys::Event| {
        let value = event_target_value(&ev);
        form.update(&target_id, |n| {
            if let NodeKind::FlowEnable(ref mut f) = n.kind {
                f.flow = (!value.is_empty()).then_some(value);
            }
        });
    };
    let state_id = id;
    let on_state = move |ev: web_sys::Event| {
        let enabled = event_target_value(&ev) == "enable";
        form.update(&state_id, |n| {
            if let NodeKind::FlowEnable(ref mut f) = n.kind {
                f.enabled = enabled;
            }
        });
    };
    let enabled = p.enabled;
    view! {
        <label class="node-editor__field">
            <span class="node-editor__label">{move || t(FlowText::NodeFlow)}</span>
            <select class="field" on:change=on_target>
                <option value="" selected=target.is_none()>
                    {move || t(FlowText::ThisFlowCap)}
                </option>
                {(!known)
                    .then(|| {
                        let gone = target.clone().unwrap_or_default();
                        view! { <option value=gone.clone() selected=true>{gone.clone()}</option> }
                    })}
                {others
                    .into_iter()
                    .map(|(id, name)| {
                        let selected = target.as_deref() == Some(id.as_str());
                        view! { <option value=id selected=selected>{name}</option> }
                    })
                    .collect_view()}
            </select>
        </label>
        <label class="node-editor__field">
            <span class="node-editor__label">{move || t(FlowText::NodeAction)}</span>
            <select class="field" on:change=on_state>
                <option value="enable" selected=enabled>
                    {move || t(FlowText::Enable)}
                </option>
                <option value="disable" selected=!enabled>
                    {move || t(FlowText::Disable)}
                </option>
            </select>
        </label>
    }
}

/// The longest time limit a `backup.run` card takes, in minutes.
pub(super) const BACKUP_MAX_TIMEOUT_MINUTES: u32 = 1440;

/// The `backup.run` editor: how many minutes the card gives the backup before it takes `failed`.
pub(super) fn backup_run_fields(
    form: Form,
    id: String,
    p: nidoo_core::flow::BackupRunParams,
) -> impl IntoView {
    let t = use_flow_text();
    let on_timeout = move |ev: web_sys::Event| {
        let Some(m) = parse_decimal(&event_target_value(&ev)) else {
            return;
        };
        let m = (m as u32).clamp(1, BACKUP_MAX_TIMEOUT_MINUTES);
        // Show the value that was kept, so a typed 5000 reads 1440 in the field.
        let input = event_target::<web_sys::HtmlInputElement>(&ev);
        if input.value() != m.to_string() {
            input.set_value(&m.to_string());
        }
        form.update(&id, |n| {
            if let NodeKind::BackupRun(ref mut b) = n.kind {
                b.timeout_minutes = m;
            }
        });
    };
    view! {
        <label class="node-editor__field">
            <span class="node-editor__label">{move || t(FlowText::BackupTimeout)}</span>
            <input
                type="number"
                class="field"
                min="1"
                max=BACKUP_MAX_TIMEOUT_MINUTES.to_string()
                step="1"
                prop:value=p.timeout_minutes.to_string()
                on:input=on_timeout
            />
        </label>
        <p class="node-editor__hint">{move || t(FlowText::BackupPartialHelp)}</p>
    }
}

/// The `flow.label` editor: what to do (pick, turn on, turn off); for a pick the choice then one
/// of its labels, otherwise any label; and a live preview of the flows it reaches.
pub(super) fn flow_label_fields(
    form: Form,
    id: String,
    p: nidoo_core::flow::FlowLabelParams,
) -> impl IntoView {
    use nidoo_core::flow::LabelAction;

    use crate::flow_list::label_reach;
    use crate::i18n::flows::{label_off_preview, label_preview};

    let house = expect_context::<House>();
    let lang = use_lang();
    let t = use_flow_text();
    let action = RwSignal::new(p.action);
    let label = RwSignal::new(p.label.clone());
    // The choice a pick looks in: the label's own, until another is chosen.
    let choice = RwSignal::new(house.flow_labels.with_untracked(|v| {
        v.catalog
            .label(&p.label)
            .and_then(|l| l.choice.clone())
            .unwrap_or_default()
    }));
    let id = StoredValue::new(id);
    let write = move || {
        let (next_action, next_label) = (action.get_untracked(), label.get_untracked());
        form.update(&id.get_value(), |n| {
            if let NodeKind::FlowLabel(ref mut f) = n.kind {
                f.action = next_action;
                f.label = next_label;
            }
        });
    };
    let on_action = move |ev: web_sys::Event| {
        action.set(match event_target_value(&ev).as_str() {
            "on" => LabelAction::On,
            "off" => LabelAction::Off,
            _ => LabelAction::Pick,
        });
        write();
    };
    // Another choice drops the label, which must then be one of its own.
    let on_choice = move |ev: web_sys::Event| {
        let next = event_target_value(&ev);
        if next == choice.get_untracked() {
            return;
        }
        choice.set(next);
        label.set(String::new());
        write();
    };
    let on_label = move |ev: web_sys::Event| {
        label.set(event_target_value(&ev));
        write();
    };
    let action_value = move || match action.get() {
        LabelAction::Pick => "pick",
        LabelAction::On => "on",
        LabelAction::Off => "off",
    };
    let choices = move || {
        let current = choice.get();
        house.flow_labels.with(|v| {
            let known = v.catalog.choice(&current).is_some();
            let blank = (!known).then(|| {
                view! { <option value="" selected=true>"—"</option> }
            });
            let options = v
                .catalog
                .choices
                .iter()
                .map(|c| {
                    let selected = c.id == current;
                    view! { <option value=c.id.clone() selected=selected>{c.name.clone()}</option> }
                })
                .collect_view();
            view! { {blank} {options} }
        })
    };
    // A pick offers the choice's labels, on / off every label; an unset or lost label shows as
    // itself (or "—") until another is picked.
    let labels = move || {
        let current = label.get();
        let in_choice = (action.get() == LabelAction::Pick).then(|| choice.get());
        house.flow_labels.with(|v| {
            let offered: Vec<_> = match &in_choice {
                Some(c) => v.catalog.members(c),
                None => v.catalog.labels.iter().collect(),
            };
            let known = offered.iter().any(|l| l.id == current);
            let stray = (!known).then(|| {
                let text = if current.is_empty() {
                    "—".to_owned()
                } else {
                    current.clone()
                };
                view! { <option value=current.clone() selected=true>{text}</option> }
            });
            let options = offered
                .iter()
                .map(|l| {
                    let selected = l.id == current;
                    view! { <option value=l.id.clone() selected=selected>{l.name.clone()}</option> }
                })
                .collect_view();
            view! { {stray} {options} }
        })
    };
    // What the card reaches: the flows each label carries, whatever their state now.
    let preview = move || {
        let current = label.get();
        let act = action.get();
        let lang = lang();
        house.flow_labels.with(|v| {
            house.flows.with(|flows| {
                let catalog = &v.catalog;
                let (on, off) = label_reach(catalog, flows, &current, act)?;
                let found = catalog.label(&current)?;
                Some(match act {
                    LabelAction::Pick => {
                        let others: Vec<&str> = found
                            .choice
                            .as_deref()
                            .map(|c| catalog.members(c))
                            .unwrap_or_default()
                            .into_iter()
                            .filter(|l| l.id != current)
                            .map(|l| l.name.as_str())
                            .collect();
                        label_preview(lang, on, &found.name, off, &others)
                    }
                    LabelAction::On => label_preview(lang, on, &found.name, 0, &[]),
                    LabelAction::Off => label_off_preview(lang, off, &found.name),
                })
            })
        })
    };
    view! {
        <label class="node-editor__field">
            <span class="node-editor__label">{move || t(FlowText::NodeAction)}</span>
            <select
                class="field"
                aria-label=move || t(FlowText::NodeAction)
                prop:value=action_value
                on:change=on_action
            >
                <option value="pick" selected=move || action_value() == "pick">
                    {move || t(FlowText::LabelPick)}
                </option>
                <option value="on" selected=move || action_value() == "on">
                    {move || t(FlowText::LabelOn)}
                </option>
                <option value="off" selected=move || action_value() == "off">
                    {move || t(FlowText::LabelOff)}
                </option>
            </select>
        </label>
        <Show when=move || action.get() == LabelAction::Pick>
            <label class="node-editor__field">
                <span class="node-editor__label">{move || t(FlowText::NewChoice)}</span>
                <select
                    class="field"
                    aria-label=move || t(FlowText::NewChoice)
                    on:change=on_choice
                >
                    {choices}
                </select>
            </label>
        </Show>
        <label class="node-editor__field">
            <span class="node-editor__label">{move || t(FlowText::GroupLabel)}</span>
            <select class="field" aria-label=move || t(FlowText::GroupLabel) on:change=on_label>
                {labels}
            </select>
        </label>
        {move || preview().map(|text| view! { <p class="node-editor__hint flow-label-preview">{text}</p> })}
    }
}
