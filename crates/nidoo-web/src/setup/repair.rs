//! The repair page: the hub's settings failed validation, so it serves only its setup routes and
//! this page lists what is wrong, section by section. Each section's Fix button opens the form
//! that edits it, below the list; a save restarts the hub and reloads here, and a hub with nothing
//! left to fix comes back running, which sends the browser home.

use leptos::prelude::*;
use nidoo_api::{ConfigProblem, SetupStatus};
use serde_json::Value;

use super::services::basic::{ClimateForm, WeatherForm};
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

/// Whether the page has a form for `section`; any other is fixed in `hub.json`.
pub fn has_form(section: &str) -> bool {
    matches!(
        section,
        "advanced" | "climate" | "location" | "solcast" | "weather"
    )
}

/// A section's name on its card: the translated name when known, else the hub's tag.
fn section_title(lang: Lang, section: &str) -> String {
    let key = match section {
        "advanced" => RepairText::SectionAdvanced,
        "climate" => RepairText::SectionClimate,
        "location" => RepairText::SectionLocation,
        "solcast" => RepairText::SectionSolcast,
        "weather" => RepairText::SectionWeather,
        other => return other.to_owned(),
    };
    repair_text(lang, key).to_owned()
}

/// The advanced editor's text as a JSON object, or why it is not one.
pub fn parse_object(text: &str) -> Result<Value, String> {
    match serde_json::from_str::<Value>(text) {
        Ok(v @ Value::Object(_)) => Ok(v),
        Ok(_) => Err(String::new()),
        Err(e) => Err(e.to_string()),
    }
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
    let open = RwSignal::new(None::<String>);
    let cards = groups
        .into_iter()
        .map(|(section, messages)| {
            let title = section.clone();
            let fix = section.clone();
            view! {
                <li class="svc repair__card" data-section=section.clone()>
                    <div class="repair__head">
                        <h2 class="repair__section">{move || section_title(lang(), &title)}</h2>
                        {has_form(&section)
                            .then(|| {
                                view! {
                                    <button
                                        type="button"
                                        class="btn repair__fix"
                                        on:click=move |_| {
                                            if open.get_untracked().as_deref() != Some(fix.as_str()) {
                                                open.set(Some(fix.clone()));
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
                    {(!has_form(&section))
                        .then(|| view! { <p class="settings__hint">{move || t(RepairText::HubFile)}</p> })}
                </li>
            }
        })
        .collect_view();
    let form = move || {
        open.get().map(|section| {
            let target = REPAIR_PATH.to_owned();
            let body = match section.as_str() {
                "weather" => view! { <WeatherForm applying_target=target /> }.into_any(),
                "climate" => view! { <ClimateForm applying_target=target /> }.into_any(),
                "solcast" => view! { <SolcastForm applying_target=target /> }.into_any(),
                "advanced" => view! { <AdvancedJsonForm applying_target=target /> }.into_any(),
                "location" => {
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
                _ => ().into_any(),
            };
            let title = section.clone();
            view! {
                <section class="repair__form">
                    <h2 class="repair__section">{move || section_title(lang(), &title)}</h2>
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

/// The advanced section as editable JSON. Text that is not a JSON object shows why and sends
/// nothing; a save restarts the hub towards `applying_target`, and a refusal shows the hub's
/// message with its line breaks.
#[component]
pub fn AdvancedJsonForm(applying_target: String) -> impl IntoView {
    let st = use_setup_text();
    let loaded = load_section("advanced");
    move || {
        loaded.get().map(|result| match result {
            Ok(base) => {
                view! { <AdvancedJsonFields base=base applying_target=applying_target.clone() /> }
                    .into_any()
            }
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
fn AdvancedJsonFields(base: Value, applying_target: String) -> impl IntoView {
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
            Err(reason) => {
                let note = format!("{} {reason}", t(RepairText::BadJson));
                failure.set(Some(note.trim_end().to_owned()));
                return;
            }
        };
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
    view! {
        <div class="svc__form">
            <label class="field" for="repair-json">
                <span class="field__caption">{move || t(RepairText::AdvancedHint)}</span>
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
    fn the_editor_takes_only_a_json_object() {
        assert!(parse_object(r#"{"alarm":{}}"#).is_ok());
        assert!(parse_object("{").is_err());
        assert!(parse_object("[]").is_err());
    }
}
