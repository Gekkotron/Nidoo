use crate::i18n::flows::{FlowText, flow_text, invalid_json};
use crate::i18n::format::parse_decimal;
use crate::i18n::use_lang;
use leptos::prelude::*;

/// A text field whose value is a JSON scalar. The user types raw JSON (`true`, `21.5`, `"ON"`);
/// `None` means absent (an empty textbox clears an optional field). On a parse error the field
/// shows a hint and does not touch `write`.
pub(super) fn json_text(initial: &serde_json::Value) -> String {
    match initial {
        serde_json::Value::String(s) => format!("\"{s}\""),
        other => other.to_string(),
    }
}

/// What is wrong with a JSON field: empty while required (our text) or the parser's message
/// (shown as received).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum JsonProblem {
    Required,
    Parse(String),
}

/// What a JSON field's text means: JSON, or a number typed with a decimal comma ("21,5"). The
/// parser's message comes back as the error.
pub(super) fn parse_json_input(text: &str) -> Result<serde_json::Value, String> {
    serde_json::from_str::<serde_json::Value>(text).or_else(|e| {
        parse_decimal(text)
            .map(serde_json::Value::from)
            .ok_or_else(|| e.to_string())
    })
}

#[component]
pub(super) fn JsonField(
    label: Signal<String>,
    initial: serde_json::Value,
    optional: bool,
    write: Callback<Option<serde_json::Value>>,
) -> impl IntoView {
    let lang = use_lang();
    let raw = RwSignal::new(json_text(&initial));
    let error = RwSignal::new(None::<JsonProblem>);
    let on_input = move |ev: web_sys::Event| {
        let text = event_target_value(&ev);
        raw.set(text.clone());
        let trimmed = text.trim();
        if trimmed.is_empty() {
            if optional {
                error.set(None);
                write.run(None);
            } else {
                error.set(Some(JsonProblem::Required));
            }
            return;
        }
        match parse_json_input(trimmed) {
            Ok(value) => {
                error.set(None);
                write.run(Some(value));
            }
            Err(e) => error.set(Some(JsonProblem::Parse(e))),
        }
    };
    view! {
        <label class="node-editor__field">
            <span class="node-editor__label">{move || label.get()}</span>
            <input
                type="text"
                class="field"
                spellcheck="false"
                autocomplete="off"
                prop:value=move || raw.get()
                on:input=on_input
                aria-invalid=move || error.with(|e| e.is_some()).then_some("true")
            />
            {move || error.get().map(|e| view! {
                <span class="node-editor__error">
                    {match e {
                        JsonProblem::Required => flow_text(lang(), FlowText::Required).to_owned(),
                        JsonProblem::Parse(message) => invalid_json(lang(), &message),
                    }}
                </span>
            })}
        </label>
    }
}

#[component]
pub(super) fn TextField(
    label: Signal<String>,
    initial: String,
    placeholder: Signal<String>,
    optional: bool,
    write: Callback<Option<String>>,
) -> impl IntoView {
    let raw = RwSignal::new(initial);
    let on_input = move |ev: web_sys::Event| {
        let text = event_target_value(&ev);
        raw.set(text.clone());
        let trimmed = text.trim();
        if trimmed.is_empty() {
            if optional {
                write.run(None);
            }
        } else {
            write.run(Some(trimmed.to_owned()));
        }
    };
    view! {
        <label class="node-editor__field">
            <span class="node-editor__label">{move || label.get()}</span>
            <input
                type="text"
                class="field"
                placeholder=move || placeholder.get()
                spellcheck="false"
                autocomplete="off"
                prop:value=move || raw.get()
                on:input=on_input
            />
        </label>
    }
}

/// An optional number bound of a state trigger ("Above", "Below"); a blank box clears it and a
/// typo keeps the saved value.
#[component]
pub(super) fn BoundField(
    label: FlowText,
    value: Signal<Option<f64>>,
    write: Callback<Option<f64>>,
) -> impl IntoView {
    let lang = use_lang();
    view! {
        <label class="node-editor__field">
            <span class="node-editor__label">{move || flow_text(lang(), label)}</span>
            <input
                type="number"
                class="field"
                step="any"
                prop:value=move || value.get().map(|n| n.to_string()).unwrap_or_default()
                on:change=move |ev| {
                    let input = event_target::<web_sys::HtmlInputElement>(&ev);
                    let bad_input = !input.check_validity();
                    match crate::if_value::number_pick(&input.value(), bad_input) {
                        Some(Some(v)) => write.run(v.as_f64()),
                        Some(None) => write.run(None),
                        None => {}
                    }
                }
            />
        </label>
    }
}
