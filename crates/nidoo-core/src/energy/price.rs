//! Electricity prices: dated periods of what a kWh, the subscription and an exported kWh are
//! worth, and the cost of a day's energy under one period. Prices include tax.

use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};

/// The prices in force from `since` (`YYYY-MM-DD`, house-local) until the next period.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct PricePeriod {
    pub since: String,
    /// Optional label, e.g. "Octopus Énergie".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supplier: Option<String>,
    /// Price of a kWh bought at peak; the only price when `off_peak_kwh` is unset.
    pub peak_kwh: f64,
    /// Price of a kWh bought off-peak; unset means a single price.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off_peak_kwh: Option<f64>,
    /// Subscription per month.
    #[serde(default)]
    pub subscription_month: f64,
    /// Paid per kWh exported; 0 when export is not paid.
    #[serde(default)]
    pub export_kwh: f64,
}

/// The cost of some energy, split by line; `export` is income.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CostParts {
    pub off_peak: f64,
    pub peak: f64,
    pub subscription: f64,
    pub export: f64,
}

impl CostParts {
    /// What is paid: energy and subscription minus the export income.
    pub fn total(&self) -> f64 {
        self.off_peak + self.peak + self.subscription - self.export
    }
}

const SUPPLIER_MAX: usize = 60;

/// Checks the currency is three uppercase ASCII letters.
pub fn validate_currency(code: &str) -> Result<(), String> {
    if code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase()) {
        Ok(())
    } else {
        Err("currency must be a three-letter code, e.g. EUR".to_owned())
    }
}

fn price_ok(v: f64) -> bool {
    v.is_finite() && v >= 0.0
}

fn parse_since(p: &PricePeriod) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(&p.since, "%Y-%m-%d").ok()
}

/// Checks every date parses and is unique, every price is finite and not negative, suppliers
/// are short, and the house has a currency. Messages start with `prices` (or `currency`) so a
/// client can point at the field; period numbers are 1-based.
pub fn validate_prices(prices: &[PricePeriod], currency: Option<&str>) -> Result<(), String> {
    if let Some(c) = currency {
        validate_currency(c)?;
    }
    let mut dates = Vec::with_capacity(prices.len());
    for (i, p) in prices.iter().enumerate() {
        let n = i + 1;
        let date = parse_since(p)
            .filter(|d| d.format("%Y-%m-%d").to_string() == p.since)
            .ok_or_else(|| format!("prices: period {n}: since must be a YYYY-MM-DD date"))?;
        if dates.contains(&date) {
            return Err(format!("prices: two periods start on {}", p.since));
        }
        dates.push(date);
        let all_ok = price_ok(p.peak_kwh)
            && p.off_peak_kwh.is_none_or(price_ok)
            && price_ok(p.subscription_month)
            && price_ok(p.export_kwh);
        if !all_ok {
            return Err(format!(
                "prices: period {n}: prices must be finite and not negative"
            ));
        }
        if p.supplier
            .as_deref()
            .is_some_and(|s| s.chars().count() > SUPPLIER_MAX)
        {
            return Err(format!(
                "prices: period {n}: supplier is at most {SUPPLIER_MAX} characters"
            ));
        }
    }
    if !prices.is_empty() && currency.is_none() {
        return Err("prices need a currency".to_owned());
    }
    Ok(())
}

/// Sorts the periods by `since` date; unparsable values sort by their text, after dated ones.
pub fn sort_prices(prices: &mut [PricePeriod]) {
    prices.sort_by(|a, b| {
        let (da, db) = (parse_since(a), parse_since(b));
        match (da, db) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.since.cmp(&b.since),
        }
    });
}

/// The period in force on `day`: the one with the greatest `since` on or before it, whatever
/// the order of `prices`. Undated periods are skipped; `None` before the first.
pub fn price_on(prices: &[PricePeriod], day: NaiveDate) -> Option<&PricePeriod> {
    prices
        .iter()
        .filter_map(|p| Some((parse_since(p)?, p)))
        .filter(|(s, _)| *s <= day)
        .max_by_key(|(s, _)| *s)
        .map(|(_, p)| p)
}

fn days_in_month(day: NaiveDate) -> u32 {
    let first = day.with_day(1).unwrap_or(day);
    let next = if first.month() == 12 {
        NaiveDate::from_ymd_opt(first.year() + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(first.year(), first.month() + 1, 1)
    };
    next.map_or(30, |n| (n - first).num_days() as u32)
}

/// One day's share of the monthly subscription: the month's figure over its days.
pub fn subscription_for_day(p: &PricePeriod, day: NaiveDate) -> f64 {
    p.subscription_month / f64::from(days_in_month(day))
}

/// The cost of the energy bought and exported; the subscription is left at 0. Without an
/// off-peak price the off-peak kWh are charged at the peak one.
pub fn energy_cost(
    p: &PricePeriod,
    off_peak_kwh: f64,
    peak_kwh: f64,
    export_kwh: f64,
) -> CostParts {
    CostParts {
        off_peak: off_peak_kwh * p.off_peak_kwh.unwrap_or(p.peak_kwh),
        peak: peak_kwh * p.peak_kwh,
        subscription: 0.0,
        export: export_kwh * p.export_kwh,
    }
}

/// What the solar energy used in the house saved: it is valued at the price the same kWh would
/// have cost bought. Export income is not part of it.
pub fn solar_saving(p: &PricePeriod, used_off_peak_kwh: f64, used_peak_kwh: f64) -> f64 {
    let c = energy_cost(p, used_off_peak_kwh, used_peak_kwh, 0.0);
    c.off_peak + c.peak
}

#[cfg(test)]
mod tests;
