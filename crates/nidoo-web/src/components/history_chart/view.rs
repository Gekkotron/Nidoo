use std::cell::Cell;
use std::rc::Rc;

use chrono::NaiveDate;
use leptos::prelude::*;
use nidoo_api::{DailyPer, HistoryFields, HistoryRange};
use nidoo_core::model::Kind;

use super::compare::{BarsWindow, axis_for, dates_ctx, render_bars_window, series_dates};
use super::fetch::{
    Compared, State, apply_shown, compared_next, compared_plan, drawn_entity, fetch_plan,
};
pub use super::fetch::{FetchPlan, drawn_unit, is_stale, plan_fetch};
use super::plot::comparable as plot_comparable;
use super::plot::{FieldsState, Plot, field_series, headline_or_error, percent_scale, plot_for};
use super::selection::{chip_label, chips, parse_show, show_param, toggle};
use super::summary::PeriodSummary;
pub use super::window::ChartWindow;
use super::window::{
    compared_req, domain, has_fields, refetches, runs_today, today_or, window_per, window_range,
};
use crate::api::history::{HistoryApiError, WindowReq, fetch_fields, fetch_fields_window};
use crate::components::now::Now;
use crate::history_period::{Span, per_for, zoom};
use crate::house::House;
use crate::i18n::history::{HistoryText, history_text, load_error, range_name};
use crate::i18n::{Lang, use_lang};

#[cfg(test)]
use super::geom::YScale;
#[cfg(test)]
use super::window::local_today;
#[cfg(test)]
use nidoo_api::{HistoryDaily, HistorySeries};

/// Which shape of chart the entity needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flavor {
    Series,
    Counter,
}

/// What a fetch was made for: entity, range, flavor, power pair and the Retry count.
type FetchInputs = (String, ChartWindow, Flavor, Option<String>, u32);

/// Seconds between two refetches of a chart left open: a minute for the day ranges, whose
/// latest points move every minute, ten for the longer ones.
pub fn refresh_period_s(range: HistoryRange) -> u64 {
    match range {
        HistoryRange::Hour | HistoryRange::SixHours | HistoryRange::Day => 60,
        HistoryRange::Week | HistoryRange::Month | HistoryRange::Year => 600,
    }
}

#[component]
pub fn HistoryChart(
    #[prop(into)] entity_id: Signal<String>,
    #[prop(into)] window: Signal<ChartWindow>,
    #[prop(into)] flavor: Signal<Flavor>,
    #[prop(into)] kind: Signal<String>,
    #[prop(into)] unit: Signal<Option<String>>,
    #[prop(into)] power_pair: Signal<Option<String>>,
    /// The raw `show` query value: which value chips are on.
    #[prop(optional, into)]
    show: Signal<Option<String>>,
    /// Called with the new `show` value when a chip is tapped. Without it the chart is a plain
    /// series chart: no fields fetch, no chips (dashboard widgets).
    #[prop(optional)]
    on_show: Option<Callback<String>>,
    /// The entity's device class, which names the headline number's chip.
    #[prop(optional, into)]
    device_class: Signal<Option<String>>,
    /// The entity's kind, which words the chips and the periods.
    #[prop(optional)]
    field_kind: Option<Signal<Kind>>,
    /// Called with the local date of a clicked bucket of a date window, when its unit zooms
    /// into a finer one (a year into its months, a week or month into its days).
    #[prop(optional)]
    on_zoom: Option<Callback<NaiveDate>>,
    /// The hub's today, once known: it decides whether a date window is still running. Without
    /// it the browser's clock does.
    #[prop(optional, into)]
    today: Signal<Option<NaiveDate>>,
    /// Told, once the plot is known, whether it can be compared (see `plot::comparable`); it
    /// keeps the last known answer while the next reply loads.
    #[prop(optional)]
    comparable: Option<RwSignal<Option<bool>>>,
) -> impl IntoView {
    let wants_fields = on_show.is_some();
    let state = RwSignal::new(State::Loading);
    // The compared window: off, still loading, its reply (`State::Series` or `State::Bars`), or
    // empty (the reply failed or had no data).
    let compared = RwSignal::new(Compared::Off);
    let fields = RwSignal::new(FieldsState::Loading);
    let latest: Rc<Cell<u32>> = Rc::new(Cell::new(0));
    let retry_bump = RwSignal::new(0u32);

    // The shared clock, cut to this range's refresh period: an open chart refetches each time
    // it moves on. Off the app (no clock) the chart never refreshes.
    let now = use_context::<Now>();
    // A past date window never changes, so its tick stays put.
    let tick = Memo::new(move |_| {
        let w = window.get();
        now.map(|n| {
            let secs = n.0.get();
            if refetches(&w, today_or(today.get(), secs as i64)) {
                secs / refresh_period_s(window_range(&w))
            } else {
                0
            }
        })
    });

    // Whether the shown date window holds today. A memo, so the hub's `today` arriving refetches
    // only when it changes the answer.
    let running = Memo::new(move |_| match window.get() {
        ChartWindow::Dates { shown, .. } => runs_today(
            &shown,
            today_or(today.get(), (crate::energy::now_ms() / 1000) as i64),
        ),
        ChartWindow::Preset(_) => false,
    });

    // Fetch effect — refires on any input change (or Retry), and on each tick. A tick alone is
    // a refresh: the chart stays up while it loads.
    {
        let latest = latest.clone();
        Effect::new(move |prev: Option<FetchInputs>| {
            let inputs = (
                entity_id.get(),
                window.get(),
                flavor.get(),
                power_pair.get(),
                retry_bump.get(),
            );
            let _ = tick.get();
            let refresh = prev.as_ref() == Some(&inputs);
            let my_req = latest.get() + 1;
            latest.set(my_req);
            let with_fields = wants_fields && inputs.2 == Flavor::Series && has_fields(&inputs.1);
            if !refresh {
                state.set(State::Loading);
                fields.set(if with_fields {
                    FieldsState::Loading
                } else {
                    FieldsState::Ready(no_fields())
                });
                compared.set(Compared::starting(matches!(
                    &inputs.1,
                    ChartWindow::Dates {
                        compare: Some(_),
                        ..
                    }
                )));
            }

            let (id, w, f, pp, _) = inputs.clone();
            if with_fields {
                let (id, latest_check, w) = (id.clone(), latest.clone(), w.clone());
                leptos::task::spawn_local(async move {
                    let outcome = match &w {
                        ChartWindow::Preset(r) => fetch_fields(&id, *r).await,
                        ChartWindow::Dates { shown, .. } => fetch_fields_window(&id, shown).await,
                    };
                    if is_stale(my_req, latest_check.get()) {
                        return;
                    }
                    match outcome {
                        Ok(f) => fields.set(FieldsState::Ready(f)),
                        Err(e) => {
                            // A failed refresh keeps what is drawn.
                            if !refresh
                                || fields.with_untracked(|s| matches!(s, FieldsState::Loading))
                            {
                                fields.set(match e {
                                    HistoryApiError::NotRecorded
                                    | HistoryApiError::NoGridMeter
                                    | HistoryApiError::Unavailable => {
                                        FieldsState::Ready(no_fields())
                                    }
                                    HistoryApiError::BadRequest(m) | HistoryApiError::Other(m) => {
                                        FieldsState::Failed(m)
                                    }
                                });
                            }
                        }
                    }
                });
            }
            let range = window_range(&w);
            let plan = plan_fetch(&id, &w, f, pp.as_deref());
            let plan_shown = plan.clone();
            // Set against an earlier period: what to fetch it as, and whether the shown period
            // is still running (then the shown reply says how far in to cut it).
            let comparison = match &w {
                ChartWindow::Dates {
                    compare: Some(cmp), ..
                } => Some((*cmp, running.get())),
                _ => None,
            };
            let latest_check = latest.clone();
            let fetch_compared = move |req: WindowReq| {
                let latest_check = latest_check.clone();
                let plan = compared_plan(&plan_shown, req);
                async move {
                    let outcome = fetch_plan(plan, range).await;
                    if !is_stale(my_req, latest_check.get())
                        && let Some(next) = compared_next(outcome, refresh)
                    {
                        let _ = compared.try_set(next);
                    }
                }
            };
            let latest_check = latest.clone();
            leptos::task::spawn_local(async move {
                match comparison {
                    // Running: the compared window waits for the shown reply's span, and is
                    // not fetched at all (uncut) when the shown fetch failed.
                    Some((cmp, true)) => {
                        let outcome = fetch_plan(plan, range).await;
                        if is_stale(my_req, latest_check.get()) {
                            return;
                        }
                        let req = compared_req(outcome.span(), true, cmp);
                        apply_shown(state, outcome, refresh);
                        match req {
                            Some(req) => fetch_compared(req).await,
                            None => {
                                let _ = compared.try_update(|c| *c = c.clone().unrequested());
                            }
                        }
                    }
                    // Not running: both at once.
                    Some((cmp, false)) => {
                        leptos::task::spawn_local(fetch_compared(cmp));
                        let outcome = fetch_plan(plan, range).await;
                        if !is_stale(my_req, latest_check.get()) {
                            apply_shown(state, outcome, refresh);
                        }
                    }
                    None => {
                        let outcome = fetch_plan(plan, range).await;
                        if !is_stale(my_req, latest_check.get()) {
                            apply_shown(state, outcome, refresh);
                        }
                    }
                }
            });
            inputs
        });
    }

    if let Some(comparable) = comparable {
        Effect::new(move |_| {
            let fields_now = fields.get();
            let tracks = match &fields_now {
                FieldsState::Ready(f) => f.tracks.clone(),
                _ => Vec::new(),
            };
            let chip_list = chips(&tracks);
            let sel = parse_show(show.get().as_deref(), &chip_list);
            let plot = plot_for(flavor.get(), &fields_now, &sel, &chip_list);
            if let Some(ok) = plot_comparable(&plot) {
                comparable.set(Some(ok));
            }
        });
    }

    // A counter's day ranges draw its paired power sensor, so the labels take that one's unit.
    let house = use_context::<House>();
    let drawn_unit = Memo::new(move |_| {
        let id = entity_id.get();
        let plan = plan_fetch(
            &id,
            &window.get(),
            flavor.get(),
            power_pair.get().as_deref(),
        );
        drawn_unit(&plan, &id, unit.get(), |other| {
            house.and_then(|h| {
                h.entities
                    .with(|m| m.get(other).and_then(|e| e.unit.clone()))
            })
        })
    });

    // Each render reads `state` and `fields` and composes the right view.
    let kind_rx = kind;
    let unit_rx = drawn_unit;
    let lang = use_lang();
    view! {
        <div class="history-chart">
            {move || {
                // Read here, so a language flip redraws the labels without a refetch.
                let lang = lang();
                let win = window.get();
                let range = window_range(&win);
                let now_s = (crate::energy::now_ms() / 1000) as i64;
                let fields_now = fields.get();
                let entity_kind = field_kind.map_or(Kind::Generic, |k| k.get());
                let tracks = match &fields_now {
                    FieldsState::Ready(f) => f.tracks.clone(),
                    _ => Vec::new(),
                };
                let chip_list = chips(&tracks);
                let sel = parse_show(show.get().as_deref(), &chip_list);
                // The x domain of a field plot: the fields reply's own axis.
                let fspan = match &fields_now {
                    FieldsState::Ready(f) if f.to > f.from => Some((f.from, f.to)),
                    _ => None,
                };
                let fdomain = domain(&win, fspan, now_s);
                let dctx = dates_ctx(lang, &win, now_s, today.get());
                let name = dctx
                    .as_ref()
                    .map_or_else(|| range_name(lang, range).to_owned(), |c| c.name.clone());
                let cmp_all = compared.get();
                let cmp_state = cmp_all.ready().cloned();
                let plot = plot_for(flavor.get(), &fields_now, &sel, &chip_list);
                let entity_plot = matches!(plot, Plot::Bars | Plot::Headline { .. });
                let row = match on_show {
                    Some(on_show)
                        if chip_list.len() > 1 && matches!(fields_now, FieldsState::Ready(_)) =>
                    {
                        let dc = device_class.get();
                        let buttons = chip_list
                            .iter()
                            .map(|chip| {
                                let label = chip_label(lang, entity_kind, dc.as_deref(), &tracks, chip);
                                let on = sel.number.as_deref() == Some(chip.key.as_str())
                                    || sel.word.as_deref() == Some(chip.key.as_str());
                                let (chip, sel) = (chip.clone(), sel.clone());
                                view! {
                                    <button type="button" class="chip"
                                        class:chip--selected=on
                                        aria-pressed=on.to_string()
                                        on:click={move |_| on_show.run(show_param(&toggle(&sel, &chip)))}>
                                        {label}
                                    </button>
                                }
                            })
                            .collect_view();
                        Some(view! {
                            <div class="chips history-chart__chips" role="group"
                                aria-label=history_text(lang, HistoryText::ValuesShown)>
                                {buttons}
                            </div>
                        })
                    }
                    _ => None,
                };
                let body = match plot {
                    Plot::Loading => {
                        view! { <div class="history-chart__shimmer" aria-busy="true"></div> }.into_any()
                    }
                    Plot::Field { track, overlay } => {
                        let overlay = overlay_of(lang, entity_kind, &tracks, overlay, fdomain);
                        match tracks.get(track).and_then(field_series) {
                            Some((s, unit)) => {
                                let fixed = percent_scale(unit.as_deref());
                                let axis = axis_for(lang, dctx.as_ref(), range, fspan, fdomain.1, false);
                                render_series(SeriesView {
                                    lang, s, range, domain: fdomain, kind: field_series_kind(),
                                    unit, overlay, fixed, axis, name, dates: None, zoom: None,
                                }).into_any()
                            }
                            None => {
                                let axis = axis_for(lang, dctx.as_ref(), range, fspan, fdomain.1, false);
                                render_words(lang, range, fdomain, overlay, axis, name).into_any()
                            }
                        }
                    }
                    Plot::Words { track } => {
                        let overlay = overlay_of(lang, entity_kind, &tracks, Some(track), fdomain);
                        let axis = axis_for(lang, dctx.as_ref(), range, fspan, fdomain.1, false);
                        render_words(lang, range, fdomain, overlay, axis, name).into_any()
                    }
                    Plot::Bars | Plot::Headline { .. } => {
                        let overlay = match plot {
                            Plot::Headline { overlay } => {
                                overlay_of(lang, entity_kind, &tracks, overlay, fdomain)
                            }
                            _ => None,
                        };
                        match state.get() {
                        State::Loading => {
                            view! { <div class="history-chart__shimmer" aria-busy="true"></div> }.into_any()
                        }
                        State::NotRecorded => view! {
                            <p class="history-chart__empty">{history_text(lang, HistoryText::NotRecorded)}</p>
                        }.into_any(),
                        State::Unavailable => view! {
                            <p class="history-chart__err">{history_text(lang, HistoryText::Unavailable)}</p>
                        }.into_any(),
                        State::Error(msg) => error_block(lang, &msg, retry_bump).into_any(),
                        State::Series(s) => match headline_or_error(&fields_now, &s) {
                            Some(msg) => error_block(lang, &msg, retry_bump).into_any(),
                            None => {
                                let dom = domain(&win, s.span, now_s);
                                let cmp = match &cmp_state {
                                    Some(State::Series(c)) => Some(c),
                                    _ => None,
                                };
                                let dates = dctx.as_ref().map(|c| series_dates(c, &s, cmp));
                                // A point zooms like a bar, by the buckets the window would have.
                                let zoom_to = dctx.as_ref().and_then(|c| {
                                    let span = Span { from: c.req.from, to: c.req.to };
                                    on_zoom.filter(|_| zoom(c.unit, per_for(c.unit, span)).is_some())
                                });
                                let axis = axis_for(lang, dctx.as_ref(), range, s.span, dom.1, false);
                                render_series(SeriesView {
                                    lang, s, range, domain: dom, kind: kind_rx.get(), unit: unit_rx.get(),
                                    overlay, fixed: None, axis, name, dates, zoom: zoom_to,
                                }).into_any()
                            }
                        },
                        State::Bars(d) => {
                            let per = window_per(&win, flavor.get()).unwrap_or(DailyPer::Day);
                            match &dctx {
                                Some(c) => {
                                    let compared = match &cmp_state {
                                        Some(State::Bars(c)) => Some(c.clone()),
                                        _ => None,
                                    };
                                    render_bars_window(BarsWindow {
                                        lang,
                                        axis: axis_for(lang, Some(c), range, d.span, fdomain.1, per == DailyPer::Month),
                                        shown: d,
                                        compared,
                                        per,
                                        ctx: c.clone(),
                                        zoom: on_zoom.filter(|_| zoom(c.unit, per).is_some()),
                                    }).into_any()
                                }
                                None => render_bars(lang, d, range, per).into_any(),
                            }
                        }
                        }
                    }
                };
                let summary = (dctx.is_some() && entity_plot).then(|| {
                    view! {
                        <PeriodSummary lang=lang window=win.clone() shown=state.get()
                            compared=cmp_all.clone() kind=kind_rx.get() unit=unit_rx.get()
                            today=today.get() />
                    }
                });
                let export = (on_show.is_some() && entity_plot).then(|| {
                    let id = entity_id.get_untracked();
                    let plan = plan_fetch(&id, &win, flavor.get(), power_pair.get().as_deref());
                    let drawn = Drawn { entity: drawn_entity(&plan).to_owned(), unit: unit_rx.get() };
                    export_button(drawn, &win, now_s, &state.get())
                });
                view! { {row} {body} {summary} {export} }
            }}
        </div>
    }
}

/// The entity a chart's line or bars are of, and the unit of its readings.
struct Drawn {
    entity: String,
    unit: Option<String>,
}

/// The "Export CSV" button for what the chart draws, if it draws data. The file is named after
/// the drawn entity, which for a counter's day ranges is its paired power sensor.
fn export_button(
    drawn: Drawn,
    win: &ChartWindow,
    now_s: i64,
    state: &State,
) -> Option<impl IntoView + use<>> {
    use crate::components::csv_button::CsvButton;
    let per = window_per(win, Flavor::Counter).unwrap_or(DailyPer::Day);
    let Drawn { entity, unit } = drawn;
    let build: Callback<(), String> = match state.clone() {
        State::Series(s) => Callback::new(move |()| crate::csv::series_csv(&s, unit.as_deref())),
        State::Bars(d) => Callback::new(move |()| crate::csv::daily_csv(&d, per)),
        _ => return None,
    };
    let tag = match win {
        ChartWindow::Dates { shown, .. } => format!("{}-{}", shown.from, shown.to),
        ChartWindow::Preset(r) => format!("{r:?}-{}", crate::csv::day_of(now_s)),
    };
    Some(view! { <CsvButton name=crate::csv::file_name(&entity, &tag) make=build /> })
}

/// The kind a field's series is worded with: a plain continuous number, whatever the entity. A
/// field is never the entity's own state, so it takes none of the entity kind's wording.
fn field_series_kind() -> String {
    format!("{:?}", Kind::Sensor)
}

/// A fields reply with nothing in it.
fn no_fields() -> HistoryFields {
    HistoryFields {
        from: 0,
        to: 0,
        tracks: Vec::new(),
    }
}

/// The load error with its Retry button, which refetches the series and the fields.
fn error_block(lang: Lang, msg: &str, retry_bump: RwSignal<u32>) -> impl IntoView {
    view! {
        <div class="history-chart__err">
            <p>{load_error(lang, msg)}</p>
            <button type="button" class="chip" on:click=move |_| retry_bump.update(|v| *v += 1)>
                {history_text(lang, HistoryText::Retry)}
            </button>
        </div>
    }
}

mod bars;
mod overlay;
mod pointer;
mod series;

use bars::render_bars;
use overlay::{overlay_of, render_words};
pub(crate) use pointer::{pct, pointer_frac};
pub(crate) use series::near_end;
use series::{SeriesView, render_series};

#[cfg(test)]
use overlay::period_style;
#[cfg(test)]
use series::{
    bucket_end, compared_hold, gradient_markup, is_bucketed, next_gradient_id, nice_input,
    series_min_max, series_tip, shows_band,
};

#[cfg(test)]
mod tests;
