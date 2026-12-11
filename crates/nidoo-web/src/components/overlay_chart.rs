//! Several entities' history on one time axis: one stacked panel per unit, a colour per entity
//! and one cursor across every panel.

use std::collections::HashMap;

use leptos::html;
use leptos::prelude::*;

use crate::api::history::{
    HistoryApiError, fetch_fields, fetch_fields_window, fetch_series, fetch_series_window,
};
use crate::components::history_chart::ChartWindow;
use crate::components::history_chart::compare::{axis_for, axis_x, dates_ctx, now_mark};
use crate::components::history_chart::format::tooltip_time;
use crate::components::history_chart::geom::tooltip_flips;
use crate::components::history_chart::view::{pct, pointer_frac};
use crate::components::history_chart::window::{domain, window_range};
use crate::format::{area_name, shown_name};
use crate::history_overlay::{
    Panel, PanelKey, Pt, SeriesInfo, color_slot, field_points, info_of, overlay_field,
    panel_geometry, panels, series_label, time_at, value_at, value_text, y_frac,
};
use crate::house::House;
use crate::i18n::history::{HistoryText, history_text, load_error};
use crate::i18n::use_lang;
use nidoo_core::model::UNASSIGNED_AREA;

const VIEW_W: f64 = 400.0;
const VIEW_H: f64 = 150.0;

/// What one picked entity's fetch has given so far.
#[derive(Clone, Debug, PartialEq)]
enum Slot {
    Loading,
    /// Points, bucket seconds, and the reply's `[start, end]` for a date window.
    Ready(Vec<Pt>, i64, Option<(i64, i64)>),
    NotRecorded,
    Unavailable,
    Error(String),
}

/// A picked entity and the field drawn for it ([`overlay_field`]), `None` for its series.
type Key = (String, Option<&'static str>);

/// An entity's points over `window`: its series, or the number track of its overlay field.
async fn load((id, field): &Key, window: &ChartWindow) -> Slot {
    let reply = match (field, window) {
        (None, ChartWindow::Preset(r)) => fetch_series(id, *r).await,
        (None, ChartWindow::Dates { shown, .. }) => fetch_series_window(id, shown).await,
        (Some(f), w) => {
            let fields = match w {
                ChartWindow::Preset(r) => fetch_fields(id, *r).await,
                ChartWindow::Dates { shown, .. } => fetch_fields_window(id, shown).await,
            };
            // Like a series reply: a date window's span, none for a preset.
            let span = |from, to| matches!(w, ChartWindow::Dates { .. }).then_some((from, to));
            fields.map(|r| {
                let (points, window) = field_points(&r, f).unwrap_or_default();
                nidoo_api::HistorySeries {
                    points,
                    window,
                    span: span(r.from, r.to),
                }
            })
        }
    };
    match reply {
        Ok(s) if s.points.is_empty() => Slot::NotRecorded,
        Ok(s) => Slot::Ready(s.points, s.window, s.span),
        Err(HistoryApiError::NotRecorded | HistoryApiError::NoGridMeter) => Slot::NotRecorded,
        Err(HistoryApiError::Unavailable) => Slot::Unavailable,
        Err(HistoryApiError::BadRequest(m) | HistoryApiError::Other(m)) => Slot::Error(m),
    }
}

/// One picked entity as the panels and the tooltip need it.
#[derive(Clone, Debug)]
struct Member {
    colour: usize,
    name: String,
    info: SeriesInfo,
    slot: Slot,
}

fn panel_title(lang: crate::i18n::Lang, key: &PanelKey) -> String {
    match key {
        PanelKey::Unit(u) => u.clone(),
        PanelKey::OnOff => history_text(lang, HistoryText::OnOffPanel).to_owned(),
        PanelKey::NoUnit => history_text(lang, HistoryText::NoUnitPanel).to_owned(),
    }
}

/// The series of `ids` over `window`, one panel per unit, all on the same x axis.
#[component]
pub fn OverlayChart(
    /// The picked ids, in pick order.
    #[prop(into)]
    ids: Signal<Vec<String>>,
    /// A preset range, or a date window without a comparison.
    #[prop(into)]
    window: Signal<ChartWindow>,
) -> impl IntoView {
    let house = expect_context::<House>();
    let lang = use_lang();
    let slots = RwSignal::new(HashMap::<Key, Slot>::new());
    // A reply for an older window must not land in the current one.
    let epoch = StoredValue::new(0u32);
    // What to fetch per pick. A vacuum opened by its URL before the entities arrive is asked as
    // a series first, then again by its battery once its kind is known.
    let keys = Memo::new(move |_| {
        house.entities.with(|m| {
            ids.get()
                .into_iter()
                .map(|id| {
                    let field = m.get(&id).and_then(|e| overlay_field(e.kind));
                    (id, field)
                })
                .collect::<Vec<Key>>()
        })
    });

    Effect::new(move |prev: Option<ChartWindow>| {
        let w = window.get();
        let wanted = keys.get();
        if prev.as_ref() != Some(&w) {
            epoch.update_value(|n| *n += 1);
            slots.update(|m| m.clear());
        }
        slots.update(|m| m.retain(|key, _| wanted.contains(key)));
        let mine = epoch.get_value();
        let fresh: Vec<Key> = slots.with_untracked(|m| {
            wanted
                .iter()
                .filter(|key| !m.contains_key(*key))
                .cloned()
                .collect()
        });
        for key in fresh {
            slots.update(|m| {
                m.insert(key.clone(), Slot::Loading);
            });
            let w = w.clone();
            leptos::task::spawn_local(async move {
                let slot = load(&key, &w).await;
                if epoch.try_get_value() != Some(mine) {
                    return;
                }
                slots.try_update(|m| {
                    // Left alone when the pick was dropped meanwhile.
                    if let Some(s) = m.get_mut(&key) {
                        *s = slot;
                    }
                });
            });
        }
        w
    });

    // Names and panels only change with the picks and the language, not with every state
    // change of the house.
    let meta = Memo::new(move |_| {
        let lang = lang();
        house.entities.with(|m| {
            ids.get()
                .iter()
                .map(|id| {
                    let e = m.get(id);
                    let name = e.map_or_else(
                        || id.clone(),
                        |e| {
                            let room = (e.area != UNASSIGNED_AREA)
                                .then(|| {
                                    house.areas.with(|areas| {
                                        areas
                                            .iter()
                                            .find(|a| a.id == e.area)
                                            .map(|a| area_name(lang, &a.id, &a.name))
                                    })
                                })
                                .flatten();
                            series_label(shown_name(lang, e), room.as_deref())
                        },
                    );
                    (info_of(id, e), name)
                })
                .collect::<Vec<_>>()
        })
    });

    let dom = Memo::new(move |_| {
        let span = slots.with(|m| {
            keys.with(|keys| {
                keys.iter().find_map(|key| match m.get(key) {
                    Some(Slot::Ready(_, _, span)) => *span,
                    _ => None,
                })
            })
        });
        domain(&window.get(), span, (crate::energy::now_ms() / 1000) as i64)
    });

    // The shared cursor: a fraction of the plot width, and the panel it is over.
    let hover = RwSignal::new(None::<f64>);
    let active = RwSignal::new(0usize);

    view! {
        {move || {
            let lang = lang();
            let picked = meta.get();
            if picked.is_empty() {
                return ().into_any();
            }
            let w = window.get();
            let (t0, t1) = dom.get();
            let members: Vec<Member> = slots.with(|m| {
                picked
                    .iter()
                    .enumerate()
                    .map(|(i, (info, name))| Member {
                        colour: color_slot(i),
                        name: name.clone(),
                        info: info.clone(),
                        slot: m
                            .get(&(info.id.clone(), info.field))
                            .cloned()
                            .unwrap_or(Slot::Loading),
                    })
                    .collect()
            });
            let infos: Vec<SeriesInfo> = members.iter().map(|m| m.info.clone()).collect();
            let groups = panels(&infos);
            let last = groups.len().saturating_sub(1);
            let span = members.iter().find_map(|m| match &m.slot {
                Slot::Ready(_, _, span) => *span,
                _ => None,
            });
            let range = window_range(&w);
            let now = (crate::energy::now_ms() / 1000) as i64;
            let ctx = dates_ctx(lang, &w, now, None);
            let now_frac = ctx.as_ref().and_then(|c| c.now_frac(span));
            let mut axis = Some(axis_for(lang, ctx.as_ref(), range, span, t1, false));
            let all = StoredValue::new(members);
            let panels_view = groups
                .into_iter()
                .enumerate()
                .map(|(pi, g)| {
                    let axis = if pi == last { axis.take() } else { None };
                    panel_view(PanelArgs {
                        lang,
                        index: pi,
                        group: g,
                        all,
                        t0,
                        t1,
                        range,
                        now,
                        now_frac,
                        axis,
                        hover,
                        active,
                    })
                })
                .collect::<Vec<_>>();
            view! { <div class="overlay-chart">{panels_view}</div> }.into_any()
        }}
    }
}

struct PanelArgs {
    lang: crate::i18n::Lang,
    index: usize,
    group: Panel,
    all: StoredValue<Vec<Member>>,
    t0: i64,
    t1: i64,
    range: nidoo_api::HistoryRange,
    now: i64,
    now_frac: Option<f64>,
    axis: Option<crate::components::history_chart::compare::Axis>,
    hover: RwSignal<Option<f64>>,
    active: RwSignal<usize>,
}

fn status_of(lang: crate::i18n::Lang, slot: &Slot) -> Option<String> {
    match slot {
        Slot::Loading | Slot::Ready(..) => None,
        Slot::NotRecorded => Some(history_text(lang, HistoryText::NotRecorded).to_owned()),
        Slot::Unavailable => Some(history_text(lang, HistoryText::Unavailable).to_owned()),
        Slot::Error(m) => Some(load_error(lang, m)),
    }
}

fn panel_view(a: PanelArgs) -> impl IntoView {
    let PanelArgs {
        lang,
        index,
        group,
        all,
        t0,
        t1,
        range,
        now,
        now_frac,
        axis,
        hover,
        active,
    } = a;
    let title = panel_title(lang, &group.key);
    let discrete = group.key == PanelKey::OnOff;
    let members: Vec<(usize, Member)> =
        all.with_value(|all| group.members.iter().map(|&i| (i, all[i].clone())).collect());
    let keys = members
        .iter()
        .map(|(_, m)| {
            let status = status_of(lang, &m.slot);
            let loading = m.slot == Slot::Loading;
            view! {
                <span class="overlay-chart__key" class:overlay-chart__key--loading=loading>
                    <i class=format!("overlay-chart__swatch overlay-chart__c{}", m.colour)
                        aria-hidden="true"></i>
                    {m.name.clone()}
                    {status.map(|s| view! { <span class="overlay-chart__status">{s}</span> })}
                </span>
            }
        })
        .collect::<Vec<_>>();
    let drawn: Vec<(usize, &[Pt])> = members
        .iter()
        .filter_map(|(i, m)| match &m.slot {
            Slot::Ready(pts, _, _) => Some((*i, pts.as_slice())),
            _ => None,
        })
        .collect();
    let loading = members.iter().any(|(_, m)| m.slot == Slot::Loading);
    let plot = if drawn.is_empty() {
        loading.then(|| {
            view! { <div class="history-chart__shimmer overlay-chart__shimmer" aria-busy="true"></div> }
                .into_any()
        })
    } else {
        let geo = panel_geometry(lang, discrete, &drawn, (t0, t1), now_frac, VIEW_W, VIEW_H);
        let scale = geo.scale;
        let lines = geo
            .lines
            .iter()
            .map(|(i, d)| {
                let colour = all.with_value(|all| all[*i].colour);
                view! {
                    <path d=d.clone()
                        class=format!("overlay-chart__line overlay-chart__c{colour}")
                        fill="none" />
                }
            })
            .collect::<Vec<_>>();
        let grid = geo
            .grid
            .iter()
            .map(|y| {
                view! {
                    <line x1="0" y1=(y * VIEW_H).to_string() x2=VIEW_W.to_string()
                        y2=(y * VIEW_H).to_string() class="history-chart__grid" />
                }
            })
            .collect::<Vec<_>>();
        let labels = geo
            .labels
            .into_iter()
            .map(|(y, l)| view! { <span style=format!("top: {}", pct(y))>{l}</span> })
            .collect::<Vec<_>>();
        let node = NodeRef::<html::Div>::new();
        let track = move |ev: web_sys::PointerEvent| {
            if let Some(f) = pointer_frac(&node, &ev) {
                active.set(index);
                hover.set(Some(f));
            }
        };
        let dots = members
            .iter()
            .filter(|(_, m)| matches!(m.slot, Slot::Ready(..)))
            .map(|(i, m)| {
                let i = *i;
                let colour = m.colour;
                let at = move || {
                    let f = hover.get()?;
                    all.with_value(|all| match &all[i].slot {
                        Slot::Ready(pts, win, _) => {
                            let v = value_at(pts, time_at(f, t0, t1), *win)?;
                            Some(format!("left: {}; top: {}", pct(f), pct(y_frac(scale, v))))
                        }
                        _ => None,
                    })
                };
                view! {
                    <div class=format!("overlay-chart__dot overlay-chart__c{colour}")
                        hidden=move || at().is_none()
                        style={move || at().unwrap_or_default()}></div>
                }
            })
            .collect::<Vec<_>>();
        let tip = move || {
            let f = hover.get()?;
            let t = time_at(f, t0, t1);
            let rows = all.with_value(|all| {
                all.iter()
                    .map(|m| {
                        let value = match &m.slot {
                            Slot::Ready(pts, win, _) => {
                                value_at(pts, t, *win).map(|v| value_text(lang, v, &m.info))
                            }
                            _ => None,
                        };
                        view! {
                            <span class="overlay-chart__tip-row">
                                <i class=format!(
                                    "overlay-chart__swatch overlay-chart__c{}", m.colour
                                ) aria-hidden="true"></i>
                                <span class="overlay-chart__tip-name">{m.name.clone()}</span>
                                <span class="overlay-chart__tip-value">
                                    {value.unwrap_or_else(|| "\u{2014}".to_owned())}
                                </span>
                            </span>
                        }
                    })
                    .collect::<Vec<_>>()
            });
            Some(view! {
                <span class="history-chart__tip-time">{tooltip_time(lang, range, t, now)}</span>
                {rows}
            })
        };
        Some(
            view! {
                <div class="overlay-chart__plot" node_ref=node
                    on:pointermove=track on:pointerdown=track
                    on:pointerleave=move |_| hover.set(None)
                    on:pointercancel=move |_| hover.set(None)>
                    <svg class="history-chart__svg" viewBox=format!("0 0 {VIEW_W} {VIEW_H}")
                        preserveAspectRatio="none" role="img">
                        {grid}
                        {lines}
                    </svg>
                    {now_mark(now_frac)}
                    <div class="history-chart__axis-y">{labels}</div>
                    <div class="overlay-chart__cursor"
                        hidden=move || hover.get().is_none()
                        style={move || hover.get().map(|f| format!("left: {}", pct(f))).unwrap_or_default()}></div>
                    {dots}
                    <div class="overlay-chart__tip"
                        hidden=move || hover.get().is_none() || active.get() != index
                        class:overlay-chart__tip--left=move || hover.get().is_some_and(tooltip_flips)
                        style={move || hover.get().map(|f| format!("left: {}", pct(f))).unwrap_or_default()}>
                        {tip}
                    </div>
                </div>
            }
            .into_any(),
        )
    };
    view! {
        <section class="overlay-chart__panel">
            <div class="overlay-chart__head">
                <span class="overlay-chart__title">{title}</span>
                {keys}
            </div>
            <div class="history-chart__inset">
                {plot}
                {axis.map(axis_x)}
            </div>
        </section>
    }
}
