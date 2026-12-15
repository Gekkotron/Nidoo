//! The cost of the energy bought and sold over a range, per day or month, from hourly kWh.
//!
//! Pure: [`build_cost`] takes the hour buckets, the off-peak window history and the price
//! periods, and returns the report rows. The caller (the REST and MCP layers) feeds it from
//! `history_hourly`.

use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, NaiveDate, Timelike, Utc};
use chrono_tz::Tz;

use nidoo_api::{CostAmounts, CostKwh, CostPer, CostRow, CostTotals, EnergyCost};
use nidoo_core::energy::{
    CostParts, GridCounters, OffPeakEntry, PricePeriod, energy_cost as price_cost, is_off_peak,
    price_on, solar_saving, subscription_for_day, windows_for,
};
use nidoo_core::history::{HOUR, Micros};

use super::query::{day_bounds, local_date, round_to};
use super::{History, HistoryError};

const MINUTE: Micros = 60_000_000;

/// One UTC-aligned hour bucket, already scaled to kWh and summed over counters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HourKwh {
    pub start: Micros,
    pub kwh: f64,
}

pub struct CostInput<'a> {
    pub zone: Tz,
    pub from: NaiveDate,
    /// Inclusive.
    pub to: NaiveDate,
    pub per: CostPer,
    pub now: Micros,
    pub history: &'a [OffPeakEntry],
    pub prices: &'a [PricePeriod],
    pub currency: Option<&'a str>,
    pub bought: &'a [HourKwh],
    pub sold: &'a [HourKwh],
    pub solar: Option<&'a [HourKwh]>,
}

/// The share (0..=1) of the hour's minutes inside the off-peak windows of their local day,
/// counted minute by minute in local time.
pub fn off_peak_share(zone: Tz, history: &[OffPeakEntry], hour_start: Micros) -> f64 {
    let mut inside = 0u32;
    for m in 0..60 {
        let at = hour_start + m * MINUTE;
        let t = DateTime::<Utc>::from_timestamp_micros(at)
            .unwrap_or(DateTime::<Utc>::UNIX_EPOCH)
            .with_timezone(&zone);
        let minute = (t.hour() * 60 + t.minute()) as u16;
        if is_off_peak(windows_for(history, t.date_naive()), minute) {
            inside += 1;
        }
    }
    f64::from(inside) / 60.0
}

/// What one local day adds up to, before pricing the subscription.
#[derive(Default, Clone)]
struct Day {
    off_peak: f64,
    peak: f64,
    export: f64,
    solar: f64,
    solar_used: f64,
    /// Solar saving at the day's price; 0 when the day has none.
    saving: f64,
}

/// Sums over a row or the whole range; amounts are unrounded until [`Acc::finish`].
#[derive(Default)]
struct Acc {
    kwh: Day,
    parts: CostParts,
    priced: bool,
    covered: u32,
    expected: u32,
}

impl Acc {
    fn add_day(&mut self, d: &Day) {
        self.kwh.off_peak += d.off_peak;
        self.kwh.peak += d.peak;
        self.kwh.export += d.export;
        self.kwh.solar += d.solar;
        self.kwh.solar_used += d.solar_used;
        self.kwh.saving += d.saving;
    }

    fn add(&mut self, o: &Acc) {
        self.add_day(&o.kwh);
        self.parts.off_peak += o.parts.off_peak;
        self.parts.peak += o.parts.peak;
        self.parts.subscription += o.parts.subscription;
        self.parts.export += o.parts.export;
        self.priced |= o.priced;
        self.covered += o.covered;
        self.expected += o.expected;
    }
}

fn kwh_out(a: &Acc, with_solar: bool) -> CostKwh {
    CostKwh {
        off_peak: round_to(a.kwh.off_peak, 3),
        peak: round_to(a.kwh.peak, 3),
        export: round_to(a.kwh.export, 3),
        solar: with_solar.then(|| round_to(a.kwh.solar, 3)),
        solar_used: with_solar.then(|| round_to(a.kwh.solar_used, 3)),
    }
}

fn amounts_out(a: &Acc, has_currency: bool) -> Option<CostAmounts> {
    if !has_currency || !a.priced {
        return None;
    }
    Some(CostAmounts {
        off_peak: round_to(a.parts.off_peak, 4),
        peak: round_to(a.parts.peak, 4),
        subscription: round_to(a.parts.subscription, 4),
        export: round_to(a.parts.export, 4),
        total: round_to(a.parts.total(), 4),
    })
}

/// Hour buckets that have started and fully elapsed by `now` and begin in `[start, end)`.
/// This is the rule for both the expected and the covered counts: the in-progress hour is
/// neither expected nor counted, so a day in progress is not reported as partial.
fn elapsed_hours(start: Micros, end: Micros, now: Micros) -> u32 {
    // Buckets are UTC-aligned (starts are multiples of HOUR); `start + HOUR <= now` means
    // `start < floor(now to the hour)`.
    let last_exclusive = end.min(now.div_euclid(HOUR) * HOUR);
    let first = (start + HOUR - 1).div_euclid(HOUR) * HOUR;
    if last_exclusive <= first {
        0
    } else {
        ((last_exclusive - first + HOUR - 1) / HOUR) as u32
    }
}

/// The longest range a report may span, in days.
const MAX_DAYS: i64 = 400;

/// Checks a requested range and returns `to` capped at `today`. Runs before any database
/// access.
pub fn check_range(
    from: NaiveDate,
    to: NaiveDate,
    today: NaiveDate,
) -> Result<NaiveDate, HistoryError> {
    if to < from {
        return Err(HistoryError::BadRequest("to is before from".into()));
    }
    if (to - from).num_days() + 1 > MAX_DAYS {
        return Err(HistoryError::BadRequest("range over 400 days".into()));
    }
    if from > today {
        return Err(HistoryError::BadRequest("from is in the future".into()));
    }
    Ok(to.min(today))
}

/// The hourly kWh of `counters` (id, kWh per unit) over `[start, end)`, summed per bucket.
async fn hour_kwh(
    db: &super::db::Db,
    counters: &[(String, f64)],
    start: Micros,
    end: Micros,
) -> Result<Vec<HourKwh>, HistoryError> {
    let mut sums: BTreeMap<Micros, f64> = BTreeMap::new();
    for (id, factor) in counters {
        let buckets = db
            .hourly(id, start, end)
            .await
            .map_err(|e| HistoryError::Unavailable(e.to_string()))?;
        for b in buckets {
            *sums.entry(b.start).or_insert(0.0) += b.increase * factor;
        }
    }
    Ok(sums
        .into_iter()
        .map(|(start, kwh)| HourKwh { start, kwh })
        .collect())
}

/// `GET /energy/cost`: the cost of the grid energy over `from..=to`, per day or month. `to` is
/// capped at today by [`check_range`]; `solar` lists the production counters with their kWh
/// factors (empty for none).
#[allow(clippy::too_many_arguments)]
pub async fn energy_cost(
    h: &History,
    counters: &GridCounters,
    solar: &[(String, f64)],
    history: &[OffPeakEntry],
    prices: &[PricePeriod],
    currency: Option<&str>,
    from: NaiveDate,
    to: NaiveDate,
    per: CostPer,
    now: Micros,
) -> Result<EnergyCost, HistoryError> {
    let zone = h.zone();
    let to = check_range(from, to, local_date(zone, now))?;
    let db = h.db()?;
    if counters.bought.is_empty() {
        return Err(HistoryError::NoGridMeter);
    }
    let start = day_bounds(zone, from).0;
    let end = day_bounds(zone, to).1;
    let with_factor = |ids: &[String]| -> Vec<(String, f64)> {
        ids.iter()
            .map(|id| (id.clone(), counters.factor(id)))
            .collect()
    };
    let bought = hour_kwh(db, &with_factor(&counters.bought), start, end).await?;
    let sold = hour_kwh(db, &with_factor(&counters.sold), start, end).await?;
    let solar_hours = if solar.is_empty() {
        None
    } else {
        Some(hour_kwh(db, solar, start, end).await?)
    };
    Ok(build_cost(&CostInput {
        zone,
        from,
        to,
        per,
        now,
        history,
        prices,
        currency,
        bought: &bought,
        sold: &sold,
        solar: solar_hours.as_deref(),
    }))
}

/// Builds the report for `input`; see the module docs.
pub fn build_cost(input: &CostInput) -> EnergyCost {
    let zone = input.zone;
    let has_currency = input.currency.is_some();
    let today = local_date(zone, input.now);
    let has_solar = input.solar.is_some();

    // One pass over the hours, keyed by local date.
    #[derive(Default, Clone, Copy)]
    struct Hour {
        bought: f64,
        /// Any requested counter (bought, sold or solar) has a bucket in this hour. The
        /// recorder drops unchanged values, so a counter that did not move has no bucket.
        has_any: bool,
        sold: f64,
        solar: Option<f64>,
    }
    let mut hours: BTreeMap<Micros, Hour> = BTreeMap::new();
    for h in input.bought {
        let e = hours.entry(h.start).or_default();
        e.bought += h.kwh;
        e.has_any = true;
    }
    for h in input.sold {
        let e = hours.entry(h.start).or_default();
        e.sold += h.kwh;
        e.has_any = true;
    }
    for h in input.solar.unwrap_or(&[]) {
        let e = hours.entry(h.start).or_default();
        *e.solar.get_or_insert(0.0) += h.kwh;
        e.has_any = true;
    }

    let mut days: BTreeMap<NaiveDate, Day> = BTreeMap::new();
    let mut covered: BTreeMap<NaiveDate, u32> = BTreeMap::new();
    for (&start, h) in &hours {
        let date = local_date(zone, start);
        if date < input.from || date > input.to {
            continue;
        }
        let share = off_peak_share(zone, input.history, start);
        let d = days.entry(date).or_default();
        d.off_peak += h.bought * share;
        d.peak += h.bought * (1.0 - share);
        d.export += h.sold;
        if h.has_any && start + HOUR <= input.now {
            *covered.entry(date).or_default() += 1;
        }
        if let Some(s) = h.solar {
            let used = (s - h.sold).max(0.0);
            d.solar += s;
            d.solar_used += used;
            if let Some(p) = price_on(input.prices, date) {
                d.saving += solar_saving(p, used * share, used * (1.0 - share));
            }
        }
    }

    // Fold the days into rows.
    let mut rows: Vec<(NaiveDate, Acc, Option<String>)> = Vec::new();
    let mut days_without_price = 0u32;
    let mut day = input.from;
    while day <= input.to {
        let key = match input.per {
            CostPer::Day => day,
            CostPer::Month => day.with_day(1).map_or(day, |first| first.max(input.from)),
        };
        if rows.last().is_none_or(|(k, _, _)| *k != key) {
            rows.push((key, Acc::default(), None));
        }
        let (_, acc, supplier) = rows.last_mut().expect("a row was just pushed");

        let (s, e) = day_bounds(zone, day);
        acc.expected += elapsed_hours(s, e, input.now);

        let data = days.get(&day).cloned().unwrap_or_default();
        acc.covered += covered.get(&day).copied().unwrap_or(0);
        acc.add_day(&data);

        if day <= today {
            // The row's supplier is the period of its last counted day.
            let price = price_on(input.prices, day);
            *supplier = price.and_then(|p| p.supplier.clone());
            match (price, has_currency) {
                (Some(p), true) => {
                    acc.priced = true;
                    let c = price_cost(p, data.off_peak, data.peak, data.export);
                    acc.parts.off_peak += c.off_peak;
                    acc.parts.peak += c.peak;
                    acc.parts.export += c.export;
                    acc.parts.subscription += subscription_for_day(p, day);
                }
                _ => days_without_price += 1,
            }
        }
        match day.succ_opt() {
            Some(n) => day = n,
            None => break,
        }
    }

    let mut totals = Acc::default();
    let rows_out: Vec<CostRow> = rows
        .iter()
        .map(|(start, acc, supplier)| {
            totals.add(acc);
            CostRow {
                start: start.format("%Y-%m-%d").to_string(),
                kwh: kwh_out(acc, has_solar),
                cost: amounts_out(acc, has_currency),
                solar_saving: (has_solar && has_currency && acc.priced)
                    .then(|| round_to(acc.kwh.saving, 4)),
                supplier: supplier.clone(),
                hours_covered: acc.covered,
                hours_expected: acc.expected,
            }
        })
        .collect();

    EnergyCost {
        from: input.from.format("%Y-%m-%d").to_string(),
        to: input.to.format("%Y-%m-%d").to_string(),
        per: input.per,
        currency: input.currency.map(str::to_string),
        rows: rows_out,
        totals: CostTotals {
            kwh: kwh_out(&totals, has_solar),
            cost: amounts_out(&totals, has_currency),
            solar_saving: (has_solar && has_currency && totals.priced)
                .then(|| round_to(totals.kwh.saving, 4)),
            days_without_price,
            hours_covered: totals.covered,
            hours_expected: totals.expected,
        },
    }
}

#[cfg(test)]
mod tests;
