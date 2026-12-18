//! The log viewer under Settings → System → Logs: the hub's recent lines, a level filter and a
//! button that copies what is shown.

use leptos::prelude::*;
use leptos::task::spawn_local;
use nidoo_api::{LogEntry, LogLevel, log_line};

use crate::api;
use crate::i18n::format::log_stamp;
use crate::i18n::{SystemText, use_lang, use_system_text};
use crate::screens::settings::CopyButton;

/// The levels the filter offers, with the words on their chips.
const LEVELS: [(LogLevel, SystemText); 4] = [
    (LogLevel::Error, SystemText::LevelError),
    (LogLevel::Warn, SystemText::LevelWarn),
    (LogLevel::Info, SystemText::LevelInfo),
    (LogLevel::Debug, SystemText::LevelDebug),
];

/// The lines as plain text for the clipboard: each one stamped with `stamp(at)` (the hub's
/// milliseconds), newest last.
fn copy_text(entries: &[LogEntry], stamp: impl Fn(u64) -> String) -> String {
    entries
        .iter()
        .map(|e| format!("{} {}", stamp(e.at), log_line(e)))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The log lines, newest at the bottom, under chips that pick the least severe level shown.
#[component]
pub fn LogsPanel() -> impl IntoView {
    let t = use_system_text();
    let lang = use_lang();
    let level = RwSignal::new(LogLevel::Info);
    let entries = RwSignal::new(None::<Vec<LogEntry>>);
    let failed = RwSignal::new(None::<String>);
    // Bumped by every fetch, so a slow answer for a level the user already left is dropped.
    let epoch = RwSignal::new(0u32);
    let load = Callback::new(move |()| {
        let started = epoch.try_update(|e| {
            *e += 1;
            *e
        });
        let asked = level.get_untracked();
        spawn_local(async move {
            let result = api::get_system_logs(asked).await;
            if epoch.try_get_untracked() != started {
                return;
            }
            match result {
                Ok(view) => {
                    failed.try_set(None);
                    entries.try_set(Some(view.entries));
                }
                Err(e) => {
                    failed.try_set(Some(e.error));
                }
            }
        });
    });
    // A new level starts from nothing: lines filtered at the old one must not stay under the new
    // chip, even when its fetch fails.
    Effect::new(move |_| {
        level.track();
        entries.try_set(None);
        failed.try_set(None);
        load.run(());
    });
    let stamp = move |at_ms: u64| log_stamp(lang(), at_ms);
    view! {
        <div class="logs">
            <div class="chips system__chips">
                {LEVELS
                    .iter()
                    .map(|&(l, word)| {
                        view! {
                            <button
                                type="button"
                                class="chip"
                                class:chip--selected=move || level.get() == l
                                aria-pressed=move || (level.get() == l).to_string()
                                on:click=move |_| level.set(l)
                            >
                                {move || t(word)}
                            </button>
                        }
                    })
                    .collect_view()}
                <button type="button" class="chip" on:click=move |_| load.run(())>
                    {move || t(SystemText::Refresh)}
                </button>
                {move || {
                    entries
                        .get()
                        .filter(|list| !list.is_empty())
                        .map(|list| view! { <CopyButton text=copy_text(&list, stamp) /> })
                }}
            </div>
            {move || {
                failed
                    .get()
                    .map(|e| {
                        view! {
                            <p class="home-settings__error">
                                {format!("{}: {e}", t(SystemText::CouldNotLoad))}
                            </p>
                        }
                    })
            }}
            {move || {
                entries
                    .get()
                    .map(|list| {
                        if list.is_empty() {
                            view! { <p class="system__hint">{move || t(SystemText::NoLogs)}</p> }
                                .into_any()
                        } else {
                            view! {
                                <ol class="logs__list">
                                    {list
                                        .into_iter()
                                        .map(|e| {
                                            let class = format!(
                                                "logs__line logs__line--{}",
                                                e.level.as_str(),
                                            );
                                            view! {
                                                <li class=class>
                                                    <span class="logs__when">{stamp(e.at)}</span>
                                                    <span class="logs__text">
                                                        {format!("{}: {}", e.target, e.message)}
                                                    </span>
                                                </li>
                                            }
                                        })
                                        .collect_view()}
                                </ol>
                            }
                                .into_any()
                        }
                    })
            }}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(at: u64, level: LogLevel, message: &str) -> LogEntry {
        LogEntry {
            at,
            level,
            target: "nidoo::mqtt".into(),
            message: message.into(),
        }
    }

    #[test]
    fn copy_text_is_one_stamped_line_per_entry_in_order() {
        let list = [
            entry(1_000, LogLevel::Warn, "link lost"),
            entry(2_500, LogLevel::Error, "gave up"),
        ];
        let text = copy_text(&list, |ms| format!("t{ms}"));
        assert_eq!(
            text,
            "t1000 WARN  nidoo::mqtt: link lost\nt2500 ERROR nidoo::mqtt: gave up"
        );
    }

    #[test]
    fn copy_text_of_nothing_is_empty() {
        assert_eq!(copy_text(&[], |s| s.to_string()), "");
    }
}
