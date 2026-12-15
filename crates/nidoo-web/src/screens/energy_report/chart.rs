//! The report's monthly cost bars: one stacked column per month of the year (off-peak, peak,
//! subscription), a single cost axis, and a hover line under the chart.

use leptos::prelude::*;
use nidoo_api::EnergyCost;

use crate::energy_report::{axis_scale, month_tooltip, row_of_month};
use crate::i18n::Lang;
use crate::i18n::energy::{EnergyText, energy_text as word};
use crate::i18n::format::{decimal, month_short};

const VIEW_W: f64 = 720.0;
const VIEW_H: f64 = 260.0;
const LEFT: f64 = 44.0;
const RIGHT: f64 = 6.0;
const TOP: f64 = 18.0;
const BOTTOM: f64 = 26.0;
/// The gap between stacked segments, in drawing units.
const GAP: f64 = 2.0;

/// The legend above the chart.
pub fn legend(lang: Lang) -> impl IntoView + use<> {
    view! {
        <ul class="energy-report__legend">
            <li><span class="energy-report__key energy-report__key--off-peak"></span>{word(lang, EnergyText::OffPeak)}</li>
            <li><span class="energy-report__key energy-report__key--peak"></span>{word(lang, EnergyText::Peak)}</li>
            <li><span class="energy-report__key energy-report__key--subscription"></span>{word(lang, EnergyText::Subscription)}</li>
        </ul>
    }
}

/// The SVG: gridlines, twelve month columns and their labels. `hover` is the month (1-12)
/// under the pointer.
pub fn chart(
    lang: Lang,
    this: &EnergyCost,
    last: Option<&EnergyCost>,
    hover: RwSignal<Option<u32>>,
) -> impl IntoView + use<> {
    let currency = this.currency.clone();
    let stacked = |month: u32| {
        row_of_month(this, month)
            .and_then(|r| r.cost.as_ref())
            .map(|c| c.off_peak + c.peak + c.subscription)
    };
    let max = (1..=12).filter_map(stacked).fold(0.0, f64::max);
    let (top, step) = axis_scale(max);
    let plot_w = VIEW_W - LEFT - RIGHT;
    let plot_h = VIEW_H - TOP - BOTTOM;
    let base = TOP + plot_h;
    let per_unit = plot_h / top;
    let slot_w = plot_w / 12.0;
    let bar_w = slot_w * 0.62;

    let mut grid = Vec::new();
    let mut k = 0.0;
    while k <= top + 1e-9 {
        let y = base - k * per_unit;
        grid.push(view! {
            <line class="energy-report__gridline" x1=LEFT x2=VIEW_W - RIGHT y1=y y2=y />
            <text class="energy-report__axis" x=LEFT - 6.0 y=y + 3.5 text-anchor="end">
                {decimal(lang, k, if step < 1.0 { 1 } else { 0 })}
            </text>
        });
        k += step;
    }
    let unit = currency
        .as_deref()
        .and_then(crate::money::currency_symbol)
        .map(str::to_string)
        .or(currency.clone())
        .unwrap_or_default();

    let columns = (1..=12u32)
        .map(|month| {
            let x0 = LEFT + (month - 1) as f64 * slot_w;
            let cx = x0 + slot_w / 2.0;
            let label = view! {
                <text class="energy-report__axis" x=cx y=VIEW_H - 8.0 text-anchor="middle">
                    {month_short(lang, month)}
                </text>
            };
            let Some(row) = row_of_month(this, month) else {
                return view! { <g>{label}</g> }.into_any();
            };
            let tip = month_tooltip(
                lang,
                row,
                last.and_then(|l| row_of_month(l, month)),
                currency.as_deref(),
            );
            let body = match row.cost.as_ref() {
                Some(c) => {
                    let mut segments = Vec::new();
                    let mut stack = 0.0;
                    for (i, (value, class)) in [
                        (c.off_peak, "energy-report__bar--off-peak"),
                        (c.peak, "energy-report__bar--peak"),
                        (c.subscription, "energy-report__bar--subscription"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let h = value.max(0.0) * per_unit;
                        stack += h;
                        let drawn = if i == 0 { h } else { (h - GAP).max(0.0) };
                        if drawn > 0.0 {
                            segments.push(view! {
                                <rect
                                    class=format!("energy-report__bar {class}")
                                    x=cx - bar_w / 2.0
                                    y=base - stack
                                    width=bar_w
                                    height=drawn
                                />
                            });
                        }
                    }
                    segments.into_any()
                }
                None => view! {
                    <text
                        class="energy-report__no-price"
                        x=cx
                        y=base - 6.0
                        text-anchor="start"
                        transform=format!("rotate(-90 {cx} {})", base - 6.0)
                    >
                        {word(lang, EnergyText::NoPrice)}
                    </text>
                }
                .into_any(),
            };
            let title = tip.clone();
            view! {
                <g
                    class="energy-report__column"
                    class:energy-report__column--active=move || hover.get() == Some(month)
                    tabindex="0"
                    role="img"
                    aria-label=tip
                    on:mouseenter=move |_| hover.set(Some(month))
                    on:focus=move |_| hover.set(Some(month))
                    on:click=move |_| hover.set(Some(month))
                >
                    <title>{title}</title>
                    <rect class="energy-report__hit" x=x0 y=TOP width=slot_w height=plot_h + BOTTOM />
                    {body}
                    {label}
                </g>
            }
            .into_any()
        })
        .collect_view();

    view! {
        {grid}
        <text class="energy-report__axis" x=LEFT - 6.0 y=10.0 text-anchor="end">{unit}</text>
        {columns}
    }
}
