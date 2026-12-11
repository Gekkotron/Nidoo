//! The daily-bars flavor.

use super::super::format::{tooltip_day, tooltip_time};
use super::super::geom::{Bar, daily_bars, slot_index, tooltip_flips};
use super::pointer::{pct, pointer_frac};
use super::series::{VIEW_H, VIEW_W};
use crate::i18n::Lang;
use crate::i18n::history::{counter_legend, kwh, total_line};
use leptos::html;
use leptos::prelude::*;
use nidoo_api::{DailyPer, HistoryDaily, HistoryRange};

/// What a bar's tooltip names: its hour, its day or its month.
pub(super) fn bar_label(lang: Lang, per: DailyPer, t: i64) -> String {
    match per {
        DailyPer::Hour => tooltip_time(lang, HistoryRange::Day, t, t),
        DailyPer::Day => tooltip_day(lang, t),
        DailyPer::Month => tooltip_time(lang, HistoryRange::Year, t, t),
    }
}

pub(super) fn render_bars(
    lang: Lang,
    d: HistoryDaily,
    range: HistoryRange,
    per: DailyPer,
) -> impl IntoView {
    let bars = daily_bars(&d.days, VIEW_W, VIEW_H);
    let total: f64 = d.days.iter().map(|d| d.1).sum();
    let n = bars.len();
    let centers = StoredValue::new(
        bars.iter()
            .map(|b| (b.x + b.w / 2.0) / VIEW_W)
            .collect::<Vec<_>>(),
    );
    let days = StoredValue::new(d.days);

    let plot = NodeRef::<html::Div>::new();
    let hover = RwSignal::new(None::<usize>);
    let track = move |ev: web_sys::PointerEvent| {
        if let Some(f) = pointer_frac(&plot, &ev) {
            hover.set(slot_index(n, f));
        }
    };
    let x_at = move || {
        hover
            .get()
            .and_then(|i| centers.with_value(|c| c.get(i).copied()))
    };

    view! {
        <div class="history-chart__plot" node_ref=plot
            on:pointermove=track on:pointerdown=track
            on:pointerleave=move |_| hover.set(None)
            on:pointercancel=move |_| hover.set(None)>
            {bars.into_iter().enumerate().map(|(i, Bar { x, h, w, .. })| view! {
                <div class="history-chart__bar"
                    class:history-chart__bar--on=move || hover.get() == Some(i)
                    style=format!("left: {}; width: {}; height: {}", pct(x / VIEW_W), pct(w / VIEW_W), pct(h / VIEW_H))></div>
            }).collect::<Vec<_>>()}
            <div class="history-chart__tip" hidden=move || hover.get().is_none()
                class:history-chart__tip--left=move || x_at().is_some_and(tooltip_flips)
                style=move || x_at().map(|x| format!("left: {}", pct(x))).unwrap_or_default()>
                {move || hover.get().and_then(|i| days.with_value(|d| d.get(i).copied())).map(|(t, kwh_v)| view! {
                    <span class="history-chart__tip-time">{bar_label(lang, per, t)}</span>
                    <strong class="history-chart__tip-value">{kwh(lang, kwh_v)}</strong>
                })}
            </div>
        </div>
        <div class="history-chart__legend">
            <span>{counter_legend(lang, range)}</span>
            <span>{total_line(lang, range, total)}</span>
        </div>
    }
}
