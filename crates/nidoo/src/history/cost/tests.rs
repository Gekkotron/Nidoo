use super::*;
use chrono::NaiveDate;
use chrono_tz::Europe::Paris;
use nidoo_core::energy::{OffPeakEntry, OffPeakWindow, PricePeriod};

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

fn history() -> Vec<OffPeakEntry> {
    let w = |a: &str, b: &str| OffPeakWindow {
        start: a.into(),
        end: b.into(),
    };
    vec![OffPeakEntry {
        since: "2020-01-01".into(),
        windows: vec![w("01:34", "07:04"), w("12:04", "14:34")],
    }]
}

fn period(since: &str, peak: f64, off: Option<f64>, sub: f64) -> PricePeriod {
    PricePeriod {
        since: since.into(),
        supplier: Some(format!("S{since}")),
        peak_kwh: peak,
        off_peak_kwh: off,
        subscription_month: sub,
        export_kwh: 0.1,
    }
}

/// Every UTC hour bucket of the local days `from..=to`, `kwh` each.
fn every_hour(from: &str, to: &str, kwh: f64) -> Vec<HourKwh> {
    let (s, _) = day_bounds(Paris, d(from));
    let (_, e) = day_bounds(Paris, d(to));
    let mut v = Vec::new();
    let mut t = s;
    while t < e {
        v.push(HourKwh { start: t, kwh });
        t += HOUR;
    }
    v
}

const LATE: &str = "2026-12-31";

fn now_at(date: &str, h: i64, m: i64) -> Micros {
    day_bounds(Paris, d(date)).0 + h * HOUR + m * MINUTE
}

#[allow(clippy::too_many_arguments)]
fn run(
    from: &str,
    to: &str,
    per: CostPer,
    now: Micros,
    prices: &[PricePeriod],
    currency: Option<&str>,
    bought: &[HourKwh],
    sold: &[HourKwh],
    solar: Option<&[HourKwh]>,
) -> EnergyCost {
    let hist = history();
    build_cost(&CostInput {
        zone: Paris,
        from: d(from),
        to: d(to),
        per,
        now,
        history: &hist,
        prices,
        currency,
        bought,
        sold,
        solar,
    })
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} != {b}");
}

#[test]
fn off_peak_share_partial_hours() {
    let hist = history();
    let at = |h: i64| day_bounds(Paris, d("2026-01-14")).0 + h * HOUR;
    near(off_peak_share(Paris, &hist, at(1)), 26.0 / 60.0);
    near(off_peak_share(Paris, &hist, at(7)), 4.0 / 60.0);
    near(off_peak_share(Paris, &hist, at(12)), 56.0 / 60.0);
    near(off_peak_share(Paris, &hist, at(14)), 34.0 / 60.0);
    near(off_peak_share(Paris, &hist, at(10)), 0.0);
    near(off_peak_share(Paris, &hist, at(3)), 1.0);
}

fn two_periods(sub_a: f64, sub_b: f64) -> Vec<PricePeriod> {
    vec![
        period("2026-01-01", 0.20, None, sub_a),
        period("2026-01-16", 0.30, None, sub_b),
    ]
}

#[test]
fn month_rows_span_two_periods() {
    let bought = every_hour("2026-01-01", "2026-01-31", 1.0);
    let prices = two_periods(0.0, 0.0);
    let c = run(
        "2026-01-01",
        "2026-01-31",
        CostPer::Month,
        now_at("2026-02-05", 12, 0),
        &prices,
        Some("EUR"),
        &bought,
        &[],
        None,
    );
    assert_eq!(c.rows.len(), 1);
    let row = &c.rows[0];
    assert_eq!(row.start, "2026-01-01");
    let cost = row.cost.as_ref().unwrap();
    near(
        cost.off_peak + cost.peak,
        24.0 * (15.0 * 0.20 + 16.0 * 0.30),
    );
    assert_eq!(row.supplier.as_deref(), Some("S2026-01-16"));
    assert_eq!(c.totals.cost, row.cost);
}

#[test]
fn subscription_splits_mid_month() {
    let prices = two_periods(15.0, 16.0);
    let c = run(
        "2026-01-01",
        "2026-01-31",
        CostPer::Month,
        now_at("2026-02-05", 12, 0),
        &prices,
        Some("EUR"),
        &[],
        &[],
        None,
    );
    let sub = c.rows[0].cost.as_ref().unwrap().subscription;
    near(sub, round_to(15.0 / 31.0 * 15.0 + 16.0 / 31.0 * 16.0, 4));
}

#[test]
fn subscription_whole_month_equals_fee() {
    let prices = vec![period("2025-06-01", 0.2, None, 15.39)];
    let c = run(
        "2026-01-01",
        "2026-01-31",
        CostPer::Month,
        now_at("2026-02-05", 12, 0),
        &prices,
        Some("EUR"),
        &[],
        &[],
        None,
    );
    near(c.rows[0].cost.as_ref().unwrap().subscription, 15.39);
}

#[test]
fn counts_days_without_price() {
    let prices = vec![period("2026-01-01", 0.2, None, 10.0)];
    let c = run(
        "2025-12-25",
        "2026-01-05",
        CostPer::Month,
        now_at("2026-01-10", 12, 0),
        &prices,
        Some("EUR"),
        &[],
        &[],
        None,
    );
    assert_eq!(c.totals.days_without_price, 7);
    assert_eq!(c.rows.len(), 2);
    assert_eq!(c.rows[0].start, "2025-12-25");
    assert_eq!(c.rows[1].start, "2026-01-01");
    assert!(c.rows[0].cost.is_none());
    assert!(c.rows[1].cost.is_some());
}

#[test]
fn no_currency_has_no_amounts() {
    let bought = every_hour("2026-01-01", "2026-01-03", 1.0);
    let solar = every_hour("2026-01-01", "2026-01-03", 0.5);
    let prices = vec![period("2026-01-01", 0.2, None, 10.0)];
    let c = run(
        "2026-01-01",
        "2026-01-03",
        CostPer::Day,
        now_at("2026-02-05", 12, 0),
        &prices,
        None,
        &bought,
        &[],
        Some(&solar),
    );
    assert!(
        c.rows
            .iter()
            .all(|r| r.cost.is_none() && r.solar_saving.is_none())
    );
    assert!(c.totals.cost.is_none() && c.totals.solar_saving.is_none());
    near(c.rows[0].kwh.off_peak + c.rows[0].kwh.peak, 24.0);
    assert_eq!(c.rows[0].kwh.solar, Some(12.0));
    assert_eq!(c.totals.days_without_price, 3);
}

#[test]
fn clamps_solar_used() {
    let t = day_bounds(Paris, d("2026-01-14")).0 + 10 * HOUR;
    let solar = [HourKwh { start: t, kwh: 0.2 }];
    let sold = [HourKwh { start: t, kwh: 0.5 }];
    let prices = vec![period("2026-01-01", 0.2, None, 0.0)];
    let c = run(
        "2026-01-14",
        "2026-01-14",
        CostPer::Day,
        now_at("2026-01-20", 0, 0),
        &prices,
        Some("EUR"),
        &[],
        &sold,
        Some(&solar),
    );
    assert_eq!(c.rows[0].kwh.solar, Some(0.2));
    assert_eq!(c.rows[0].kwh.solar_used, Some(0.0));
    assert_eq!(c.rows[0].solar_saving, Some(0.0));
}

#[test]
fn solar_saving_uses_off_peak_share() {
    // 03:00 local is fully off-peak, 10:00 fully peak.
    let base = day_bounds(Paris, d("2026-01-14")).0;
    let solar = [
        HourKwh {
            start: base + 3 * HOUR,
            kwh: 1.0,
        },
        HourKwh {
            start: base + 10 * HOUR,
            kwh: 1.0,
        },
    ];
    let prices = vec![period("2026-01-01", 0.30, Some(0.10), 0.0)];
    let c = run(
        "2026-01-14",
        "2026-01-14",
        CostPer::Day,
        now_at("2026-01-20", 0, 0),
        &prices,
        Some("EUR"),
        &[],
        &[],
        Some(&solar),
    );
    near(c.rows[0].solar_saving.unwrap(), 0.40);
}

#[test]
fn today_is_not_partial() {
    // 10:30 on the 14th: the 10:00 bucket is still in progress, buckets up to 09:00 exist.
    let now = now_at("2026-01-14", 10, 30);
    let mut bought = every_hour("2026-01-01", "2026-01-13", 1.0);
    let (s, _) = day_bounds(Paris, d("2026-01-14"));
    // Include the in-progress 10:00 bucket on purpose.
    bought.extend((0..=10).map(|h| HourKwh {
        start: s + h * HOUR,
        kwh: 1.0,
    }));
    let prices = vec![period("2026-01-01", 0.2, None, 10.0)];
    let c = run(
        "2026-01-01",
        "2026-01-14",
        CostPer::Month,
        now,
        &prices,
        Some("EUR"),
        &bought,
        &[],
        None,
    );
    let row = &c.rows[0];
    assert_eq!(row.hours_expected, 13 * 24 + 10);
    assert_eq!(row.hours_covered, row.hours_expected);
    assert_eq!(c.totals.hours_expected, row.hours_expected);
    // Today's subscription is counted in full: 14 days.
    near(
        row.cost.as_ref().unwrap().subscription,
        round_to(14.0 * 10.0 / 31.0, 4),
    );
}

#[test]
fn dst_day_expected_hours() {
    for (day, hours) in [("2026-03-29", 23), ("2026-10-25", 25)] {
        let c = run(
            day,
            day,
            CostPer::Day,
            now_at(LATE, 0, 0),
            &[],
            None,
            &[],
            &[],
            None,
        );
        assert_eq!(c.rows[0].hours_expected, hours, "{day}");

        let full = every_hour(day, day, 1.0);
        let c = run(
            day,
            day,
            CostPer::Day,
            now_at(LATE, 0, 0),
            &[],
            None,
            &full,
            &[],
            None,
        );
        assert_eq!(c.rows[0].hours_covered, hours, "{day} covered");
        assert_eq!(c.totals.hours_covered, c.totals.hours_expected, "{day}");

        // The hour starting at 03:00 local is inside the 01:34-07:04 window on both days.
        let local_three = full
            .iter()
            .map(|h| h.start)
            .find(|&t| {
                DateTime::<Utc>::from_timestamp_micros(t)
                    .unwrap()
                    .with_timezone(&Paris)
                    .hour()
                    == 3
            })
            .unwrap();
        near(off_peak_share(Paris, &history(), local_three), 1.0);
    }
}

#[test]
fn hour_with_only_sold_and_solar_counts_as_covered() {
    let day = "2026-06-10";
    let noon = day_bounds(Paris, d(day)).0 + 12 * HOUR;
    let only = [HourKwh {
        start: noon,
        kwh: 0.5,
    }];
    let c = run(
        day,
        day,
        CostPer::Day,
        now_at(LATE, 0, 0),
        &[],
        None,
        &[],
        &only,
        Some(&only),
    );
    assert_eq!(c.rows[0].hours_covered, 1);
}

#[test]
fn day_rows_per_day() {
    let c = run(
        "2026-01-01",
        "2026-01-03",
        CostPer::Day,
        now_at("2026-01-10", 0, 0),
        &[],
        None,
        &[],
        &[],
        None,
    );
    let starts: Vec<_> = c.rows.iter().map(|r| r.start.as_str()).collect();
    assert_eq!(starts, ["2026-01-01", "2026-01-02", "2026-01-03"]);
}

fn bad(r: Result<NaiveDate, HistoryError>) -> String {
    match r {
        Err(HistoryError::BadRequest(m)) => m,
        other => panic!("expected BadRequest, got {other:?}"),
    }
}

#[test]
fn check_range_rejects_reversed() {
    let m = bad(check_range(
        d("2026-03-02"),
        d("2026-03-01"),
        d("2026-12-01"),
    ));
    assert_eq!(m, "to is before from");
}

#[test]
fn check_range_rejects_over_400_days() {
    let from = d("2025-01-01");
    // 400 days inclusive is fine, 401 is not.
    assert_eq!(
        check_range(from, d("2026-02-04"), d("2027-01-01")).unwrap(),
        d("2026-02-04")
    );
    let m = bad(check_range(from, d("2026-02-05"), d("2027-01-01")));
    assert_eq!(m, "range over 400 days");
}

#[test]
fn check_range_rejects_future_from() {
    let m = bad(check_range(
        d("2026-12-02"),
        d("2026-12-03"),
        d("2026-12-01"),
    ));
    assert_eq!(m, "from is in the future");
}

#[test]
fn check_range_caps_to_at_today() {
    assert_eq!(
        check_range(d("2026-11-01"), d("2026-12-31"), d("2026-12-01")).unwrap(),
        d("2026-12-01")
    );
    assert_eq!(
        check_range(d("2026-11-01"), d("2026-11-30"), d("2026-12-01")).unwrap(),
        d("2026-11-30")
    );
}
