use super::super::template_field::TemplateField;
use super::notify::room_field;
use super::{Form, result_names, word};
use crate::components::glyph::Glyph;
use crate::flow_edit::{add_answer, delete_answer, move_answer};
use crate::i18n::flows::{FlowText, use_flow_text};
use crate::i18n::format::parse_decimal;
use crate::icons;
use leptos::prelude::*;
use nidoo_core::flow::{ASK_MAX_ANSWERS, AskAnswer, NodeKind, is_valid_name};

/// Sets an Ask card's result name from what was typed: empty clears the name and the default
/// that needs it; a name that is not a valid result name is refused and nothing changes (the
/// card shows its own translated message).
pub(super) fn apply_ask_name(p: &mut nidoo_core::flow::AskParams, raw: &str) -> Result<(), String> {
    let name = raw.trim();
    if name.is_empty() {
        p.name = None;
        p.default = None;
        return Ok(());
    }
    if !is_valid_name(name) {
        return Err(format!("{name:?}"));
    }
    p.name = Some(name.to_owned());
    Ok(())
}

/// The comma-separated words typed for an answer: trimmed, empties dropped.
pub(super) fn ask_words(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(super) fn ask_words_text(words: &[String]) -> String {
    words.join(", ")
}

pub(super) fn ask_update(
    form: Form,
    id: &str,
    change: impl FnOnce(&mut nidoo_core::flow::AskParams),
) {
    form.update(id, |n| {
        if let NodeKind::Ask(ref mut p) = n.kind {
            change(p);
        }
    });
}

pub(super) fn answer_row(
    form: Form,
    id: String,
    index: usize,
    count: usize,
    bump: Callback<usize>,
) -> impl IntoView {
    let t = use_flow_text();
    let (label, words) = form
        .editor
        .draft
        .with_untracked(|f| match f.node(&id).map(|n| &n.kind) {
            Some(NodeKind::Ask(p)) => p
                .answers
                .get(index)
                .map(|a| (a.label.clone(), ask_words_text(&a.words))),
            _ => None,
        })
        .unwrap_or_default();
    let label_id = id.clone();
    let on_label = move |ev: web_sys::Event| {
        let value = event_target_value(&ev);
        ask_update(form, &label_id, |p| {
            if let Some(a) = p.answers.get_mut(index) {
                a.label = value.trim().to_owned();
            }
        });
    };
    let words_id = id.clone();
    let on_words = move |ev: web_sys::Event| {
        let value = event_target_value(&ev);
        ask_update(form, &words_id, |p| {
            if let Some(a) = p.answers.get_mut(index) {
                a.words = ask_words(&value);
            }
        });
    };
    let up_id = id.clone();
    let up = move |_: web_sys::MouseEvent| {
        form.editor
            .edit(|f| move_answer(f, &up_id, index, index - 1));
        bump.run(0);
    };
    let down_id = id.clone();
    let down = move |_: web_sys::MouseEvent| {
        form.editor
            .edit(|f| move_answer(f, &down_id, index, index + 1));
        bump.run(0);
    };
    let delete_id = id;
    let delete = move |_: web_sys::MouseEvent| {
        let removed = form.editor.edit(|f| delete_answer(f, &delete_id, index));
        bump.run(removed);
    };
    view! {
        <fieldset class="rule-row">
            <legend class="node-editor__label">
                {index + 1}
            </legend>
            <input
                type="text"
                class="field"
                spellcheck="false"
                autocomplete="off"
                prop:value=label
                on:input=on_label
            />
            <label class="node-editor__field">
                <span class="node-editor__label">{move || t(FlowText::AskWordsLabel)}</span>
                <input
                    type="text"
                    class="field"
                    spellcheck="false"
                    autocomplete="off"
                    prop:value=words
                    on:input=on_words
                />
            </label>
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

/// The `ask` editor: the question, the room, one row per answer, then the number it may keep.
pub(super) fn ask_fields(form: Form, id: String, p: nidoo_core::flow::AskParams) -> impl IntoView {
    let t = use_flow_text();
    let draft = form.editor.draft;
    let text_id = id.clone();
    let text_write = Callback::new(move |value: Option<String>| {
        ask_update(form, &text_id, |p| p.text = value.unwrap_or_default());
    });
    let room_id = id.clone();
    let room_write = Callback::new(move |room: Option<String>| {
        ask_update(form, &room_id, |p| p.room = room);
    });
    let results = Signal::from(result_names(draft));
    // Rows are rebuilt when the answers change in number or order, not on every keystroke.
    let version = RwSignal::new(0_u32);
    let bump = Callback::new(move |_: usize| version.update(|v| *v += 1));
    let count = Signal::derive({
        let id = id.clone();
        move || {
            draft.with(|f| match f.node(&id).map(|n| &n.kind) {
                Some(NodeKind::Ask(p)) => p.answers.len(),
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
                .map(|i| answer_row(form, id.clone(), i, n, bump))
                .collect_view()
        }
    };
    let add_id = id.clone();
    let add = move |_: web_sys::MouseEvent| {
        let n = count.get_untracked() + 1;
        let answer = AskAnswer {
            label: n.to_string(),
            words: Vec::new(),
        };
        form.editor.edit(|f| add_answer(f, &add_id, answer));
        bump.run(0);
    };
    let name_error = RwSignal::new(false);
    let has_name = RwSignal::new(p.name.is_some());
    let name_id = id.clone();
    let on_name = move |ev: web_sys::Event| {
        let raw = event_target_value(&ev);
        let mut outcome = Ok(());
        ask_update(form, &name_id, |p| outcome = apply_ask_name(p, &raw));
        name_error.set(outcome.is_err());
        if outcome.is_ok() {
            has_name.set(!raw.trim().is_empty());
        }
    };
    let id_for_default = id.clone();
    let default_id = id;
    let on_default = move |ev: web_sys::Event| {
        let value = event_target_value(&ev);
        ask_update(form, &default_id, |p| {
            p.default = parse_decimal(value.trim());
        });
    };
    let name = p.name.clone().unwrap_or_default();
    // Read from the live draft each time the field is shown, so it never holds a stale value
    // (clearing the name clears the default). Untracked: typing must not rewrite the input.
    let default_now = {
        let id = id_for_default;
        move || {
            draft.with_untracked(|f| match f.node(&id).map(|n| &n.kind) {
                Some(NodeKind::Ask(p)) => p.default.map(|d| d.to_string()).unwrap_or_default(),
                _ => String::new(),
            })
        }
    };
    view! {
        <TemplateField
            label=word(FlowText::AskTextLabel)
            results=results
            initial=p.text
            placeholder=word(FlowText::DefaultAskText)
            optional=false
            write=text_write
        />
        {room_field(p.room, room_write)}
        <div class="node-editor__field">
            <span class="node-editor__label">{move || t(FlowText::AskAnswersLabel)}</span>
            {rows}
            <Show when=move || { count.get() < ASK_MAX_ANSWERS }>
                <button type="button" class="btn btn--ghost" on:click=add.clone()>
                    {move || format!("+ {}", t(FlowText::AskAddAnswer))}
                </button>
            </Show>
        </div>
        <label class="node-editor__field">
            <span class="node-editor__label">{move || t(FlowText::AskNameLabel)}</span>
            <input
                type="text"
                class="field"
                spellcheck="false"
                autocomplete="off"
                prop:value=name
                on:input=on_name
            />
            <Show when=move || name_error.get()>
                <span class="node-editor__error">{move || t(FlowText::MathNameInvalid)}</span>
            </Show>
        </label>
        <Show when=move || has_name.get()>
            <label class="node-editor__field">
                <span class="node-editor__label">{move || t(FlowText::AskDefaultLabel)}</span>
                <input
                    type="number"
                    step="any"
                    class="field"
                    prop:value=default_now.clone()
                    on:input=on_default.clone()
                />
            </label>
        </Show>
    }
}
