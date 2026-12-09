//! The discovery prefixes: the Home Assistant discovery topics the hub reads, next to the one
//! Zigbee2MQTT reports in `bridge/info`. Shown in the Devices step, so the topic is confirmed
//! during onboarding, and on the Zigbee2MQTT settings page. They live in the advanced section,
//! so a save restarts the hub.

use leptos::prelude::*;
use serde_json::{Value, json};

use super::services::basic::load_note;
use super::services::{load_section, save_section};
use crate::house::House;
use crate::i18n::setup::{SetupText, use_setup_text};

/// The prefixes typed in `text`: split on commas and spaces, `/` trimmed off both ends, empty
/// and repeated entries dropped. `None` when nothing is left or one holds `+` or `#`.
pub fn parse_prefixes(text: &str) -> Option<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.split([',', ' ', '\t', '\n']) {
        let prefix = raw.trim().trim_matches('/');
        if prefix.is_empty() {
            continue;
        }
        if prefix.contains(['+', '#']) {
            return None;
        }
        if !out.iter().any(|p| p == prefix) {
            out.push(prefix.to_owned());
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The prefixes an `advanced` section reply holds.
pub fn stored_prefixes(advanced: &Value) -> Vec<String> {
    advanced["topics"]["discovery_prefixes"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// `advanced` with its discovery prefixes replaced. Every other key travels back unchanged,
/// because a section PUT replaces the whole section.
pub fn with_prefixes(advanced: Value, prefixes: &[String]) -> Value {
    let mut advanced = match advanced {
        Value::Object(_) => advanced,
        _ => json!({}),
    };
    if !advanced["topics"].is_object() {
        advanced["topics"] = json!({});
    }
    advanced["topics"]["discovery_prefixes"] = json!(prefixes);
    advanced
}

/// Zigbee2MQTT's discovery topic when `prefixes` leaves it out: its devices would get no
/// entity. `None` when it is listed or not known.
pub fn z2m_missing(z2m: Option<&str>, prefixes: &[String]) -> Option<String> {
    let topic = z2m?.trim().trim_matches('/');
    (!topic.is_empty() && !prefixes.iter().any(|p| p == topic)).then(|| topic.to_owned())
}

#[component]
fn DiscoveryFields(base: Value, applying_target: String) -> impl IntoView {
    let t = use_setup_text();
    let house = expect_context::<House>();
    let stored = stored_prefixes(&base);
    let text = RwSignal::new(stored.join(", "));
    let saving = RwSignal::new(false);
    let failure = RwSignal::new(None::<String>);
    let parsed = Memo::new(move |_| parse_prefixes(&text.get()));
    let missing = Memo::new(move |_| {
        let list = parsed.get().unwrap_or_default();
        house
            .bridge
            .with(|b| z2m_missing(b.discovery_topic.as_deref(), &list))
    });
    let unchanged = move || parsed.with(|p| p.as_ref() == Some(&stored));
    let save = move |_| {
        let Some(list) = parsed.get_untracked() else {
            return;
        };
        if saving.get_untracked() {
            return;
        }
        let body = with_prefixes(base.clone(), &list);
        saving.set(true);
        failure.set(None);
        let done = save_section("advanced", body, &applying_target);
        leptos::task::spawn_local(async move {
            if let Err(message) = done.await {
                failure.try_set(Some(message));
            }
            saving.try_set(false);
        });
    };
    let add = move |topic: String| {
        text.update(|t| {
            if !t.trim().is_empty() {
                t.push_str(", ");
            }
            t.push_str(&topic);
        });
    };
    view! {
        <div class="svc__form discovery">
            <p class="settings__hint">{move || t(SetupText::DiscoveryLead)}</p>
            <label class="field" for="discovery-prefixes">
                <span class="field__caption">{move || t(SetupText::DiscoveryPrefixes)}</span>
                <input
                    id="discovery-prefixes"
                    class="field__input"
                    type="text"
                    autocomplete="off"
                    spellcheck="false"
                    prop:value=move || text.get()
                    on:input=move |ev| text.set(event_target_value(&ev))
                />
            </label>
            <p class="loc__problem" role="status">
                {move || parsed.with(Option::is_none).then(|| t(SetupText::DiscoveryInvalid))}
            </p>
            {move || match missing.get() {
                Some(topic) => {
                    let line = t(SetupText::DiscoveryZ2mMissing).replace("{topic}", &topic);
                    let label = t(SetupText::DiscoveryAdd).replace("{topic}", &topic);
                    view! {
                        <p class="loc__problem discovery__missing" role="alert">{line}</p>
                        <button
                            type="button"
                            class="btn discovery__add"
                            on:click=move |_| add(topic.clone())
                        >
                            {label}
                        </button>
                    }
                        .into_any()
                }
                None => {
                    house
                        .bridge
                        .with(|b| b.discovery_topic.clone())
                        .map(|topic| {
                            let line = t(SetupText::DiscoveryZ2mListed).replace("{topic}", &topic);
                            view! { <p class="settings__hint discovery__z2m">{line}</p> }
                        })
                        .into_any()
                }
            }}
            <p class="loc__problem" role="alert">{move || failure.get()}</p>
            <div class="loc__actions">
                <button
                    type="button"
                    class="btn btn--primary svc__save discovery__save"
                    prop:disabled=move || {
                        parsed.with(Option::is_none) || unchanged() || saving.get()
                    }
                    on:click=save
                >
                    {move || t(SetupText::Save)}
                </button>
            </div>
        </div>
    }
}

/// The discovery prefixes form. Needs [`House`] in context, for the topic Zigbee2MQTT reports.
#[component]
pub fn DiscoveryForm(applying_target: String) -> impl IntoView {
    let loaded = load_section("advanced");
    load_note(loaded, move |base| {
        view! { <DiscoveryFields base=base applying_target=applying_target.clone() /> }.into_any()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn prefixes_are_split_trimmed_and_deduplicated() {
        assert_eq!(
            parse_prefixes("nidoo, homeassistant"),
            Some(strings(&["nidoo", "homeassistant"]))
        );
        assert_eq!(
            parse_prefixes(" /nidoo/ ,, homeassistant nidoo\ttasmota/discovery "),
            Some(strings(&["nidoo", "homeassistant", "tasmota/discovery"]))
        );
        for bad in ["", " , ", "nidoo, home/#", "home+"] {
            assert_eq!(parse_prefixes(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_prefixes_replace_only_their_key() {
        let advanced = json!({
            "topics": {"discovery_prefixes": ["nidoo"], "ui_prefix": "nidoo/ui"},
            "history_buffer_rows": 10
        });
        assert_eq!(stored_prefixes(&advanced), ["nidoo"]);
        let saved = with_prefixes(advanced, &strings(&["nidoo", "homeassistant"]));
        assert_eq!(
            saved,
            json!({
                "topics": {"discovery_prefixes": ["nidoo", "homeassistant"], "ui_prefix": "nidoo/ui"},
                "history_buffer_rows": 10
            })
        );
        assert_eq!(
            with_prefixes(Value::Null, &strings(&["ha"])),
            json!({"topics": {"discovery_prefixes": ["ha"]}})
        );
        assert!(stored_prefixes(&Value::Null).is_empty());
    }

    #[test]
    fn z2m_topic_is_flagged_only_when_left_out() {
        let both = strings(&["nidoo", "homeassistant"]);
        assert_eq!(z2m_missing(Some("homeassistant"), &both), None);
        assert_eq!(z2m_missing(None, &both), None);
        assert_eq!(
            z2m_missing(Some("homeassistant"), &strings(&["nidoo"])).as_deref(),
            Some("homeassistant")
        );
        assert_eq!(z2m_missing(Some("/zha/"), &both).as_deref(), Some("zha"));
    }
}
