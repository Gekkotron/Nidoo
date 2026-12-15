//! Wire types for the `/api/v1/history/*` routes and the MCP `get_history` tool.
//!
//! The shapes are compact so a long window stays small: points are packed tuples (JSON arrays
//! on the wire), windows and times are unix seconds, and absent timestamps serialise as `null`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::cost::DayCost;

use nidoo_core::flow::Scalar;
pub use nidoo_core::history::buckets::EnergyKind;

/// Named chart ranges and their window / span, in seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum HistoryRange {
    #[serde(rename = "1h")]
    Hour,
    #[serde(rename = "6h")]
    SixHours,
    #[serde(rename = "24h")]
    Day,
    #[serde(rename = "7d")]
    Week,
    #[serde(rename = "30d")]
    Month,
    #[serde(rename = "1y")]
    Year,
}

impl HistoryRange {
    pub fn window_secs(self) -> i64 {
        match self {
            HistoryRange::Hour => 60,
            HistoryRange::SixHours => 300,
            HistoryRange::Day => 600,
            HistoryRange::Week => 3_600,
            HistoryRange::Month => 18_000,
            HistoryRange::Year => 86_400,
        }
    }

    pub fn span_secs(self) -> i64 {
        match self {
            HistoryRange::Hour => 3_600,
            HistoryRange::SixHours => 21_600,
            HistoryRange::Day => 86_400,
            HistoryRange::Week => 604_800,
            HistoryRange::Month => 2_592_000,
            HistoryRange::Year => 31_536_000,
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "1h" => Some(HistoryRange::Hour),
            "6h" => Some(HistoryRange::SixHours),
            "24h" => Some(HistoryRange::Day),
            "7d" => Some(HistoryRange::Week),
            "30d" => Some(HistoryRange::Month),
            "1y" => Some(HistoryRange::Year),
            _ => None,
        }
    }
}

/// A chart series: window width in seconds, then one `[t, mean, min, max]` per point.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HistorySeries {
    pub window: i64,
    pub points: Vec<(i64, f64, f64, f64)>,
    /// `[start, end]` unix seconds of a date-window request; absent for a preset range.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<(i64, i64)>,
}

/// How a daily kWh series is bucketed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DailyPer {
    Hour,
    #[default]
    Day,
    Month,
}

impl DailyPer {
    pub fn parse(s: &str) -> Option<DailyPer> {
        match s {
            "hour" => Some(DailyPer::Hour),
            "day" => Some(DailyPer::Day),
            "month" => Some(DailyPer::Month),
            _ => None,
        }
    }
}

/// The dates history covers: the first day with data (if any) and the house's current date,
/// both `YYYY-MM-DD`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HistoryExtent {
    pub first_date: Option<String>,
    pub today: String,
}

/// `GET /history/fields?entity=&range=`: every value of one entity over `range`, one track
/// each, on the shared time axis `[from, to)` (unix seconds). The headline value comes first,
/// then the entity's fields (a vacuum's `battery`, a light's `brightness` …).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HistoryFields {
    pub from: i64,
    pub to: i64,
    pub tracks: Vec<FieldTrack>,
}

/// One value of an entity over a [`HistoryFields`] window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FieldTrack {
    /// The field's name (`battery` …); absent for the entity's headline value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    pub data: TrackData,
}

/// How a track is drawn: numbers as a line, anything else as bands of equal value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TrackData {
    /// One `[t, mean, min, max]` per `window` seconds, as [`HistorySeries`]; windows with no
    /// known value are left out.
    Number {
        window: i64,
        points: Vec<(i64, f64, f64, f64)>,
    },
    /// `[t, value]` at each change, oldest first. The first entry is at `from` and carries the
    /// value already held then; each value lasts until the next entry or `to`. `null` means
    /// unknown (not reported yet, or a state without this field).
    Steps { changes: Vec<(i64, Option<Scalar>)> },
}

/// kWh per calendar day in the house zone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HistoryDaily {
    pub days: Vec<(i64, f64)>,
    /// `[start, end]` unix seconds of a date-window request; absent for a preset range.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<(i64, i64)>,
}

/// kWh since local midnight for the current day.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HistoryToday {
    pub kwh: Option<f64>,
    pub since: i64,
}

/// One entity's `last_change` row: the latest value time if any, and whether the entity
/// has rows at all.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LastChangeItem {
    pub changed_at: Option<i64>,
    pub recorded: bool,
}

/// `GET /history/last_change` reply, one item per requested id in order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LastChange {
    pub items: Vec<LastChangeItem>,
}

/// One half hour of `GET /history/grid_day`: kWh bought off-peak and peak, kWh sold.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GridSlot {
    /// Slot start, unix seconds.
    pub start: i64,
    /// Slot start as house-local `HH:MM`.
    pub local: String,
    pub off_peak: f64,
    pub peak: f64,
    pub export: f64,
}

/// The day's sums of [`GridSlot`]s.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GridTotals {
    pub off_peak: f64,
    pub peak: f64,
    pub export: f64,
}

/// What crossed the grid meter on one house-local day.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GridDay {
    /// The day shown, `YYYY-MM-DD`.
    pub date: String,
    /// The house's current date.
    pub today: String,
    /// The first day with a bought reading, if any.
    pub first_date: Option<String>,
    /// Half hours in the full day (46, 48 or 50), also when `slots` stops at now.
    pub day_slots: usize,
    pub slots: Vec<GridSlot>,
    /// Off-peak periods of the day, `[from, to)` unix seconds.
    pub bands: Vec<(i64, i64)>,
    pub totals: GridTotals,
    /// An export counter exists.
    pub has_export: bool,
    /// Off-peak windows are set for that day.
    pub tariffs: bool,
    /// What the day cost, when a currency and a price period cover it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<DayCost>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn series_serialises_points_as_arrays() {
        let series = HistorySeries {
            window: 600,
            points: vec![(1, 2.0, 1.0, 3.0)],
            span: None,
        };
        assert_eq!(
            serde_json::to_value(&series).unwrap(),
            json!({"window": 600, "points": [[1, 2.0, 1.0, 3.0]]})
        );
    }

    #[test]
    fn daily_per_parses_and_serialises() {
        assert_eq!(DailyPer::parse("month"), Some(DailyPer::Month));
        assert_eq!(DailyPer::parse("week"), None);
        assert_eq!(DailyPer::default(), DailyPer::Day);
        assert_eq!(serde_json::to_value(DailyPer::Hour).unwrap(), json!("hour"));
    }

    #[test]
    fn grid_day_omits_cost_when_none() {
        let day = GridDay {
            date: "2026-12-01".into(),
            today: "2026-12-14".into(),
            first_date: None,
            day_slots: 48,
            slots: vec![],
            bands: vec![],
            totals: GridTotals {
                off_peak: 0.0,
                peak: 0.0,
                export: 0.0,
            },
            has_export: false,
            tariffs: false,
            cost: None,
        };
        assert!(serde_json::to_value(&day).unwrap().get("cost").is_none());
    }

    #[test]
    fn series_span_is_omitted_when_none() {
        let mut series = HistorySeries {
            window: 600,
            points: vec![(1, 2.0, 1.0, 3.0)],
            span: None,
        };
        assert_eq!(
            serde_json::to_string(&series).unwrap(),
            r#"{"window":600,"points":[[1,2.0,1.0,3.0]]}"#
        );
        series.span = Some((10, 20));
        assert_eq!(
            serde_json::to_value(&series).unwrap()["span"],
            json!([10, 20])
        );
        let back: HistorySeries = serde_json::from_str(r#"{"window":600,"points":[]}"#).unwrap();
        assert_eq!(back.span, None);
    }

    #[test]
    fn extent_serialises_dates() {
        let extent = HistoryExtent {
            first_date: None,
            today: "2026-11-26".into(),
        };
        assert_eq!(
            serde_json::to_string(&extent).unwrap(),
            r#"{"first_date":null,"today":"2026-11-26"}"#
        );
    }

    #[test]
    fn range_parses_wire_names() {
        assert_eq!(HistoryRange::parse("1y"), Some(HistoryRange::Year));
        assert_eq!(HistoryRange::parse("24h"), Some(HistoryRange::Day));
        assert_eq!(HistoryRange::parse("1h"), Some(HistoryRange::Hour));
        assert_eq!(HistoryRange::parse("6h"), Some(HistoryRange::SixHours));
        assert_eq!(HistoryRange::parse("2d"), None);
    }

    #[test]
    fn short_ranges_have_window_and_span() {
        assert_eq!(HistoryRange::Hour.window_secs(), 60);
        assert_eq!(HistoryRange::Hour.span_secs(), 3_600);
        assert_eq!(HistoryRange::SixHours.window_secs(), 300);
        assert_eq!(HistoryRange::SixHours.span_secs(), 21_600);
    }

    #[test]
    fn short_ranges_use_wire_names() {
        assert_eq!(
            serde_json::to_value(HistoryRange::Hour).unwrap(),
            json!("1h")
        );
        assert_eq!(
            serde_json::from_value::<HistoryRange>(json!("6h")).unwrap(),
            HistoryRange::SixHours
        );
    }
}
