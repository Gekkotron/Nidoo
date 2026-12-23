//! Settings → System: which clients still connect with the hub's own broker login, and the change
//! of the hub's password that closes that login to everyone else.

use crate::components::state::EmptyState;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use leptos::prelude::*;
use leptos::task::spawn_local;
use nidoo_api::BrokerView;

use crate::api::setup::{cancel_rotation, get_broker, rotate_broker};
use crate::i18n::format::{ago, date_time, local_date_time};
use crate::i18n::{BrokerText, use_broker_text, use_lang};

/// How often the view is fetched again while a password change waits for the broker.
const POLL_MS: u32 = 5_000;

const LOG_DEST: &str = "log_dest topic";
const RESTART_BROKER: &str = "docker compose restart mosquitto";
const RELOAD_BROKER: &str = "docker compose kill -s HUP mosquitto";
const BUNDLED_FILE: &str = "data/bundled.json";

fn now_secs() -> i64 {
    (js_sys::Date::now() / 1000.0) as i64
}

/// The panel. It hides itself unless the hub uses the bundled broker, and fetches its own data on
/// mount.
#[component]
pub fn BrokerLogins() -> impl IntoView {
    let t = use_broker_text();
    let lang = use_lang();
    let data = RwSignal::new(None::<BrokerView>);
    let problem = RwSignal::new(None::<String>);
    let confirming = RwSignal::new(false);
    let busy = RwSignal::new(false);

    let reload = move || {
        spawn_local(async move {
            match get_broker().await {
                Ok(v) => {
                    problem.try_set(None);
                    data.try_set(Some(v));
                }
                Err(e) => {
                    problem.try_set(Some(e.error));
                }
            }
        });
    };
    reload();

    let stop = Arc::new(AtomicBool::new(false));
    {
        let stop = stop.clone();
        spawn_local(async move {
            loop {
                gloo_timers::future::TimeoutFuture::new(POLL_MS).await;
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let pending = data
                    .try_with_untracked(|v| v.as_ref().is_some_and(|v| v.rotation.is_some()))
                    .unwrap_or(false);
                if pending {
                    reload();
                }
            }
        });
    }
    on_cleanup(move || stop.store(true, Ordering::Relaxed));

    let change = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        spawn_local(async move {
            match rotate_broker().await {
                Ok(v) => {
                    problem.try_set(None);
                    data.try_set(Some(v));
                }
                Err(e) => {
                    problem.try_set(Some(e.error));
                }
            }
            confirming.try_set(false);
            busy.try_set(false);
        });
    };
    let cancel = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        spawn_local(async move {
            match cancel_rotation().await {
                Ok(v) => {
                    problem.try_set(None);
                    data.try_set(Some(v));
                }
                Err(e) => {
                    problem.try_set(Some(e.error));
                }
            }
            busy.try_set(false);
        });
    };

    let bundled = move || data.with(|v| v.as_ref().is_some_and(|v| v.bundled));
    let log_seen = move || data.with(|v| v.as_ref().is_some_and(|v| v.log_seen));
    let pending = move || data.with(|v| v.as_ref().is_some_and(|v| v.rotation.is_some()));

    let clients = move || {
        let Some(v) = data.get() else {
            return ().into_any();
        };
        if v.shared.is_empty() {
            return view! { <EmptyState title=move || t(BrokerText::NoSharedClients) /> }
                .into_any();
        }
        let now = now_secs();
        let rows = v
            .shared
            .iter()
            .map(|c| {
                let seen = ago(lang(), now.saturating_sub(c.seen).max(0) as u64);
                view! {
                    <li class="broker__client">
                        {format!("{} · {} · {seen}", c.client_id, c.address)}
                    </li>
                }
            })
            .collect_view();
        view! {
            <p class="system__hint">{t(BrokerText::SharedClients)}</p>
            <ul class="broker__clients">{rows}</ul>
        }
        .into_any()
    };

    let reconnect = move || {
        let since = data.with(|v| v.as_ref().and_then(|v| v.watching_since));
        match since {
            Some(s) => view! {
                <p class="system__hint">
                    {t(BrokerText::ReconnectBefore)}
                    " "
                    {date_time(lang(), local_date_time(s.max(0) as u64))}
                    " "
                    {t(BrokerText::ReconnectMid)}
                    " "
                    <code>{RESTART_BROKER}</code>
                    " "
                    {t(BrokerText::ReconnectAfter)}
                </p>
            }
            .into_any(),
            None => view! {
                <p class="system__hint">
                    {t(BrokerText::ReconnectEarlier)}
                    " "
                    <code>{RESTART_BROKER}</code>
                    " "
                    {t(BrokerText::ReconnectAfter)}
                </p>
            }
            .into_any(),
        }
    };

    let logins = move || data.with(|v| v.as_ref().map(|v| v.logins.join(", ")).unwrap_or_default());

    view! {
        <Show when=bundled>
            <section class="broker">
                <h2 class="broker__title">{move || t(BrokerText::Title)}</h2>
                {move || {
                    (!log_seen())
                        .then(|| {
                            view! {
                                <p class="system__hint">
                                    {t(BrokerText::NoLogBefore)}
                                    " "
                                    <code>{LOG_DEST}</code>
                                    " "
                                    {t(BrokerText::NoLogAfter)}
                                </p>
                            }
                        })
                }}
                {move || (log_seen()).then(clients)}
                {reconnect}
                <p class="system__hint">
                    {move || t(BrokerText::LoginsBefore)}
                    " "
                    <code>{BUNDLED_FILE}</code>
                    " "
                    {move || t(BrokerText::LoginsAfter)}
                    " "
                    {logins}
                </p>
                {move || {
                    if pending() {
                        view! {
                            <p class="system__hint">
                                {t(BrokerText::ReloadBefore)}
                                " "
                                <code>{RELOAD_BROKER}</code>
                                " "
                                {t(BrokerText::ReloadAfter)}
                            </p>
                            <div class="broker__actions">
                                <button
                                    type="button"
                                    class="btn broker__cancel"
                                    prop:disabled={move || busy.get()}
                                    on:click=cancel
                                >
                                    {t(BrokerText::Cancel)}
                                </button>
                            </div>
                        }
                            .into_any()
                    } else if confirming.get() {
                        view! {
                            <p class="system__hint">{t(BrokerText::ConfirmChange)}</p>
                            <div class="broker__actions">
                                <button
                                    type="button"
                                    class="btn broker__confirm"
                                    prop:disabled={move || busy.get()}
                                    on:click=change
                                >
                                    {t(BrokerText::ConfirmYes)}
                                </button>
                                <button
                                    type="button"
                                    class="btn broker__keep"
                                    on:click=move |_| confirming.set(false)
                                >
                                    {t(BrokerText::ConfirmNo)}
                                </button>
                            </div>
                        }
                            .into_any()
                    } else {
                        view! {
                            <div class="broker__actions">
                                <button
                                    type="button"
                                    class="btn broker__change"
                                    on:click=move |_| confirming.set(true)
                                >
                                    {t(BrokerText::Change)}
                                </button>
                            </div>
                        }
                            .into_any()
                    }
                }}
                {move || {
                    problem
                        .get()
                        .map(|e| view! { <p class="broker__problem" role="alert">{e}</p> })
                }}
            </section>
        </Show>
    }
}
