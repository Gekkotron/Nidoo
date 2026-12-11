//! The periods of a word value: the overlay, its bands and legend, and the word-only plot.

use super::super::compare::{Axis, axis_x};
use super::super::format::tooltip_time;
use super::super::geom::tooltip_flips;
use super::super::periods::{Band, band_near, legend, periods, scalar_text, value_at, word_in};
use super::pointer::{HOVER_SLACK_PX, pct, pointer_frac_width};
use crate::i18n::Lang;
use leptos::html;
use leptos::prelude::*;
use nidoo_api::{FieldTrack, HistoryRange, TrackData};
use nidoo_core::flow::Scalar;
use nidoo_core::model::Kind;

/// A word value's periods, drawn over the plot with a legend and named in the tooltip.
#[derive(Clone, Debug)]
pub(crate) struct Overlay {
    pub changes: Vec<(i64, Option<Scalar>)>,
    pub periods: Vec<Band>,
    /// The word of each `legend` entry.
    pub words: Vec<String>,
    pub legend: Vec<(Scalar, Option<usize>)>,
    /// The window the periods span, unix seconds.
    from: i64,
    to: i64,
    lang: Lang,
    kind: Kind,
    field: Option<String>,
    unit: Option<String>,
}

impl Overlay {
    /// The overlay of a steps track over the window `from..to`; `None` for a number track.
    pub(super) fn new(
        lang: Lang,
        kind: Kind,
        track: &FieldTrack,
        from: i64,
        to: i64,
    ) -> Option<Self> {
        let TrackData::Steps { changes } = &track.data else {
            return None;
        };
        let periods = periods(changes, from, to);
        let legend = legend(&periods);
        let (field, unit) = (track.field.clone(), track.unit.clone());
        let words = legend
            .iter()
            .map(|(v, _)| scalar_text(lang, kind, field.as_deref(), unit.as_deref(), Some(v)))
            .collect();
        Some(Self {
            changes: changes.clone(),
            periods,
            words,
            legend,
            from,
            to,
            lang,
            kind,
            field,
            unit,
        })
    }

    pub(super) fn text(&self, value: Option<&Scalar>) -> String {
        scalar_text(
            self.lang,
            self.kind,
            self.field.as_deref(),
            self.unit.as_deref(),
            value,
        )
    }

    /// The word in force at unix second `t`.
    pub(super) fn word_at(&self, t: i64) -> String {
        self.text(value_at(&self.changes, t).as_ref())
    }

    /// The word naming the span `start..end`: the coloured value held longest in it.
    pub(super) fn word_over(&self, start: i64, end: i64) -> String {
        self.text(word_in(&self.changes, &self.periods, start, end).as_ref())
    }

    /// The period under `frac` of the window, with `tol` of slack either side.
    pub(super) fn band_near(&self, frac: f64, tol: f64) -> Option<&Band> {
        band_near(&self.periods, frac, tol)
    }
}

/// The overlay of track `idx` of the fields reply, over the x domain `from..to`.
pub(super) fn overlay_of(
    lang: Lang,
    kind: Kind,
    tracks: &[FieldTrack],
    idx: Option<usize>,
    (from, to): (i64, i64),
) -> Option<Overlay> {
    Overlay::new(lang, kind, tracks.get(idx?)?, from, to)
}

/// The shaded periods behind the plot: only the coloured ones; the baseline stays plain.
pub(super) fn periods_layer(overlay: &Overlay, behind: bool) -> impl IntoView + use<> {
    let coloured: Vec<(f64, f64, usize)> = overlay
        .periods
        .iter()
        .filter_map(|b| Some((b.x0, b.x1, b.color?)))
        .collect();
    view! {
        <div class="history-chart__periods" class:history-chart__periods--behind=behind>
            {coloured.into_iter().map(|(x0, x1, n)| {
                view! {
                    <i class=format!("history-chart__period history-chart__period--{n}")
                        style=period_style(x0, x1)></i>
                }
            }).collect::<Vec<_>>()}
        </div>
    }
}

/// The inline style of a period: at least 3 px wide, and never pushed out of the box when it
/// starts at the right edge.
pub(super) fn period_style(x0: f64, x1: f64) -> String {
    format!(
        "left: min({}, calc(100% - 3px)); width: max({}, 3px)",
        pct(x0),
        pct(x1 - x0)
    )
}

/// What each value of the periods is, under the chart.
pub(super) fn period_key(overlay: &Overlay) -> impl IntoView + use<> {
    let items = overlay
        .legend
        .iter()
        .zip(overlay.words.iter().cloned())
        .map(|((_, color), word)| {
            let swatch = match color {
                Some(n) => format!("history-chart__swatch history-chart__swatch--{n}"),
                None => "history-chart__swatch history-chart__swatch--base".to_owned(),
            };
            view! {
                <span class="history-chart__key-item">
                    <i class=swatch aria-hidden="true"></i>
                    {word}
                </span>
            }
        })
        .collect::<Vec<_>>();
    view! { <span class="history-chart__key">{items}</span> }
}

/// The plot box of a word value shown alone: its periods, the x axis and the legend.
pub(super) fn render_words(
    lang: Lang,
    range: HistoryRange,
    _domain: (i64, i64),
    overlay: Option<Overlay>,
    axis: Axis,
    name: String,
) -> impl IntoView {
    let layer = overlay.as_ref().map(|o| periods_layer(o, false));
    let key = overlay.as_ref().map(period_key);
    let overlay = StoredValue::new(overlay);
    let plot = NodeRef::<html::Div>::new();
    let hover = RwSignal::new(None::<f64>);
    // The hover slack, as a fraction of the plot width at the time of the pointer.
    let tol = StoredValue::new(0.0_f64);
    let track = move |ev: web_sys::PointerEvent| {
        if let Some((f, width)) = pointer_frac_width(&plot, &ev) {
            tol.set_value(HOVER_SLACK_PX / width);
            hover.set(Some(f));
        }
    };
    view! {
        <div class="history-chart__inset">
            <div class="history-chart__plot" node_ref=plot
                on:pointermove=track on:pointerdown=track
                on:pointerleave=move |_| hover.set(None)
                on:pointercancel=move |_| hover.set(None)>
                {layer}
                <div class="history-chart__cursor" hidden=move || hover.get().is_none()
                    style=move || hover.get().map(|x| format!("left: {}", pct(x))).unwrap_or_default()></div>
                <div class="history-chart__tip" hidden=move || hover.get().is_none()
                    class:history-chart__tip--left=move || hover.get().is_some_and(tooltip_flips)
                    style=move || hover.get().map(|x| format!("left: {}", pct(x))).unwrap_or_default()>
                    {move || hover.get().and_then(|f| overlay.with_value(|o| o.as_ref().map(|o| {
                        let t = o.from + (f * (o.to - o.from) as f64) as i64;
                        let band = o.band_near(f, tol.get_value());
                        let span = band.map(|b| format!(
                            "{} – {}",
                            tooltip_time(lang, range, b.start, o.to),
                            tooltip_time(lang, range, b.end, o.to)
                        ));
                        let word = match band {
                            Some(b) => o.text(b.value.as_ref()),
                            None => o.word_at(t),
                        };
                        (tooltip_time(lang, range, t, o.to), word, span)
                    }))).map(|(time, word, span)| view! {
                        <span class="history-chart__tip-time">{time}</span>
                        <strong class="history-chart__tip-value history-chart__tip-word">{word}</strong>
                        {span.map(|s| view! { <span class="history-chart__tip-band">{s}</span> })}
                    })}
                </div>
            </div>
            {axis_x(axis)}
        </div>
        <div class="history-chart__legend">
            <span>{name}</span>
            {key}
        </div>
    }
}
