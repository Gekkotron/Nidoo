//! The pure logic behind the history overlay page: the URL state, which entities the picker
//! offers, grouping the picked ones into one panel per unit, colours, shared y scales and the
//! values under the cursor. The component only renders what this computes.

use nidoo_api::{EntityView, HistoryFields, TrackData};
use nidoo_core::energy::EnergyUnits;
use nidoo_core::history::num_of;
use nidoo_core::model::Kind;

use crate::api::encode_id;
use crate::components::history_chart::geom::{
    NiceScale, SmoothPath, StepPath, YScale, nearest_index, nice_scale, smooth_path_held,
    step_decimals, step_path_held, y_scale,
};
use crate::history_period::{PeriodState, period_query};
use crate::i18n::Lang;
use crate::i18n::format as fmt;
use crate::i18n::states;

#[cfg(test)]
mod tests;

/// The most entities the page overlays.
pub const MAX_IDS: usize = 8;
/// How many distinct series colours the theme provides.
pub const COLOR_SLOTS: usize = 8;

/// A series point: `(time in seconds, mean, min, max)`.
pub type Pt = (i64, f64, f64, f64);

/// The picked ids from the repeated `id` query values, in order: blanks and duplicates dropped,
/// at most [`MAX_IDS`] kept.
pub fn parse_ids(values: &[String]) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for v in values {
        if v.trim().is_empty() || ids.contains(v) {
            continue;
        }
        ids.push(v.clone());
        if ids.len() == MAX_IDS {
            break;
        }
    }
    ids
}

/// The page's address: `/history?<period_query>` then `&id=<encoded id>` per id, in order.
/// Never writes `vs` or `show`.
pub fn overlay_path(ids: &[String], s: &PeriodState) -> String {
    let mut path = format!("/history?{}", period_query(s));
    for id in ids {
        path.push_str("&id=");
        path.push_str(&encode_id(id));
    }
    path
}

/// The field a vacuum is drawn by: its headline is a word, its battery the number to compare.
pub const BATTERY: &str = "battery";

/// The field the page draws for an entity of `kind` in place of its headline series, which it
/// does not have: a vacuum's battery.
pub fn overlay_field(kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::Vacuum => Some(BATTERY),
        _ => None,
    }
}

/// Whether the picker offers this entity: it has a numeric series (or an [`overlay_field`]) and
/// is not an energy counter.
pub fn chartable(e: &EntityView) -> bool {
    match e.kind {
        Kind::Climate
        | Kind::WaterHeater
        | Kind::Cover
        | Kind::Light
        | Kind::Switch
        | Kind::BinarySensor
        | Kind::Vacuum => true,
        Kind::Sensor | Kind::Number | Kind::Generic => {
            num_of(&e.state.value).is_some() && EnergyUnits::factor(e.unit.as_deref()).is_none()
        }
        Kind::AlarmPanel | Kind::Select | Kind::Button | Kind::MediaPlayer => false,
    }
}

/// Whether the picker lists this entity without the Diagnostic chip: a battery, the diagnostic
/// reading people actually chart.
pub fn diagnostic_ok(e: &EntityView) -> bool {
    e.device_class.as_deref() == Some(BATTERY) && chartable(e)
}

/// The ids of the other chartable entities of `id`'s device, its battery first, then by id.
pub fn siblings(
    entities: &std::collections::BTreeMap<String, EntityView>,
    id: &str,
) -> Vec<String> {
    let Some(device) = entities.get(id).and_then(|e| e.device_id.as_deref()) else {
        return Vec::new();
    };
    let mut out: Vec<&EntityView> = entities
        .values()
        .filter(|e| e.id != id && e.device_id.as_deref() == Some(device) && chartable(e))
        .collect();
    out.sort_by_key(|e| (e.device_class.as_deref() != Some(BATTERY), e.id.clone()));
    out.into_iter().map(|e| e.id.clone()).collect()
}

/// Which panel a series is drawn in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PanelKey {
    /// Numbers sharing a unit.
    Unit(String),
    /// Lights, switches and binary sensors.
    OnOff,
    /// Numbers without a unit.
    NoUnit,
}

/// What the page needs to know about a picked entity to place it.
#[derive(Clone, Debug, PartialEq)]
pub struct SeriesInfo {
    pub id: String,
    pub key: PanelKey,
    pub discrete: bool,
    /// The field drawn in place of the headline series; see [`overlay_field`].
    pub field: Option<&'static str>,
}

/// Light, Switch, BinarySensor go to the on/off panel; a cover and a vacuum's battery to `%`;
/// anything else to its unit when it has one, a climate or water heater without one to `°C`.
/// An unknown entity has no unit and is not discrete.
pub fn info_of(id: &str, e: Option<&EntityView>) -> SeriesInfo {
    let (key, discrete) = match e {
        None => (PanelKey::NoUnit, false),
        Some(e) => match e.kind {
            Kind::Light | Kind::Switch | Kind::BinarySensor => (PanelKey::OnOff, true),
            Kind::Cover | Kind::Vacuum => (PanelKey::Unit("%".to_owned()), false),
            kind => match e.unit.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
                Some(u) => (PanelKey::Unit(u.to_owned()), false),
                // Their series is the current temperature, and AC units report no unit: they
                // belong with the room thermometers.
                None if matches!(kind, Kind::Climate | Kind::WaterHeater) => {
                    (PanelKey::Unit("°C".to_owned()), false)
                }
                None => (PanelKey::NoUnit, false),
            },
        },
    };
    SeriesInfo {
        id: id.to_owned(),
        key,
        discrete,
        field: e.and_then(|e| overlay_field(e.kind)),
    }
}

/// The points and bucket seconds of the number track of `field` in a fields reply.
pub fn field_points(fields: &HistoryFields, field: &str) -> Option<(Vec<Pt>, i64)> {
    fields.tracks.iter().find_map(|t| match &t.data {
        TrackData::Number { window, points } if t.field.as_deref() == Some(field) => {
            Some((points.clone(), *window))
        }
        _ => None,
    })
}

/// One stacked panel: its key and which infos it draws.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub key: PanelKey,
    /// Indexes into the infos slice.
    pub members: Vec<usize>,
}

/// Group by key, panels in order of first appearance, members in input order.
pub fn panels(infos: &[SeriesInfo]) -> Vec<Panel> {
    let mut out: Vec<Panel> = Vec::new();
    for (i, info) in infos.iter().enumerate() {
        match out.iter_mut().find(|p| p.key == info.key) {
            Some(p) => p.members.push(i),
            None => out.push(Panel {
                key: info.key.clone(),
                members: vec![i],
            }),
        }
    }
    out
}

/// How the key and the tooltip name a series: its room first, when it has one, so two entities
/// with the same name ("thermometer") in different rooms stay apart.
pub fn series_label(name: &str, room: Option<&str>) -> String {
    match room.map(str::trim).filter(|r| !r.is_empty()) {
        Some(room) => format!("{room}\u{a0}· {name}"),
        None => name.to_owned(),
    }
}

/// The colour slot of the entity at `index` in the picked list.
pub fn color_slot(index: usize) -> usize {
    index % COLOR_SLOTS
}

/// One panel's drawing, in viewBox units and fractions of the plot.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelGeometry {
    /// `(member index into infos, SVG path d)` for each member with points.
    pub lines: Vec<(usize, String)>,
    /// y labels as `(fraction down from the top, text)`.
    pub labels: Vec<(f64, String)>,
    /// Grid lines as fractions down from the top.
    pub grid: Vec<f64>,
    /// The y extent the lines are drawn on; see [`y_frac`].
    pub scale: YScale,
}

/// Where `v` sits on `scale`, as a fraction down from the top of the plot.
pub fn y_frac(scale: YScale, v: f64) -> f64 {
    let span = (scale.max - scale.min).max(f64::EPSILON);
    1.0 - (v - scale.min) / span
}

/// One panel's lines on a shared y scale for the x domain `(t_start, t_end)` in a view of
/// `view_w` x `view_h`. Means only: min and max are folded onto the mean, so there is no band.
/// A discrete panel has a fixed 0..1 scale, two On/Off labels and step lines; the others use a
/// nice scale over every member's means and smooth lines. `hold` is where a running period has
/// got to, as a fraction of the width: each line holds its last value that far and no further.
/// `None` (a period that is over, or a preset ending now) holds it to the right edge.
pub fn panel_geometry(
    lang: Lang,
    discrete: bool,
    members: &[(usize, &[Pt])],
    (t_start, t_end): (i64, i64),
    hold: Option<f64>,
    view_w: f64,
    view_h: f64,
) -> PanelGeometry {
    let hold_px = hold.map_or(view_w, |f| f.clamp(0.0, 1.0) * view_w);
    let folded: Vec<(usize, Vec<Pt>)> = members
        .iter()
        .filter(|(_, pts)| !pts.is_empty())
        .map(|&(i, pts)| (i, pts.iter().map(|p| (p.0, p.1, p.1, p.1)).collect()))
        .collect();
    if discrete {
        let scale = YScale { min: 0.0, max: 1.0 };
        let lines = folded
            .iter()
            .map(|(i, pts)| {
                let StepPath { d, .. } =
                    step_path_held(pts, scale, t_start, t_end, view_w, hold_px, view_h);
                (*i, d)
            })
            .collect();
        return PanelGeometry {
            lines,
            labels: vec![
                (0.0, states::on_off(lang, false, true).to_owned()),
                (1.0, states::on_off(lang, false, false).to_owned()),
            ],
            grid: vec![0.0, 1.0],
            scale,
        };
    }
    let all: Vec<Pt> = folded
        .iter()
        .flat_map(|(_, pts)| pts.iter().copied())
        .collect();
    let (lo, hi) = all
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(p.1), hi.max(p.1))
        });
    let NiceScale { scale, ticks, step } = nice_scale(if hi > lo {
        YScale { min: lo, max: hi }
    } else {
        y_scale(&all)
    });
    let span = (scale.max - scale.min).max(f64::EPSILON);
    let at = |v: f64| 1.0 - (v - scale.min) / span;
    let decimals = step_decimals(step);
    PanelGeometry {
        lines: folded
            .iter()
            .map(|(i, pts)| {
                let SmoothPath { line, .. } =
                    smooth_path_held(pts, scale, t_start, t_end, view_w, hold_px, view_h);
                (*i, line)
            })
            .collect(),
        labels: ticks
            .iter()
            .map(|&v| (at(v), fmt::decimal_grouped(lang, v, decimals)))
            .collect(),
        grid: ticks.iter().map(|&v| at(v)).collect(),
        scale,
    }
}

/// The time at fraction `frac` (clamped to 0..=1) of `t_start..t_end`.
pub fn time_at(frac: f64, t_start: i64, t_end: i64) -> i64 {
    let f = if frac.is_finite() {
        frac.clamp(0.0, 1.0)
    } else {
        0.0
    };
    t_start + ((t_end - t_start) as f64 * f).round() as i64
}

/// The mean of the point nearest to `t`, or `None` when `points` is empty or that point is more
/// than `window` seconds away.
pub fn value_at(points: &[Pt], t: i64, window: i64) -> Option<f64> {
    let xs: Vec<f64> = points.iter().map(|p| p.0 as f64).collect();
    let p = points.get(nearest_index(&xs, t as f64)?)?;
    ((p.0 - t).abs() <= window).then_some(p.1)
}

/// The value as the tooltip shows it: the On/Off word on the on/off panel, otherwise the number
/// (one decimal under 100, none above) followed by a non-breaking space and the unit.
pub fn value_text(lang: Lang, v: f64, info: &SeriesInfo) -> String {
    if info.key == PanelKey::OnOff {
        return states::on_off(lang, false, v >= 0.5).to_owned();
    }
    let decimals = if v.abs() < 100.0 { 1 } else { 0 };
    let n = fmt::decimal_grouped(lang, v, decimals);
    match &info.key {
        PanelKey::Unit(u) => format!("{n}\u{a0}{u}"),
        _ => n,
    }
}
