//! Settings → Assistant → Shortcuts (`/settings/assistant-shortcuts`): the phrases the assistant
//! learned, one tab per language, with add and delete.

use crate::components::state::{EmptyState, ErrorLine};
use chrono::Datelike;
use leptos::prelude::*;
use leptos::task::spawn_local;
use nidoo_assist::view::{AssistShortcut, TeachShortcut};
use nidoo_core::flow::Lang as CoreLang;

use crate::api::assist::{forget, get_shortcuts, teach};
use crate::components::confirm::ConfirmBar;
use crate::i18n::format::local_date_time;
use crate::i18n::security::day_heading;
use crate::i18n::{
    AssistantText, Key, Lang, ShortcutsText as T, assistant_text, language_name, shortcuts_text,
    use_lang, use_text,
};

/// The shortcuts taught in `lang`, in the order given (the hub sends the newest first).
pub fn in_tab(all: &[AssistShortcut], lang: CoreLang) -> Vec<AssistShortcut> {
    all.iter().filter(|s| s.lang == lang).cloned().collect()
}

/// The two tabs, the screen's language first.
fn tab_order(screen: Lang) -> [Lang; 2] {
    match screen {
        Lang::Fr => [Lang::Fr, Lang::En],
        Lang::En => [Lang::En, Lang::Fr],
    }
}

/// The short date a shortcut was taught on: "Oct 5", or with the year when it is not this one.
fn date_label(lang: Lang, at: u64, now: u64) -> String {
    let day = local_date_time(at).date();
    day_heading(
        lang,
        day.year(),
        day.month() as u8,
        day.day() as u8,
        local_date_time(now).year(),
    )
}

#[component]
pub fn AssistShortcutsPage() -> impl IntoView {
    let lang = use_lang();
    let t = move |k| shortcuts_text(lang(), k);
    let at = move |k| assistant_text(lang(), k);
    let word = use_text();
    let rev = use_context::<crate::house::House>().map(|h| h.assist_shortcuts_rev);

    let shortcuts = RwSignal::new(Vec::<AssistShortcut>::new());
    // None while loading, then whether the load worked.
    let loaded = RwSignal::new(None::<bool>);
    let chosen = RwSignal::new(None::<Lang>);
    let tab = move || chosen.get().unwrap_or_else(lang);
    let rows = Memo::new(move |_| shortcuts.with(|all| in_tab(all, tab().core())));

    let load = move || {
        spawn_local(async move {
            match get_shortcuts().await {
                Ok(list) => {
                    let _ = shortcuts.try_set(list.shortcuts);
                    let _ = loaded.try_set(Some(true));
                }
                Err(_) => {
                    let _ = loaded.try_set(Some(false));
                }
            }
        });
    };
    // Fetched again when the hub says the list changed (and on each reconnect).
    Effect::new(move |_| {
        if let Some(rev) = rev {
            rev.track();
        }
        load();
    });

    // Delete, with its confirmation.
    let removing = RwSignal::new(None::<String>);
    let remove = move |id: String| {
        spawn_local(async move {
            let _ = removing.try_set(None);
            if forget(&id).await.is_ok() {
                let _ = shortcuts.try_update(|all| all.retain(|s| s.id != id));
            }
            load();
        });
    };

    // The add form.
    let adding = RwSignal::new(false);
    let phrase = RwSignal::new(String::new());
    let means = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let save = move || {
        let (p, m) = (
            phrase.get_untracked().trim().to_owned(),
            means.get_untracked().trim().to_owned(),
        );
        if p.is_empty() || m.is_empty() {
            return;
        }
        let req = TeachShortcut {
            lang: untrack(tab).core(),
            phrase: p,
            means: m,
        };
        spawn_local(async move {
            match teach(&req).await {
                Ok(_) => {
                    let _ = phrase.try_set(String::new());
                    let _ = means.try_set(String::new());
                    let _ = error.try_set(None);
                    let _ = adding.try_set(false);
                    load();
                }
                // The hub's message, as it sent it, in the language of the request.
                Err(err) => {
                    let _ = error.try_set(Some(err.error));
                }
            }
        });
    };

    view! {
        <div class="assist-set">
            <section class="assist-set__card">
                <p class="assist-set__muted">{move || t(T::Intro)}</p>
                <div class="assist-set__tabs" role="tablist" aria-label=move || t(T::Languages)>
                    {move || {
                        tab_order(lang())
                            .into_iter()
                            .map(|l| {
                                let on = move || tab() == l;
                                view! {
                                    <button
                                        type="button"
                                        role="tab"
                                        class=move || if on() { "chip chip--selected assist-set__tab assist-set__tab--on" } else { "chip assist-set__tab" }
                                        aria-selected=move || if on() { "true" } else { "false" }
                                        on:click=move |_| {
                                            chosen.set(Some(l));
                                            removing.set(None);
                                            error.set(None);
                                        }
                                    >
                                        {move || language_name(l.as_str(), lang())}
                                    </button>
                                }
                            })
                            .collect_view()
                    }}
                </div>
                {move || (loaded.get() == Some(false)).then(|| view! {
                    <ErrorLine message=move || t(T::LoadFailed) />
                })}
                {move || (loaded.get() == Some(true) && rows.with(Vec::is_empty)).then(|| view! {
                    <EmptyState title=move || t(T::Empty) />
                })}
                <ul class="assist-set__list assist-shortcuts__list">
                    <For
                        each=move || rows.get()
                        // A re-taught phrase keeps its id but changes `means` and `at`; the screen language
                        // is in the key so the dates follow a language switch.
                        key=move |s| (s.id.clone(), s.means.clone(), s.at, lang().as_str())
                        children=move |s| {
                            let id = s.id.clone();
                            let ask_id = s.id.clone();
                            let yes_id = s.id.clone();
                            let asking = move || removing.with(|r| r.as_deref() == Some(id.as_str()));
                            let date = date_label(lang(), s.at, (js_sys::Date::now() / 1000.0) as u64);
                            view! {
                                <li class="assist-set__item assist-shortcuts__item" data-shortcut=s.id.clone()>
                                    <div class="assist-set__row">
                                        <div class="assist-set__grow">
                                            <span class="assist-shortcuts__phrase">"« " {s.phrase.clone()} " »"</span>
                                            " → "
                                            <span class="assist-shortcuts__means">"« " {s.means.clone()} " »"</span>
                                            <span class="assist-set__muted">" " {date}</span>
                                        </div>
                                        <button
                                            type="button"
                                            class="btn assist-set__btn assist-shortcuts__delete"
                                            on:click=move |_| removing.set(Some(ask_id.clone()))
                                        >
                                            {move || word(Key::Delete)}
                                        </button>
                                    </div>
                                    <Show when=asking>
                                        <ConfirmBar
                                            question=Signal::derive(move || t(T::DeleteQuestion).to_owned())
                                            yes=Signal::derive(move || t(T::DeleteYes).to_owned())
                                            on_yes=Callback::new({
                                                let yes_id = yes_id.clone();
                                                move |()| remove(yes_id.clone())
                                            })
                                            on_cancel=Callback::new(move |()| removing.set(None))
                                        />
                                    </Show>
                                </li>
                            }
                        }
                    />
                </ul>
                <Show
                    when=move || adding.get()
                    fallback=move || view! {
                        <div class="assist-set__row">
                            <button
                                type="button"
                                class="btn assist-set__btn assist-shortcuts__add"
                                on:click=move |_| adding.set(true)
                            >
                                {move || t(T::Add)}
                            </button>
                        </div>
                    }
                >
                    <form
                        class="assist__teach-form assist-shortcuts__form"
                        on:submit=move |ev| {
                            ev.prevent_default();
                            save();
                        }
                    >
                        <label>
                            <span>{move || t(T::PhraseLabel)}</span>
                            <input
                                class="assist__teach-input assist-shortcuts__phrase-input"
                                type="text"
                                autocomplete="off"
                                prop:value=move || phrase.get()
                                on:input=move |ev| phrase.set(event_target_value(&ev))
                            />
                        </label>
                        <label>
                            <span>{move || at(AssistantText::TeachMeans)}</span>
                            <input
                                class="assist__teach-input assist-shortcuts__means-input"
                                type="text"
                                autocomplete="off"
                                prop:value=move || means.get()
                                on:input=move |ev| means.set(event_target_value(&ev))
                            />
                        </label>
                        {move || error.get().map(|message| view! {
                            <p class="assist__teach-error" role="alert">{message}</p>
                        })}
                        <button type="submit" class="assist__teach-save">
                            {move || at(AssistantText::TeachSave)}
                        </button>
                        <button
                            type="button"
                            class="assist__teach-cancel"
                            on:click={move |_| {
                                adding.set(false);
                                error.set(None);
                            }}
                        >
                            {move || at(AssistantText::TeachCancel)}
                        </button>
                    </form>
                </Show>
            </section>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shortcut(id: &str, lang: CoreLang) -> AssistShortcut {
        AssistShortcut {
            id: id.into(),
            lang,
            phrase: format!("phrase {id}"),
            means: "allume la lumière".into(),
            at: 1_800_000_000,
        }
    }

    #[test]
    fn a_tab_keeps_its_language_in_the_hubs_order() {
        let all = [
            shortcut("a", CoreLang::Fr),
            shortcut("b", CoreLang::En),
            shortcut("c", CoreLang::Fr),
        ];
        let fr: Vec<_> = in_tab(&all, CoreLang::Fr)
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(fr, ["a", "c"]);
        let en: Vec<_> = in_tab(&all, CoreLang::En)
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(en, ["b"]);
        assert!(in_tab(&[], CoreLang::En).is_empty());
    }

    #[test]
    fn the_screen_language_comes_first() {
        assert_eq!(tab_order(Lang::Fr), [Lang::Fr, Lang::En]);
        assert_eq!(tab_order(Lang::En), [Lang::En, Lang::Fr]);
    }
}
