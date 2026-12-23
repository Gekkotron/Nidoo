//! The settings of one card: its name and the fields of its kind (the schedule picker, the
//! flow switch, raw JSON for values and commands), and a button that deletes the card. Edits
//! write into the draft, one undo step per field change.

mod ask;
mod command;
mod fields;
mod flow_ops;
mod if_node;
mod mqtt;
mod notify;
mod switch;
mod trigger;

use super::Editor;
use super::climate_step::climate_step_sheet;
use super::graph::Selection;
use super::math::math_fields;
use super::sun::sun_sheet;
use super::wake_up::wake_up_sheet;
use crate::entity_picker::needs::is_signal;
use crate::flow_edit::{remove_node, retarget_trigger};
use crate::house::House;
use crate::i18n::flows::{FlowText, flow_text, use_flow_text};
use crate::i18n::use_lang;
use crate::if_value::{ValueInput, after_entity_change};
use leptos::prelude::*;
use nidoo_core::flow::{Flow, Node, NodeKind, math_names};

use ask::ask_fields;
use command::{command_fields, delay_fields, limit_fields};
use fields::TextField;
use flow_ops::{backup_run_fields, flow_enable_fields, flow_label_fields};
use if_node::if_fields;
use mqtt::mqtt_fields;
use notify::{notify_fields, speak_fields};
use switch::switch_fields;
use trigger::{
    alarm_fields, device_health_fields, manual_fields, off_peak_fields, schedule_fields,
    time_fields, trigger_signal_fields, trigger_silent_fields, trigger_state_fields,
};

#[cfg(test)]
use ask::{apply_ask_name, ask_words, ask_words_text};
#[cfg(test)]
use fields::parse_json_input;
#[cfg(test)]
use if_node::{IfStash, op_from, op_str, switch_op, takes_operands};
#[cfg(test)]
use nidoo_core::flow::{IfParams, Missing, Op, RuleOp, Scalar};
#[cfg(test)]
use switch::{RULE_OPS, next_rule, rule_op_from, set_rule_op};
#[cfg(test)]
use trigger::ManualKind;

/// A fixed word as a signal that follows the language, for a field's label or placeholder.
pub(super) fn word(k: FlowText) -> Signal<String> {
    let lang = use_lang();
    Signal::derive(move || flow_text(lang(), k).to_owned())
}

/// A text that is an id or an example, the same in both languages.
fn plain(s: &str) -> Signal<String> {
    Signal::stored(s.to_owned())
}

/// How the form writes into the draft. The first write after the user starts a change (focus
/// on a field, a click, a committed `change`) records an undo step; the keystrokes that follow
/// in the same field join it.
#[derive(Clone, Copy)]
pub(super) struct Form {
    pub(super) editor: Editor,
    armed: StoredValue<bool>,
}

impl Form {
    /// Applies `mutate` to node `id`; a write that changes nothing is dropped.
    pub(super) fn update(self, id: &str, mutate: impl FnOnce(&mut Node)) {
        let draft = self.editor.draft;
        let Some(mut node) = draft.with_untracked(|f| f.node(id).cloned()) else {
            return;
        };
        mutate(&mut node);
        if draft.with_untracked(|f| f.node(id) == Some(&node)) {
            return;
        }
        if self.armed.get_value() {
            self.armed.set_value(false);
            self.editor
                .history
                .update_value(|h| h.record(draft.get_untracked()));
        }
        draft.update(|f| {
            if let Some(n) = f.nodes.iter_mut().find(|n| n.id == node.id) {
                *n = node;
            }
        });
    }

    /// The next write starts a new undo step.
    fn arm(self) {
        self.armed.set_value(true);
    }
}

/// The settings of the selected card, or nothing when no card is selected. The form is built
/// from the draft when the selection changes or undo/redo replace the draft.
#[component]
pub fn NodeEditor(editor: Editor, selected: RwSignal<Option<Selection>>) -> impl IntoView {
    let node_id = move || match selected.get() {
        Some(Selection::Node(id)) => Some(id),
        _ => None,
    };
    // A device card that turns from a state into a signal trigger shows the other fields.
    let node_type = Memo::new(move |_| {
        let id = node_id()?;
        editor
            .draft
            .with(|f| f.node(&id).map(|n| n.kind.type_name()))
    });
    view! {
        <Show when=move || node_id().is_some()>
            {move || {
                editor.restored.track();
                // Read, not `track()`: a memo that was never read never runs, so it would
                // never learn that the draft changed.
                let _ = node_type.get();
                let Some(id) = node_id() else { return ().into_any(); };
                let Some(node) = editor.draft.with_untracked(|f| f.node(&id).cloned()) else {
                    return ().into_any();
                };
                let form = Form {
                    editor,
                    armed: StoredValue::new(false),
                };
                node_editor_body(form, selected, id, node).into_any()
            }}
        </Show>
    }
}

/// The names of the draft's math cards, in order, for the lists that offer them. A memo, so a
/// field that holds focus is not rebuilt by an unrelated edit.
fn result_names(draft: RwSignal<Flow>) -> Memo<Vec<String>> {
    Memo::new(move |_| {
        draft.with(|f| {
            math_names(f)
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
    })
}

/// `value` when it is a number, else 0: what a math result is compared with.
fn number_or_zero(value: Option<&serde_json::Value>) -> serde_json::Value {
    after_entity_change(value, &ValueInput::Number { unit: None }).unwrap_or_else(|| 0.into())
}

fn node_editor_body(
    form: Form,
    selected: RwSignal<Option<Selection>>,
    id: String,
    node: Node,
) -> impl IntoView {
    let t = use_flow_text();
    let kind_label = match &node.kind {
        NodeKind::TriggerState(_) => FlowText::NodeTrigger,
        NodeKind::TriggerSchedule(_) => FlowText::Schedule,
        NodeKind::TriggerSun(_) => FlowText::NodeSun,
        NodeKind::TriggerOffPeak(_) => FlowText::NodeOffPeak,
        NodeKind::TriggerAlarm(_) => FlowText::NodeAlarm,
        NodeKind::TriggerSilent(_) => FlowText::NodeSilent,
        NodeKind::TriggerDeviceHealth(_) => FlowText::NodeDeviceHealth,
        NodeKind::Limit(_) => FlowText::NodeLimit,
        NodeKind::TriggerManual(_) => FlowText::NodeManual,
        NodeKind::TriggerSignal(_) => FlowText::NodeSignal,
        NodeKind::If(_) => FlowText::NodeIf,
        NodeKind::Delay(_) => FlowText::NodeDelay,
        NodeKind::Command(_) => FlowText::NodeCommand,
        NodeKind::FlowEnable(_) => FlowText::NodeFlowSwitch,
        NodeKind::FlowLabel(_) => FlowText::NodeFlowLabel,
        NodeKind::BackupRun(_) => FlowText::NodeBackupRun,
        NodeKind::TriggerWakeUp(_) => FlowText::NodeWakeUp,
        NodeKind::ClimateHold(_) => FlowText::NodeClimateHold,
        NodeKind::ClimateEco(_) => FlowText::NodeClimateEco,
        NodeKind::Notify(_) => FlowText::Notify,
        NodeKind::Speak(_) => FlowText::Speak,
        NodeKind::Ask(_) => FlowText::Ask,
        NodeKind::Switch(_) => FlowText::SwitchCard,
        NodeKind::TimeBetween(_) => FlowText::TimeCard,
        NodeKind::MqttPublish(_) => FlowText::NodeMqtt,
        NodeKind::Math(_) => FlowText::MathCard,
    };
    let id_display = id.clone();
    let close = move |_: web_sys::MouseEvent| selected.set(None);
    let initial_name = node.name.clone().unwrap_or_default();
    let name_id = id.clone();
    let name_write = Callback::new(move |value: Option<String>| {
        form.update(&name_id, |n| n.name = value);
    });
    let delete_id = id.clone();
    let delete = move |_: web_sys::MouseEvent| {
        form.editor.edit(|f| remove_node(f, &delete_id));
        selected.set(None);
    };
    let kind_fields = kind_fields(form, id.clone(), node.kind);
    view! {
        <section
            class="node-editor"
            aria-label=move || t(FlowText::NodeEditor)
            on:focusin=move |_| form.arm()
            on:click=move |_| form.arm()
            on:change=move |_| form.arm()
        >
            <header class="node-editor__header">
                <div class="node-editor__title">
                    <span class="chip">{move || t(kind_label)}</span>
                    <code class="node-editor__id">{id_display}</code>
                </div>
                <button
                    type="button"
                    class="btn btn--ghost"
                    aria-label=move || t(FlowText::CloseEditor)
                    on:click=close
                >
                    {move || t(FlowText::Close)}
                </button>
            </header>
            <TextField
                label=word(FlowText::Name)
                initial=initial_name
                placeholder=word(FlowText::Auto)
                optional=true
                write=name_write
            />
            {kind_fields}
            <footer class="node-editor__footer">
                <button type="button" class="btn btn--ghost node-editor__delete" on:click=delete>
                    {move || t(FlowText::DeleteCard)}
                </button>
                <span class="node-editor__keys">
                    <kbd>"⌫"</kbd>
                    {move || format!(" {} · ", t(FlowText::HintDelete))}
                    <kbd>"⌘D"</kbd>
                    {move || format!(" {}", t(FlowText::HintDuplicate))}
                </span>
            </footer>
        </section>
    }
}

/// The entity a node's settings point at, read from the draft so it follows edits; an empty
/// id is `None`.
fn node_entity(
    form: Form,
    id: String,
    read: fn(&NodeKind) -> Option<String>,
) -> Signal<Option<String>> {
    Signal::derive(move || {
        form.editor.draft.with(|f| {
            f.node(&id)
                .and_then(|n| read(&n.kind))
                .filter(|e| !e.is_empty())
        })
    })
}

/// Writes the entity of a device trigger card: a remote, an `event` or a tag makes it a signal
/// trigger, anything else a state trigger (see [`retarget_trigger`]).
fn trigger_entity_write(form: Form, id: String) -> Callback<Option<String>> {
    let house = expect_context::<House>();
    Callback::new(move |value: Option<String>| {
        let entity = value.unwrap_or_default();
        let signal = house
            .entities
            .with_untracked(|m| m.get(&entity).is_some_and(is_signal));
        form.update(&id, |n| n.kind = retarget_trigger(&n.kind, entity, signal));
    })
}

/// A sheet's own copy of card `id` (holding `kind`): the sheet edits the copy and each change is
/// written back into the draft, so a sheet can read and write its card as one signal.
fn draft_copy(form: Form, id: String, kind: NodeKind) -> RwSignal<Node> {
    let node = RwSignal::new(Node {
        id: id.clone(),
        name: None,
        position: None,
        kind,
        extra: Default::default(),
    });
    Effect::new(move |prev: Option<()>| {
        let kind = node.with(|n| n.kind.clone());
        if prev.is_some() {
            form.update(&id, |n| n.kind = kind);
        }
    });
    node
}

fn kind_fields(form: Form, id: String, kind: NodeKind) -> impl IntoView {
    match kind {
        NodeKind::Math(_) => math_fields(form, id).into_any(),
        NodeKind::TriggerWakeUp(_) => wake_up_sheet(draft_copy(form, id, kind)).into_any(),
        NodeKind::ClimateHold(_) | NodeKind::ClimateEco(_) => {
            climate_step_sheet(draft_copy(form, id, kind)).into_any()
        }
        NodeKind::TriggerState(_) => trigger_state_fields(form, id).into_any(),
        NodeKind::TriggerSilent(p) => trigger_silent_fields(form, id, p).into_any(),
        NodeKind::TriggerDeviceHealth(p) => device_health_fields(form, id, p).into_any(),
        NodeKind::Limit(p) => limit_fields(form, id, p).into_any(),
        NodeKind::TriggerSignal(_) => trigger_signal_fields(form, id).into_any(),
        NodeKind::If(p) => if_fields(form, id, p).into_any(),
        NodeKind::TriggerSchedule(p) => schedule_fields(form, id, p).into_any(),
        NodeKind::TriggerSun(params) => {
            let node = draft_copy(form, id, NodeKind::TriggerSun(params));
            let cfg = Signal::from(expect_context::<House>().flows_config);
            sun_sheet(node, cfg).into_any()
        }
        NodeKind::TriggerOffPeak(p) => off_peak_fields(form, id, p.edge).into_any(),
        NodeKind::TriggerAlarm(p) => alarm_fields(form, id, p).into_any(),
        NodeKind::TriggerManual(p) => manual_fields(form, id, p.value).into_any(),
        NodeKind::FlowEnable(p) => flow_enable_fields(form, id, p).into_any(),
        NodeKind::FlowLabel(p) => flow_label_fields(form, id, p).into_any(),
        NodeKind::BackupRun(p) => backup_run_fields(form, id, p).into_any(),
        NodeKind::MqttPublish(p) => mqtt_fields(form, id, p).into_any(),
        NodeKind::Notify(p) => notify_fields(form, id, p).into_any(),
        NodeKind::Speak(p) => speak_fields(form, id, p).into_any(),
        NodeKind::Ask(p) => ask_fields(form, id, p).into_any(),
        NodeKind::Switch(p) => switch_fields(form, id, p).into_any(),
        NodeKind::TimeBetween(p) => time_fields(form, id, p).into_any(),
        NodeKind::Delay(p) => delay_fields(form, id, p).into_any(),
        NodeKind::Command(p) => command_fields(form, id, p).into_any(),
    }
}

#[cfg(test)]
mod tests;
