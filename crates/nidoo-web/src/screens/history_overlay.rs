//! The `/history?period=…&id=…` page: several entities' history on one time axis, with a
//! sensor picker and the period bar above the chart.

use chrono::NaiveDate;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::NavigateOptions;
use leptos_router::hooks::{use_navigate, use_query_map};
use nidoo_api::HistoryExtent;

use crate::api::history::fetch_extent;
use crate::components::history_chart::ChartWindow;
use crate::components::history_chart::window::local_today;
use crate::components::overlay_chart::OverlayChart;
use crate::components::period_bar::PeriodBar;
use crate::entity_picker::{EntityPickListField, Keep};
use crate::history_overlay::{MAX_IDS, chartable, diagnostic_ok, overlay_path, parse_ids};
use crate::history_period::{PeriodState, parse_date, parse_state};
use crate::i18n::history::{HistoryText, history_text};
use crate::i18n::{Key, text, use_lang};
use crate::screens::history_detail::{chart_window, without_compare};

#[component]
pub fn HistoryOverlayScreen() -> impl IntoView {
    let query = use_query_map();
    let navigate = use_navigate();
    let lang = use_lang();

    let ids = Memo::new(move |_| {
        let values = query.read().get_all("id").unwrap_or_default();
        parse_ids(&values)
    });
    let state = Memo::new(move |_| {
        let q = query.read();
        PeriodState {
            vs: None,
            show: None,
            ..parse_state(|k| q.get(k))
        }
    });

    // One extent per picked entity: the hub's today from any reply, the earliest first day.
    let extents = RwSignal::new(Vec::<HistoryExtent>::new());
    Effect::new(move |_| {
        let asked = ids.get();
        extents.set(Vec::new());
        for id in asked.clone() {
            let asked = asked.clone();
            spawn_local(async move {
                if let Ok(e) = fetch_extent(&id).await
                    && ids.try_get_untracked().is_some_and(|cur| cur == asked)
                {
                    extents.try_update(|all| all.push(e));
                }
            });
        }
    });
    let hub_today =
        Memo::new(move |_| extents.with(|all| all.iter().find_map(|e| parse_date(&e.today))));
    let first: Memo<Option<NaiveDate>> = Memo::new(move |_| {
        extents.with(|all| {
            all.iter()
                .filter_map(|e| e.first_date.as_deref().and_then(parse_date))
                .min()
        })
    });
    let today = Memo::new(move |_| {
        hub_today
            .get()
            .unwrap_or_else(|| local_today((crate::energy::now_ms() / 1000) as i64))
    });
    let ready = Signal::derive(move || ids.with(Vec::is_empty) || !extents.with(Vec::is_empty));
    let window: Signal<ChartWindow> =
        Signal::derive(move || without_compare(chart_window(&state.get(), today.get())));

    let go = {
        let navigate = navigate.clone();
        move |path: String| {
            navigate(
                &path,
                NavigateOptions {
                    replace: true,
                    ..Default::default()
                },
            );
        }
    };
    let on_period = {
        let go = go.clone();
        Callback::new(move |s: PeriodState| go(overlay_path(&ids.get_untracked(), &s)))
    };
    let on_pick = Callback::new(move |picked: Vec<String>| {
        go(overlay_path(&parse_ids(&picked), &state.get_untracked()));
    });
    let pool: Keep = std::sync::Arc::new(chartable);
    let diag: Keep = std::sync::Arc::new(diagnostic_ok);

    view! {
        <div class="sheet history-overlay">
            <header class="sheet__header">
                <h1 class="sheet__title">{move || text(lang(), Key::History)}</h1>
            </header>
            <section class="sheet__panel history-overlay__controls">
                <EntityPickListField
                    label=Signal::derive(move || history_text(lang(), HistoryText::Sensors).to_owned())
                    value=Signal::derive(move || ids.get())
                    on_change=on_pick
                    pool=Some(pool)
                    diagnostic_ok=Some(diag)
                    class=Some("history-overlay__picker".to_owned())
                />
                <Show when=move || ids.with(|v| v.len() >= MAX_IDS)>
                    <p class="history-overlay__note">
                        {move || history_text(lang(), HistoryText::OverlayMax)}
                    </p>
                </Show>
                <PeriodBar
                    state=state
                    today=today
                    first=first
                    on_change=on_period
                    compare_allowed=false
                    ready=ready
                />
            </section>
            {move || {
                if ids.with(Vec::is_empty) {
                    view! {
                        <p class="history-overlay__empty">
                            {move || history_text(lang(), HistoryText::OverlayEmpty)}
                        </p>
                    }.into_any()
                } else {
                    view! { <OverlayChart ids=Signal::derive(move || ids.get()) window=window /> }.into_any()
                }
            }}
        </div>
    }
}
