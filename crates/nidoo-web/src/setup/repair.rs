//! The repair page: the hub's settings failed validation, so it serves only its setup routes and
//! this page lists what is wrong, section by section. Each section's Fix button opens the form
//! that edits it, below the list; a save restarts the hub and reloads here, and a hub with nothing
//! left to fix comes back running, which sends the browser home. A section whose problems no form
//! reaches (advanced, climate) opens as JSON.

use leptos::prelude::*;
use nidoo_api::{ConfigProblem, SetupStatus};
use serde_json::Value;

use super::services::basic::WeatherForm;
use super::services::keys::SolcastForm;
use super::services::{load_section, save_section};
use super::welcome::LocationForm;
use super::{Applying, SetupState};
use crate::i18n::Lang;
use crate::i18n::repair::{RepairText, repair_text, use_repair_text};
use crate::i18n::setup::{SetupText, use_setup_text};
use crate::i18n::use_lang;

/// The page's own path, which every save reloads into.
pub const REPAIR_PATH: &str = "/repair";

/// The problems grouped by section, sections in the order they first appear.
pub fn group_problems(problems: &[ConfigProblem]) -> Vec<(String, Vec<String>)> {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for p in problems {
        match groups.iter_mut().find(|(section, _)| *section == p.section) {
            Some((_, messages)) => messages.push(p.message.clone()),
            None => groups.push((p.section.clone(), vec![p.message.clone()])),
        }
    }
    groups
}

/// What edits a section on this page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Editor {
    Weather,
    Solcast,
    Location,
    /// The section as JSON, with this hint above the text.
    Json(RepairText),
}

/// A section the page has a form for.
#[derive(Debug, PartialEq, Eq)]
struct Section {
    /// The hub's tag, as in [`ConfigProblem::section`].
    tag: &'static str,
    title: RepairText,
    editor: Editor,
}

/// Every section the page can fix; any other is fixed in `hub.json`.
const SECTIONS: &[Section] = &[
    Section {
        tag: "advanced",
        title: RepairText::SectionAdvanced,
        editor: Editor::Json(RepairText::AdvancedHint),
    },
    // Both climate problems are about the prefix, which the Services step's form does not show.
    Section {
        tag: "climate",
        title: RepairText::SectionClimate,
        editor: Editor::Json(RepairText::ClimateHint),
    },
    Section {
        tag: "location",
        title: RepairText::SectionLocation,
        editor: Editor::Location,
    },
    Section {
        tag: "solcast",
        title: RepairText::SectionSolcast,
        editor: Editor::Solcast,
    },
    Section {
        tag: "weather",
        title: RepairText::SectionWeather,
        editor: Editor::Weather,
    },
];

fn section(tag: &str) -> Option<&'static Section> {
    SECTIONS.iter().find(|s| s.tag == tag)
}

/// Whether the page has a form for `section`; any other is fixed in `hub.json`.
pub fn has_form(section_tag: &str) -> bool {
    section(section_tag).is_some()
}

/// A section's name on its card: the translated name when known, else the hub's tag.
fn section_title(lang: Lang, tag: &str) -> String {
    section(tag).map_or_else(|| tag.to_owned(), |s| repair_text(lang, s.title).to_owned())
}

/// Why the JSON editor's text is not a JSON object.
#[derive(Debug, PartialEq, Eq)]
pub enum JsonError {
    /// Not JSON at all: the parser's reason.
    Syntax(String),
    /// Valid JSON, but not an object.
    NotObject,
}

/// The JSON editor's text as a JSON object, or why it is not one.
pub fn parse_object(text: &str) -> Result<Value, JsonError> {
    match serde_json::from_str::<Value>(text) {
        Ok(v @ Value::Object(_)) => Ok(v),
        Ok(_) => Err(JsonError::NotObject),
        Err(e) => Err(JsonError::Syntax(e.to_string())),
    }
}

/// The top-level keys `edited` has that `loaded` lacks, then those it lost, each sorted. The hub
/// ignores an unknown key and fills a missing one with its default, so either would silently
/// reset a value: a misspelt key must be caught here.
pub fn key_changes(loaded: &Value, edited: &Value) -> (Vec<String>, Vec<String>) {
    let keys = |v: &Value| -> Vec<String> {
        let mut keys: Vec<String> = v
            .as_object()
            .map(|o| o.keys().cloned().collect())
            .unwrap_or_default();
        keys.sort();
        keys
    };
    let (before, after) = (keys(loaded), keys(edited));
    let unknown = after.iter().filter(|k| !before.contains(k)).cloned();
    let missing = before.iter().filter(|k| !after.contains(k)).cloned();
    (unknown.collect(), missing.collect())
}

/// The repair page. Reads the problems from [`SetupState`] and needs [`Applying`] in context;
/// it calls only the routes a hub in repair mode serves.
#[component]
pub fn RepairScreen() -> impl IntoView {
    let t = use_repair_text();
    let lang = use_lang();
    let applying = expect_context::<Applying>();
    let status = use_context::<SetupState>().and_then(|s| s.0.get_untracked());
    let location = status.as_ref().and_then(|s| s.location.clone());
    let groups = status
        .map(|s| group_problems(&s.problems))
        .unwrap_or_default();
    let open = RwSignal::new(None::<&'static Section>);
    let cards = groups
        .into_iter()
        .map(|(tag, messages)| {
            let title = tag.clone();
            let entry = section(&tag);
            view! {
                <li class="svc repair__card" data-section=tag.clone()>
                    <div class="repair__head">
                        <h2 class="repair__section">{move || section_title(lang(), &title)}</h2>
                        {entry
                            .map(|entry| {
                                view! {
                                    <button
                                        type="button"
                                        class="btn repair__fix"
                                        aria-label=move || {
                                            t(RepairText::FixSection)
                                                .replace("{section}", repair_text(lang(), entry.title))
                                        }
                                        on:click=move |_| {
                                            if open.get_untracked().map(|o| o.tag) != Some(entry.tag) {
                                                open.set(Some(entry));
                                            }
                                        }
                                    >
                                        {move || t(RepairText::Fix)}
                                    </button>
                                }
                            })}
                    </div>
                    <ul class="repair__problems">
                        {messages.into_iter().map(|m| view! { <li>{m}</li> }).collect_view()}
                    </ul>
                    {entry
                        .is_none()
                        .then(|| view! { <p class="settings__hint">{move || t(RepairText::HubFile)}</p> })}
                </li>
            }
        })
        .collect_view();
    let form = move || {
        open.get().map(|entry| {
            let target = REPAIR_PATH.to_owned();
            let body = match entry.editor {
                Editor::Weather => view! { <WeatherForm applying_target=target /> }.into_any(),
                Editor::Solcast => view! { <SolcastForm applying_target=target /> }.into_any(),
                Editor::Json(hint) => {
                    view! { <JsonSectionForm section=entry.tag hint=hint applying_target=target /> }
                        .into_any()
                }
                Editor::Location => {
                    // An accepted location restarts the hub; a reply that does not still
                    // reloads here, so the page shows what the hub now says.
                    let on_saved = move |_: SetupStatus| applying.start(REPAIR_PATH);
                    view! {
                        <LocationForm
                            initial=location.clone()
                            applying_target=target
                            on_saved=on_saved
                        />
                    }
                    .into_any()
                }
            };
            view! {
                <section class="repair__form" data-section=entry.tag>
                    <h2 class="repair__section">{move || repair_text(lang(), entry.title)}</h2>
                    {body}
                </section>
            }
        })
    };
    view! {
        <div class="setup repair">
            <h1 class="setup__title">{move || t(RepairText::Title)}</h1>
            <p class="setup__lead">{move || t(RepairText::Lead)}</p>
            <ul class="svc__list repair__list">{cards}</ul>
            {form}
        </div>
    }
}

/// A settings section as editable JSON, for the sections whose problems no form reaches. Text
/// that is not a JSON object, or whose top-level keys differ from the loaded ones, shows why and
/// sends nothing; a save restarts the hub towards `applying_target`, and a refusal shows the
/// hub's message with its line breaks.
#[component]
pub fn JsonSectionForm(
    /// The settings section, as in `/api/v1/settings/{section}`.
    section: &'static str,
    /// The line above the text, saying what the section holds.
    hint: RepairText,
    applying_target: String,
) -> impl IntoView {
    let st = use_setup_text();
    let loaded = load_section(section);
    move || {
        loaded.get().map(|result| match result {
            Ok(base) => view! {
                <JsonSectionFields
                    section=section
                    hint=hint
                    base=base
                    applying_target=applying_target.clone()
                />
            }
            .into_any(),
            Err(e) => view! {
                <p class="settings__empty" role="alert">
                    {format!("{} {e}", st(SetupText::LoadFailed))}
                </p>
            }
            .into_any(),
        })
    }
}

#[component]
fn JsonSectionFields(
    section: &'static str,
    hint: RepairText,
    base: Value,
    applying_target: String,
) -> impl IntoView {
    let t = use_repair_text();
    let st = use_setup_text();
    let text = RwSignal::new(serde_json::to_string_pretty(&base).unwrap_or_default());
    let saving = RwSignal::new(false);
    let failure = RwSignal::new(None::<String>);
    let save = move |_| {
        if saving.get_untracked() {
            return;
        }
        let body = match parse_object(&text.get_untracked()) {
            Ok(body) => body,
            Err(e) => {
                let reason = match e {
                    JsonError::Syntax(reason) => reason,
                    JsonError::NotObject => t(RepairText::NotAnObject).to_owned(),
                };
                failure.set(Some(format!("{} {reason}", t(RepairText::BadJson))));
                return;
            }
        };
        let (unknown, missing) = key_changes(&base, &body);
        if !unknown.is_empty() || !missing.is_empty() {
            let lines = [
                (RepairText::UnknownKeys, unknown),
                (RepairText::MissingKeys, missing),
            ];
            let note = lines
                .into_iter()
                .filter(|(_, keys)| !keys.is_empty())
                .map(|(k, keys)| format!("{} {}", t(k), keys.join(", ")))
                .collect::<Vec<_>>()
                .join("\n");
            failure.set(Some(note));
            return;
        }
        saving.set(true);
        failure.set(None);
        let done = save_section(section, body, &applying_target);
        leptos::task::spawn_local(async move {
            if let Err(message) = done.await {
                failure.try_set(Some(message));
            }
            saving.try_set(false);
        });
    };
    view! {
        <div class="svc__form">
            <label class="field" for="repair-json">
                <span class="field__caption">{move || t(hint)}</span>
                <textarea
                    id="repair-json"
                    class="field__input repair__json"
                    rows="16"
                    spellcheck="false"
                    prop:value=move || text.get()
                    on:input=move |ev| text.set(event_target_value(&ev))
                ></textarea>
            </label>
            <p class="loc__problem repair__error" role="alert">{move || failure.get()}</p>
            <div class="loc__actions">
                <button
                    type="button"
                    class="btn btn--primary repair__save"
                    prop:disabled=move || saving.get()
                    on:click=save
                >
                    {move || st(SetupText::Save)}
                </button>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(section: &str, message: &str) -> ConfigProblem {
        ConfigProblem {
            section: section.into(),
            message: message.into(),
        }
    }

    #[test]
    fn problems_group_by_section_in_first_seen_order() {
        let groups = group_problems(&[
            problem("weather", "a"),
            problem("advanced", "b"),
            problem("weather", "c"),
        ]);
        assert_eq!(
            groups,
            vec![
                ("weather".to_owned(), vec!["a".to_owned(), "c".to_owned()]),
                ("advanced".to_owned(), vec!["b".to_owned()]),
            ]
        );
    }

    #[test]
    fn only_known_sections_have_a_form() {
        for s in ["advanced", "climate", "location", "solcast", "weather"] {
            assert!(has_form(s), "{s}");
        }
        assert!(!has_form("hub_file"));
    }

    #[test]
    fn every_section_is_listed_once() {
        for (i, s) in SECTIONS.iter().enumerate() {
            assert!(
                SECTIONS[i + 1..].iter().all(|o| o.tag != s.tag),
                "{}",
                s.tag
            );
        }
    }

    #[test]
    fn the_editor_takes_only_a_json_object() {
        assert!(parse_object(r#"{"alarm":{}}"#).is_ok());
        assert!(matches!(parse_object("{"), Err(JsonError::Syntax(r)) if !r.is_empty()));
        assert_eq!(parse_object("[]"), Err(JsonError::NotObject));
    }

    #[test]
    fn key_changes_name_added_and_lost_keys() {
        let loaded = serde_json::json!({"alarm": {}, "topics": {}, "watchdog": {}});
        let same = serde_json::json!({"watchdog": {"x": 1}, "alarm": {}, "topics": {}});
        assert_eq!(key_changes(&loaded, &same), (vec![], vec![]));
        let typo = serde_json::json!({"alram": {}, "topics": {}, "watchdog": {}});
        assert_eq!(
            key_changes(&loaded, &typo),
            (vec!["alram".to_owned()], vec!["alarm".to_owned()])
        );
    }
}
