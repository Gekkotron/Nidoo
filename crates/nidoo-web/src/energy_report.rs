//! The yearly cost report: the date windows of a year and the tiles over its totals.

use chrono::{Datelike, NaiveDate};
use nidoo_api::{CostRow, EnergyCost};

use crate::i18n::Lang;
use crate::i18n::energy::{EnergyText, cost_part_names, energy_text};
use crate::i18n::format::{decimal, month_long};
use crate::i18n::history::kwh as kwh_text;
use crate::money::money;

/// Whether a row or range has too few hourly readings to trust: under 95 % of the hours.
pub fn is_partial(row_covered: u32, row_expected: u32) -> bool {
    u64::from(row_covered) * 100 < u64::from(row_expected) * 95
}

/// `(this year's window, last year's window)`: this year runs from 1 January to
/// `min(today, 31 December)` (a past year runs whole); last year covers the same dates one year
/// back, with 29 February mapped to 28 February.
pub fn year_ranges(
    year: i32,
    today: NaiveDate,
) -> ((NaiveDate, NaiveDate), (NaiveDate, NaiveDate)) {
    let start = NaiveDate::from_ymd_opt(year, 1, 1).unwrap_or(today);
    let december = NaiveDate::from_ymd_opt(year, 12, 31).unwrap_or(today);
    let end = december.min(today);
    ((start, end), (back_one_year(start), back_one_year(end)))
}

fn back_one_year(d: NaiveDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(d.year() - 1, d.month(), d.day())
        .or_else(|| NaiveDate::from_ymd_opt(d.year() - 1, d.month(), 28))
        .unwrap_or(d)
}

/// The five tiles over the report's totals.
#[derive(Clone, Debug, PartialEq)]
pub struct ReportTiles {
    pub cost: Option<f64>,
    pub kwh: f64,
    pub avg_price: Option<f64>,
    pub solar_saving: Option<f64>,
    pub change_pct: Option<f64>,
}

/// Energy bought over the totals, in kWh.
fn bought(c: &EnergyCost) -> f64 {
    c.totals.kwh.off_peak + c.totals.kwh.peak
}

fn totals_partial(c: &EnergyCost) -> bool {
    is_partial(c.totals.hours_covered, c.totals.hours_expected)
}

pub fn tiles(this: &EnergyCost, last: Option<&EnergyCost>) -> ReportTiles {
    let kwh = bought(this);
    let cost = this.totals.cost.as_ref().map(|c| c.total);
    // Days without a price add kWh but no cost, so the average would be too low.
    let avg_price = cost
        .filter(|_| kwh > 0.0 && this.totals.days_without_price == 0)
        .map(|c| c / kwh);
    let change_pct = last.and_then(|last| {
        let last_kwh = bought(last);
        if totals_partial(this) || totals_partial(last) || last_kwh <= 0.0 {
            return None;
        }
        Some((kwh - last_kwh) / last_kwh * 100.0)
    });
    ReportTiles {
        cost,
        kwh,
        avg_price,
        solar_saving: this.totals.solar_saving,
        change_pct,
    }
}

/// The month (1-12) a row starts in, from its `YYYY-MM-DD` start.
pub fn month_of(row: &CostRow) -> Option<u32> {
    NaiveDate::parse_from_str(&row.start, "%Y-%m-%d")
        .ok()
        .map(|d| d.month())
}

/// The row of `month` (1-12) in a monthly report.
pub fn row_of_month(report: &EnergyCost, month: u32) -> Option<&CostRow> {
    report.rows.iter().find(|r| month_of(r) == Some(month))
}

/// Energy bought in a row, in kWh.
pub fn row_kwh(row: &CostRow) -> f64 {
    row.kwh.off_peak + row.kwh.peak
}

/// The top of a cost axis and its gridline step: the smallest 1, 2 or 5 times a power of ten
/// step with at most five gridlines that covers `max`.
pub fn axis_scale(max: f64) -> (f64, f64) {
    if max.is_nan() || max <= 0.0 {
        return (1.0, 1.0);
    }
    let mut magnitude = 10f64.powf((max / 5.0).log10().floor());
    loop {
        for m in [1.0, 2.0, 5.0] {
            let step = magnitude * m;
            let top = (max / step).ceil() * step;
            if top / step <= 5.0 + 1e-9 {
                return (top, step);
            }
        }
        magnitude *= 10.0;
    }
}

/// A month's hover text: its three cost parts and total, then last year's kWh and cost.
pub fn month_tooltip(
    lang: Lang,
    row: &CostRow,
    last: Option<&CostRow>,
    currency: Option<&str>,
) -> String {
    let (off_peak, peak, subscription, _, _) = cost_part_names(lang);
    let name = month_of(row).map_or("", |m| month_long(lang, m));
    let mut parts = vec![name.to_string()];
    match (row.cost.as_ref(), currency) {
        (Some(c), Some(cur)) => {
            let m = |v: f64| money(lang, v, cur);
            parts.push(format!("{off_peak} {}", m(c.off_peak)));
            parts.push(format!("{peak} {}", m(c.peak)));
            parts.push(format!("{subscription} {}", m(c.subscription)));
            parts.push(format!(
                "{} {}",
                energy_text(lang, EnergyText::Total),
                m(c.total)
            ));
        }
        _ => parts.push(energy_text(lang, EnergyText::NoPrice).to_string()),
    }
    parts.push(kwh_text(lang, row_kwh(row)));
    if let Some(l) = last {
        let mut text = format!(
            "{} {}",
            energy_text(lang, EnergyText::LastYearKwhIs),
            kwh_text(lang, row_kwh(l))
        );
        if let (Some(c), Some(cur)) = (l.cost.as_ref(), currency) {
            text.push_str(&format!(
                ", {} {}",
                energy_text(lang, EnergyText::LastYearCostIs),
                money(lang, c.total, cur)
            ));
        }
        parts.push(text);
    }
    parts.join(" · ")
}

/// "+12 %" / "−3 %" for the change tile; the minus is U+2212, the space a no-break space.
pub fn change_text(lang: Lang, pct: f64) -> String {
    let rounded = pct.round();
    let sign = if rounded > 0.0 {
        "+"
    } else if rounded < 0.0 {
        "\u{2212}"
    } else {
        ""
    };
    format!("{sign}{}\u{A0}%", decimal(lang, rounded.abs(), 0))
}

#[cfg(test)]
mod tests;
