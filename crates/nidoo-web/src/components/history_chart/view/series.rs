//! The smooth-line flavor: the series plot with its gradient, axis, tooltip and hover.

use super::super::compare::{
    Axis, SeriesDates, axis_x, compare_key, compared_at, now_mark, series_when,
};
use super::super::format::{state_axis_labels, state_value_label, tooltip_time};
use super::super::geom::{
    NiceScale, SmoothPath, StepPath, YScale, nearest_index, nice_scale, plot_points,
    smooth_path_held, step_decimals, step_path_held, tooltip_flips, value_decimals, y_scale,
};
use super::super::window::local_today;
use super::overlay::{Overlay, period_key, periods_layer};
use super::pointer::{pct, pointer_frac};
use crate::i18n::Lang;
use crate::i18n::format as fmt;
use crate::i18n::history::{HistoryText, history_text, min_max};
use chrono::NaiveDate;
use leptos::html;
use leptos::prelude::*;
use nidoo_api::{HistoryRange, HistorySeries};
use std::sync::atomic::{AtomicU32, Ordering};

/// SVG `preserveAspectRatio` value, not text. The plot is stretched to its box, so the overlays
/// positioned in % of that box stay on the curve.
pub(super) const ASPECT: &str = "none";
pub(super) const VIEW_W: f64 = 400.0;
pub(super) const VIEW_H: f64 = 220.0;

/// Gradient ids come from a counter, so several charts on one page never share one.
pub(super) static CHART_IDS: AtomicU32 = AtomicU32::new(0);

pub(super) fn next_gradient_id() -> String {
    format!("hc-fill-{}", CHART_IDS.fetch_add(1, Ordering::Relaxed))
}

/// What the tooltip of one series point says.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SeriesTip {
    pub(super) time: String,
    pub(super) value: String,
    /// "min 3,0 °C · max 21,5 °C", on the ranges whose points are buckets.
    pub(super) band: Option<String>,
}

/// The tooltip text of point `p` (`t`, mean, min, max).
pub(super) fn series_tip(
    lang: Lang,
    range: HistoryRange,
    kind: &str,
    unit: Option<&str>,
    decimals: usize,
    now: i64,
    p: &(i64, f64, f64, f64),
) -> SeriesTip {
    let value = state_value_label(lang, kind, p.1)
        .unwrap_or_else(|| fmt::with_unit(fmt::decimal_grouped(lang, p.1, decimals), unit));
    SeriesTip {
        time: tooltip_time(lang, range, p.0, now),
        value,
        band: (is_bucketed(range) && p.2 < p.3).then(|| min_max(lang, p.2, p.3, unit)),
    }
}

/// Whether an x label at `pos` sits close enough to the "now" label at the right edge to run
/// into it on a narrow chart (the CSS hides it there).
pub(crate) fn near_end(pos: f64) -> bool {
    (0.7..1.0).contains(&pos)
}

/// Where the bucket of point `i` ends: at the next point, else as long as the one before it.
pub(super) fn bucket_end(points: &[(i64, f64, f64, f64)], i: usize) -> i64 {
    let t = points[i].0;
    match (
        points.get(i + 1),
        i.checked_sub(1).and_then(|j| points.get(j)),
    ) {
        (Some(next), _) => next.0,
        (None, Some(prev)) => t + (t - prev.0),
        (None, None) => t + 1,
    }
}

/// Whether each point of `range` is a bucket (mean, min, max) rather than a raw sample.
pub(crate) fn is_bucketed(range: HistoryRange) -> bool {
    matches!(
        range,
        HistoryRange::Week | HistoryRange::Month | HistoryRange::Year
    )
}

/// The `<linearGradient>` of the fill under the line, as markup: Leptos wraps a `<stop>` built
/// in `view!` in a `<g>`, and a gradient ignores stops that are not its direct children.
pub(super) fn gradient_markup(id: &str) -> String {
    format!(
        r#"<linearGradient id="{id}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" class="history-chart__stop-top"/><stop offset="1" class="history-chart__stop-bottom"/></linearGradient>"#
    )
}

/// Everything `render_series` draws: the series, its axes and, for a date window, the compared
/// period and the running mark.
pub(super) struct SeriesView {
    pub(super) lang: Lang,
    pub(super) s: HistorySeries,
    pub(super) range: HistoryRange,
    /// The x domain, unix seconds `(start, end)`.
    pub(super) domain: (i64, i64),
    pub(super) kind: String,
    pub(super) unit: Option<String>,
    pub(super) overlay: Option<Overlay>,
    pub(super) fixed: Option<YScale>,
    pub(super) axis: Axis,
    /// The legend's name of what is shown.
    pub(super) name: String,
    pub(super) dates: Option<SeriesDates>,
    /// Called with the local date of a clicked point, when the unit zooms.
    pub(super) zoom: Option<Callback<NaiveDate>>,
}

/// How far the compared line runs, in px: a past period's runs to the same edge as the shown
/// line; a running one stops at its last point.
pub(super) fn compared_hold(
    pts: &[(i64, f64, f64, f64)],
    running: bool,
    shown_hold: f64,
    px_of: impl Fn(i64) -> f64,
) -> f64 {
    if running {
        pts.last().map_or(shown_hold, |p| px_of(p.0))
    } else {
        shown_hold
    }
}

pub(super) fn render_series(v: SeriesView) -> impl IntoView {
    let SeriesView {
        lang,
        s,
        range,
        domain: (t_start, now),
        kind,
        unit,
        overlay,
        fixed,
        axis,
        name,
        dates,
        zoom,
    } = v;
    let discrete = state_axis_labels(lang, None, &kind).is_some();
    let cmp_pts: Vec<(i64, f64, f64, f64)> = dates
        .as_ref()
        .map(|d| {
            d.compared
                .iter()
                .map(|c| (c.t, c.v.0, c.v.1, c.v.2))
                .collect()
        })
        .unwrap_or_default();
    // The compared series shares the axis, so it must fit the scale too.
    let scaled: Vec<(i64, f64, f64, f64)> = s.points.iter().chain(&cmp_pts).copied().collect();
    // The x-axis is the whole domain: a preset ends now, so short history sits at the right
    // edge; a date window is the whole period.
    let base = y_scale(&scaled);
    let (min_v, max_v) = series_min_max(&s.points);
    let (scale_lo, scale_hi) = series_min_max(&scaled);
    // Round ticks around the data itself; a flat line keeps the padded extent.
    // A number field in % is the one series with a fixed extent.
    let nice = nice_scale(nice_input(fixed, scale_lo, scale_hi, base));
    let scale = if discrete { base } else { nice.scale };
    // A running period's lines stop at its now line; anything else runs on to the edge.
    let x_frac = |t: i64| ((t - t_start) as f64 / (now - t_start).max(1) as f64).clamp(0.0, 1.0);
    let hold_px = dates
        .as_ref()
        .and_then(|d| d.running_to)
        .map_or(VIEW_W, |t| x_frac(t) * VIEW_W);
    let (line, area, band) = if discrete {
        let StepPath { d, .. } =
            step_path_held(&s.points, scale, t_start, now, VIEW_W, hold_px, VIEW_H);
        (d, String::new(), String::new())
    } else {
        let SmoothPath { line, area, band } =
            smooth_path_held(&s.points, scale, t_start, now, VIEW_W, hold_px, VIEW_H);
        // Short ranges are raw samples: their min/max spread is noise, not a band.
        (
            line,
            area,
            if is_bucketed(range) {
                band
            } else {
                String::new()
            },
        )
    };
    let running = dates.as_ref().is_some_and(|d| d.running_to.is_some());
    let cmp_hold = compared_hold(&cmp_pts, running, hold_px, |t| x_frac(t) * VIEW_W);
    let cmp_line = if discrete {
        step_path_held(&cmp_pts, scale, t_start, now, VIEW_W, cmp_hold, VIEW_H).d
    } else {
        smooth_path_held(&cmp_pts, scale, t_start, now, VIEW_W, cmp_hold, VIEW_H).line
    };
    let keyed = shows_band(range, discrete, &s.points);
    let (ylabels, hlines) = y_axis(lang, &nice, scale, &kind);
    let grid_x: Vec<f64> = axis
        .ticks
        .iter()
        .map(|(p, _)| *p)
        .filter(|p| *p < 1.0)
        .collect();
    let fracs = plot_points(&s.points, scale, t_start, now);
    let xs = StoredValue::new(fracs.iter().map(|p| p.0).collect::<Vec<_>>());
    let ys = StoredValue::new(fracs.iter().map(|p| p.1).collect::<Vec<_>>());
    let decimals = value_decimals(nice.step);
    let unit_tip = unit.clone();
    let points = StoredValue::new(s.points);
    let now_line = now_mark(dates.as_ref().and_then(|d| d.now_frac));
    let cmp_name = dates.as_ref().and_then(|d| d.cmp_name.clone());
    let dates = StoredValue::new(dates);

    let plot = NodeRef::<html::Div>::new();
    let hover = RwSignal::new(None::<usize>);
    let track = move |ev: web_sys::PointerEvent| {
        if let Some(f) = pointer_frac(&plot, &ev) {
            hover.set(xs.with_value(|xs| nearest_index(xs, f)));
        }
    };
    let x_at = move || {
        hover
            .get()
            .and_then(|i| xs.with_value(|xs| xs.get(i).copied()))
    };
    let click = move |_| {
        let t = hover
            .get_untracked()
            .and_then(|i| points.with_value(|p| p.get(i).map(|p| p.0)));
        if let (Some(zoom), Some(t)) = (zoom, t) {
            zoom.run(local_today(t));
        }
    };
    let gid = next_gradient_id();
    let fill = format!("url(#{gid})");
    let layer = overlay.as_ref().map(|o| periods_layer(o, true));
    let key = overlay.as_ref().map(period_key);
    let overlay = StoredValue::new(overlay);

    view! {
        <div class="history-chart__inset">
            <div class="history-chart__plot" node_ref=plot
                class:history-chart__plot--zoom=zoom.is_some()
                on:pointermove=track on:pointerdown=track on:click=click
                on:pointerleave=move |_| hover.set(None)
                on:pointercancel=move |_| hover.set(None)>
                {layer}
                <svg class="history-chart__svg" viewBox=format!("0 0 {VIEW_W} {VIEW_H}") preserveAspectRatio=ASPECT role="img">
                    <defs inner_html=gradient_markup(&gid)></defs>
                    {hlines.into_iter().map(|y| view! {
                        <line x1="0" y1=format!("{}", y * VIEW_H) x2=format!("{VIEW_W}") y2=format!("{}", y * VIEW_H) class="history-chart__grid" />
                    }).collect::<Vec<_>>()}
                    {grid_x.into_iter().map(|pos| view! {
                        <line x1=format!("{}", pos * VIEW_W) y1="0" x2=format!("{}", pos * VIEW_W) y2=format!("{VIEW_H}") class="history-chart__grid" />
                    }).collect::<Vec<_>>()}
                    <path d=band class="history-chart__band" />
                    <path d=area fill=fill class="history-chart__area" />
                    {(!cmp_line.is_empty()).then(|| view! {
                        <path d=cmp_line class="history-chart__line history-chart__line--compare" fill="none" />
                    })}
                    <path d=line class="history-chart__line" class:history-chart__line--step=discrete fill="none" />
                </svg>
                {now_line}
                <div class="history-chart__axis-y">
                    {ylabels.into_iter().map(|(y, l)| view! {
                        <span style=format!("top: {}", pct(y))>{l}</span>
                    }).collect::<Vec<_>>()}
                </div>
                <div class="history-chart__cursor" hidden=move || hover.get().is_none()
                    style=move || x_at().map(|x| format!("left: {}", pct(x))).unwrap_or_default()></div>
                <div class="history-chart__dot" hidden=move || hover.get().is_none()
                    style=move || hover.get().and_then(|i| {
                        let (x, y) = (xs.with_value(|v| v.get(i).copied())?, ys.with_value(|v| v.get(i).copied())?);
                        Some(format!("left: {}; top: {}", pct(x), pct(y)))
                    }).unwrap_or_default()></div>
                <div class="history-chart__tip" hidden=move || hover.get().is_none()
                    class:history-chart__tip--left=move || x_at().is_some_and(tooltip_flips)
                    style=move || x_at().map(|x| format!("left: {}", pct(x))).unwrap_or_default()>
                    {move || hover.get().and_then(|i| points.with_value(|p| p.get(i).cloned())).map(|p| {
                        let mut tip = series_tip(lang, range, &kind, unit_tip.as_deref(), decimals, now, &p);
                        // Against another period, each value says which date it is.
                        let versus = dates.with_value(|d| d.as_ref().and_then(|d| {
                            let c = compared_at(&d.compared, p.0, d.start, d.bucketing)?;
                            let mut other = series_tip(
                                lang, range, &kind, unit_tip.as_deref(), decimals, now,
                                &(c.orig, c.v.0, c.v.1, c.v.2),
                            );
                            other.time = series_when(lang, range, c.orig);
                            Some(other)
                        }));
                        if versus.is_some() {
                            tip.time = series_when(lang, range, p.0);
                        }
                        let word = overlay.with_value(|o| o.as_ref().map(|o| {
                            if is_bucketed(range) {
                                let end = hover.get_untracked().map_or(p.0 + 1, |i| {
                                    points.with_value(|pts| bucket_end(pts, i))
                                });
                                o.word_over(p.0, end)
                            } else {
                                o.word_at(p.0)
                            }
                        }));
                        view! {
                            <span class="history-chart__tip-time">{tip.time}</span>
                            <strong class="history-chart__tip-value">{tip.value}</strong>
                            {tip.band.map(|b| view! { <span class="history-chart__tip-band">{b}</span> })}
                            {versus.map(|o| view! {
                                <span class="history-chart__tip-time history-chart__tip-time--compare">{o.time}</span>
                                <strong class="history-chart__tip-value history-chart__tip-value--compare">{o.value}</strong>
                                {o.band.map(|b| view! { <span class="history-chart__tip-band">{b}</span> })}
                            })}
                            {word.map(|w| view! { <span class="history-chart__tip-word">{w}</span> })}
                        }
                    })}
                </div>
            </div>
            {axis_x(axis)}
        </div>
        <div class="history-chart__legend">
            <span>{name}</span>
            {keyed.then(|| view! {
                <span class="history-chart__key" title=history_text(lang, HistoryText::SpreadHint)>
                    <span class="history-chart__key-item">
                        <i class="history-chart__key-line" aria-hidden="true"></i>
                        {history_text(lang, HistoryText::Average)}
                    </span>
                    <span class="history-chart__key-item">
                        <i class="history-chart__key-band" aria-hidden="true"></i>
                        {history_text(lang, HistoryText::Spread)}
                    </span>
                </span>
            })}
            {compare_key(cmp_name)}
            {key}
            <span>{min_max(lang, min_v, max_v, unit.as_deref())}</span>
        </div>
    }
}

/// The extent the y ticks are rounded around: the fixed one of a percentage field, else the data
/// itself; a flat line keeps the padded extent.
pub(super) fn nice_input(fixed: Option<YScale>, min_v: f64, max_v: f64, padded: YScale) -> YScale {
    fixed.unwrap_or(if max_v > min_v {
        YScale {
            min: min_v,
            max: max_v,
        }
    } else {
        padded
    })
}

/// Whether the chart draws the min/max band, and so keys it in the legend: a continuous value
/// on a bucketed range with at least one bucket that spread.
pub(super) fn shows_band(
    range: HistoryRange,
    discrete: bool,
    points: &[(i64, f64, f64, f64)],
) -> bool {
    !discrete && is_bucketed(range) && points.iter().any(|p| p.2 < p.3)
}

/// The y labels as `(fraction down from the top, text)` and the gridlines as fractions down
/// from the top. A discrete entity (`kind`) keeps its two state words at the edges.
pub(super) fn y_axis(
    lang: Lang,
    nice: &NiceScale,
    scale: YScale,
    kind: &str,
) -> (Vec<(f64, String)>, Vec<f64>) {
    if let Some((lo, hi)) = state_axis_labels(lang, None, kind) {
        return (vec![(0.0, hi), (1.0, lo)], vec![0.0, 0.5, 1.0]);
    }
    let span = (scale.max - scale.min).max(f64::EPSILON);
    let decimals = step_decimals(nice.step);
    let at = |v: f64| 1.0 - (v - scale.min) / span;
    let labels = nice
        .ticks
        .iter()
        .map(|&v| (at(v), fmt::decimal_grouped(lang, v, decimals)))
        .collect();
    (labels, nice.ticks.iter().map(|&v| at(v)).collect())
}

pub(super) fn series_min_max(points: &[(i64, f64, f64, f64)]) -> (f64, f64) {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in points {
        if p.2 < lo {
            lo = p.2;
        }
        if p.3 > hi {
            hi = p.3;
        }
    }
    if !lo.is_finite() {
        lo = 0.0;
    }
    if !hi.is_finite() {
        hi = 0.0;
    }
    (lo, hi)
}
