//! The yearly cost report: five tiles, monthly stacked cost bars and a monthly table, with
//! last year's figures beside them. `@media print` turns the page into an A4 sheet.

mod chart;

use crate::components::glyph::Glyph;
use crate::icons;
use chrono::{Datelike, NaiveDate};
use leptos::prelude::*;
#[cfg(target_arch = "wasm32")]
use leptos::task::spawn_local;
use nidoo_api::{CostAmounts, CostRow, EnergyCost};

use crate::api::history::HistoryApiError;
use crate::components::now::unix_now;
use crate::energy_report::{
    ReportTiles, change_text, is_partial, month_of, row_kwh, row_of_month, tiles, year_ranges,
};
use crate::house::House;
use crate::i18n::energy::{EnergyText, days_without_price, energy_text as word, history_error};
use crate::i18n::format::{decimal_grouped, month_long};
use crate::i18n::history::kwh as kwh_text;
use crate::i18n::{Lang, use_lang};
use crate::money::{money, unit_price};
use crate::nav::BackLink;
use crate::screens::flow_canvas::sun::house_place;
use crate::solar::model::local_date;

const DASH: &str = "—";

/// This year's report and, when the hub could give it, last year's.
type Loaded = Option<Result<(EnergyCost, Option<EnergyCost>), HistoryApiError>>;

/// The house-local date today.
fn today() -> NaiveDate {
    let zone = use_context::<House>()
        .map(|h| h.flows_config.with_untracked(|c| house_place(c.as_ref()).1))
        .unwrap_or(chrono_tz::UTC);
    local_date(zone, unix_now())
}

/// Fetches `year` and the same dates a year before; a reply for a year the user left is dropped.
#[cfg(target_arch = "wasm32")]
fn load(year: RwSignal<i32>, data: RwSignal<Loaded>) {
    let wanted = year.get_untracked();
    let ((from, to), (last_from, last_to)) = year_ranges(wanted, today());
    data.set(None);
    spawn_local(async move {
        use crate::api::history::fetch_energy_cost;
        let this = fetch_energy_cost(from, to, "month").await;
        let last = fetch_energy_cost(last_from, last_to, "month").await.ok();
        if year.try_get_untracked() != Some(wanted) {
            return;
        }
        data.try_set(Some(this.map(|t| (t, last))));
    });
}

#[cfg(not(target_arch = "wasm32"))]
fn load(year: RwSignal<i32>, data: RwSignal<Loaded>) {
    let _ = (year, year_ranges(2000, today()), data);
}

fn print() {
    #[cfg(target_arch = "wasm32")]
    if let Some(w) = web_sys::window() {
        let _ = w.print();
    }
}

fn amount(lang: Lang, value: Option<f64>, currency: Option<&str>) -> String {
    match (value, currency) {
        (Some(v), Some(c)) => money(lang, v, c),
        _ => DASH.to_string(),
    }
}

fn tile(label: String, value: String) -> impl IntoView {
    view! {
        <div class="energy-report__tile">
            <div class="energy-report__tile-value">{value}</div>
            <div class="energy-report__tile-label">{label}</div>
        </div>
    }
}

fn tiles_view(
    lang: Lang,
    t: &ReportTiles,
    currency: Option<&str>,
    so_far: bool,
) -> impl IntoView + use<> {
    let cost_label = if so_far {
        EnergyText::TileCost
    } else {
        EnergyText::TileCostYear
    };
    let avg = match (t.avg_price, currency) {
        (Some(p), Some(c)) => unit_price(lang, p, c),
        _ => DASH.to_string(),
    };
    let change = t
        .change_pct
        .map_or(DASH.to_string(), |p| change_text(lang, p));
    view! {
        <div class="energy-report__tiles">
            {tile(word(lang, cost_label).into(), amount(lang, t.cost, currency))}
            {tile(word(lang, EnergyText::TileKwh).into(), kwh_text(lang, t.kwh))}
            {tile(word(lang, EnergyText::TileAvgPrice).into(), avg)}
            {tile(
                word(lang, EnergyText::TileSolarSaving).into(),
                amount(lang, t.solar_saving, currency),
            )}
            {tile(word(lang, EnergyText::TileChange).into(), change)}
        </div>
    }
}

/// One table row; `label` is the month name (with the incomplete mark when it applies).
fn table_row(
    lang: Lang,
    label: AnyView,
    row: &CostRow,
    last: Option<&CostRow>,
    currency: Option<&str>,
    show_export: bool,
) -> impl IntoView + use<> {
    let kwh = |v: f64| decimal_grouped(lang, v, 1);
    let c = row.cost.as_ref();
    let cost = |pick: fn(&CostAmounts) -> f64| amount(lang, c.map(pick), currency);
    view! {
        <tr>
            <th scope="row">{label}</th>
            <td>{kwh(row.kwh.off_peak)}</td>
            <td>{kwh(row.kwh.peak)}</td>
            <td>{kwh(row.kwh.export)}</td>
            <td>{cost(|c| c.off_peak)}</td>
            <td>{cost(|c| c.peak)}</td>
            <td>{cost(|c| c.subscription)}</td>
            {show_export.then(|| view! { <td>{cost(|c| c.export)}</td> })}
            <td>{cost(|c| c.total)}</td>
            <td>{row.supplier.clone().unwrap_or_else(|| DASH.to_string())}</td>
            <td>{last.map_or(DASH.to_string(), |l| kwh(row_kwh(l)))}</td>
        </tr>
    }
}

fn table(lang: Lang, this: &EnergyCost, last: Option<&EnergyCost>) -> impl IntoView + use<> {
    let currency = this.currency.as_deref();
    let show_export = this
        .rows
        .iter()
        .any(|r| r.cost.as_ref().is_some_and(|c| c.export > 0.0));
    let rows = this
        .rows
        .iter()
        .map(|row| {
            let month = month_of(row).unwrap_or(1);
            let incomplete = is_partial(row.hours_covered, row.hours_expected);
            let label = view! {
                {month_long(lang, month)}
                {incomplete.then(|| view! {
                    " "
                    <span class="energy-report__incomplete">{word(lang, EnergyText::Incomplete)}</span>
                })}
            };
            table_row(
                lang,
                label.into_any(),
                row,
                last.and_then(|l| row_of_month(l, month)),
                currency,
                show_export,
            )
        })
        .collect_view();
    let t = &this.totals;
    let sum = |pick: fn(&CostAmounts) -> f64| amount(lang, t.cost.as_ref().map(pick), currency);
    let kwh = |v: f64| decimal_grouped(lang, v, 1);
    let last_total = last.map_or(DASH.to_string(), |l| {
        kwh(l.totals.kwh.off_peak + l.totals.kwh.peak)
    });
    view! {
        <div class="energy-report__table-wrap">
            <table class="energy-report__table">
                <thead>
                    <tr>
                        <th rowspan="2" scope="col">{word(lang, EnergyText::ColMonth)}</th>
                        <th colspan="3" scope="colgroup">{word(lang, EnergyText::ColEnergy)}</th>
                        <th colspan=if show_export { "5" } else { "4" } scope="colgroup">{word(lang, EnergyText::ColCost)}</th>
                        <th rowspan="2" scope="col">{word(lang, EnergyText::ColSupplier)}</th>
                        <th rowspan="2" scope="col">{word(lang, EnergyText::ColLastYear)}</th>
                    </tr>
                    <tr>
                        <th scope="col">{word(lang, EnergyText::OffPeak)}</th>
                        <th scope="col">{word(lang, EnergyText::Peak)}</th>
                        <th scope="col">{word(lang, EnergyText::ColExported)}</th>
                        <th scope="col">{word(lang, EnergyText::OffPeak)}</th>
                        <th scope="col">{word(lang, EnergyText::Peak)}</th>
                        <th scope="col">{word(lang, EnergyText::Subscription)}</th>
                        {show_export.then(|| view! {
                            <th scope="col">{word(lang, EnergyText::ColExportIncome)}</th>
                        })}
                        <th scope="col">{word(lang, EnergyText::ColTotal)}</th>
                    </tr>
                </thead>
                <tbody>{rows}</tbody>
                <tfoot>
                    <tr>
                        <th scope="row">{word(lang, EnergyText::Total)}</th>
                        <td>{kwh(t.kwh.off_peak)}</td>
                        <td>{kwh(t.kwh.peak)}</td>
                        <td>{kwh(t.kwh.export)}</td>
                        <td>{sum(|c| c.off_peak)}</td>
                        <td>{sum(|c| c.peak)}</td>
                        <td>{sum(|c| c.subscription)}</td>
                        {show_export.then(|| view! { <td>{sum(|c| c.export)}</td> })}
                        <td>{sum(|c| c.total)}</td>
                        <td></td>
                        <td>{last_total}</td>
                    </tr>
                </tfoot>
            </table>
        </div>
    }
}

#[component]
pub fn EnergyReportScreen() -> impl IntoView {
    let lang = use_lang();
    let current_year = today().year();
    let year = RwSignal::new(current_year);
    let data: RwSignal<Loaded> = RwSignal::new(None);
    let hover: RwSignal<Option<u32>> = RwSignal::new(None);

    Effect::new(move |_| {
        year.track();
        hover.set(None);
        load(year, data);
    });

    let body = move || match data.get() {
        None => view! { <div class="energy-report__skeleton" aria-busy="true"></div> }.into_any(),
        Some(Err(err)) => {
            view! { <p class="energy-report__empty">{history_error(lang(), &err)}</p> }.into_any()
        }
        Some(Ok((this, _))) if this.totals.hours_covered == 0 => {
            view! { <p class="energy-report__empty">{word(lang(), EnergyText::NoReportData)}</p> }
                .into_any()
        }
        Some(Ok((this, last))) => {
            let l = lang();
            let t = tiles(&this, last.as_ref());
            let currency = this.currency.clone();
            let detail = {
                let this = this.clone();
                let last = last.clone();
                move || {
                    hover.get().and_then(|m| {
                        let row = row_of_month(&this, m)?;
                        Some(crate::energy_report::month_tooltip(
                            lang(),
                            row,
                            last.as_ref().and_then(|l| row_of_month(l, m)),
                            this.currency.as_deref(),
                        ))
                    })
                }
            };
            let prices_missing = this.totals.cost.is_none();
            let unpriced = this.totals.days_without_price;
            view! {
                {tiles_view(l, &t, currency.as_deref(), year.get_untracked() >= current_year)}
                {(unpriced > 0 && !prices_missing).then(|| view! {
                    <p class="energy-report__note">{days_without_price(l, unpriced)}</p>
                })}
                {prices_missing.then(|| view! {
                    <p class="energy-report__empty">
                        <a href="/settings/home">{word(l, EnergyText::AddPrices)}</a>
                    </p>
                })}
                <section class="card energy-report__chart" aria-label=word(l, EnergyText::ChartTitle)>
                    <h3 class="energy-report__subtitle">{word(l, EnergyText::ChartTitle)}</h3>
                    {chart::legend(l)}
                    <svg
                        class="energy-report__svg"
                        viewBox="0 0 720 260"
                        role="group"
                        aria-label=word(l, EnergyText::ChartTitle)
                        on:mouseleave=move |_| hover.set(None)
                    >
                        {chart::chart(l, &this, last.as_ref(), hover)}
                    </svg>
                    <p class="energy-report__detail" aria-live="polite">
                        {move || detail().unwrap_or_default()}
                    </p>
                </section>
                <section class="card energy-report__months">{table(l, &this, last.as_ref())}</section>
                <p class="energy-report__footnote">{word(l, EnergyText::ReportFootnote)}</p>
            }
            .into_any()
        }
    };

    view! {
        <section class="energy-report">
            <BackLink />
            <header class="energy-report__header">
                <h2 class="energy-report__title">{move || word(lang(), EnergyText::ReportTitle)}</h2>
                <div class="energy-report__picker">
                    <button
                        type="button"
                        class="btn btn--compact energy-report__nav"
                        aria-label=move || word(lang(), EnergyText::PrevYear)
                        on:click=move |_| year.update(|y| *y -= 1)
                    >
                        <Glyph svg=icons::CHEVRON_LEFT />
                    </button>
                    <span class="energy-report__year">{move || year.get().to_string()}</span>
                    <button
                        type="button"
                        class="btn btn--compact energy-report__nav"
                        aria-label=move || word(lang(), EnergyText::NextYear)
                        disabled={move || year.get() >= current_year}
                        on:click={move |_| year.update(|y| *y += 1)}
                    >
                        <Glyph svg=icons::CHEVRON_RIGHT />
                    </button>
                </div>
                <button type="button" class="btn btn--compact energy-report__print" on:click=move |_| print()>
                    {move || word(lang(), EnergyText::PrintReport)}
                </button>
            </header>
            {body}
        </section>
    }
}
