use super::*;
use nidoo_api::{CostAmounts, CostKwh, CostPer, CostRow, CostTotals};

fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn report(off: f64, peak: f64, total: Option<f64>, covered: u32, expected: u32) -> EnergyCost {
    EnergyCost {
        from: "2026-01-01".into(),
        to: "2026-12-14".into(),
        per: CostPer::Month,
        currency: total.map(|_| "EUR".into()),
        rows: vec![],
        totals: CostTotals {
            kwh: CostKwh {
                off_peak: off,
                peak,
                export: 0.0,
                solar: None,
                solar_used: None,
            },
            cost: total.map(|t| CostAmounts {
                off_peak: 0.0,
                peak: 0.0,
                subscription: 0.0,
                export: 0.0,
                total: t,
            }),
            solar_saving: Some(12.0),
            days_without_price: 0,
            hours_covered: covered,
            hours_expected: expected,
        },
    }
}

#[test]
fn partial_threshold_95() {
    assert!(!is_partial(95, 100));
    assert!(is_partial(94, 100));
    assert!(!is_partial(0, 0));
}

#[test]
fn year_ranges_handles_feb_29() {
    let ((from, to), (last_from, last_to)) = year_ranges(2028, date(2028, 2, 29));
    assert_eq!((from, to), (date(2028, 1, 1), date(2028, 2, 29)));
    assert_eq!((last_from, last_to), (date(2027, 1, 1), date(2027, 2, 28)));
}

#[test]
fn year_ranges_past_year_is_whole() {
    let ((from, to), (last_from, last_to)) = year_ranges(2025, date(2026, 12, 15));
    assert_eq!((from, to), (date(2025, 1, 1), date(2025, 12, 31)));
    assert_eq!((last_from, last_to), (date(2024, 1, 1), date(2024, 12, 31)));
}

#[test]
fn avg_price_is_total_over_kwh() {
    let t = tiles(&report(100.0, 150.0, Some(50.0), 100, 100), None);
    assert_eq!(t.kwh, 250.0);
    assert_eq!(t.cost, Some(50.0));
    assert_eq!(t.avg_price, Some(0.2));
    assert_eq!(t.solar_saving, Some(12.0));
    let none = tiles(&report(100.0, 150.0, None, 100, 100), None);
    assert_eq!((none.cost, none.avg_price), (None, None));
    let zero = tiles(&report(0.0, 0.0, Some(5.0), 100, 100), None);
    assert_eq!(zero.avg_price, None);
}

#[test]
fn avg_price_none_with_unpriced_days() {
    let mut r = report(50.0, 50.0, Some(20.0), 100, 100);
    assert_eq!(tiles(&r, None).avg_price, Some(0.2));
    r.totals.days_without_price = 3;
    assert_eq!(tiles(&r, None).avg_price, None);
}

#[test]
fn change_is_none_when_last_year_partial() {
    let this = report(100.0, 100.0, Some(1.0), 100, 100);
    let last = report(100.0, 100.0, Some(1.0), 50, 100);
    assert_eq!(tiles(&this, Some(&last)).change_pct, None);
    assert_eq!(tiles(&last, Some(&this)).change_pct, None);
    assert_eq!(tiles(&this, None).change_pct, None);
    let empty = report(0.0, 0.0, None, 100, 100);
    assert_eq!(tiles(&this, Some(&empty)).change_pct, None);
}

#[test]
fn change_compares_kwh() {
    let this = report(100.0, 150.0, Some(1.0), 100, 100);
    let last = report(100.0, 100.0, Some(1.0), 100, 100);
    assert_eq!(tiles(&this, Some(&last)).change_pct, Some(25.0));
}

#[test]
fn axis_scale_covers_the_maximum_in_round_steps() {
    assert_eq!(axis_scale(0.0), (1.0, 1.0));
    assert_eq!(axis_scale(43.0), (50.0, 10.0));
    assert_eq!(axis_scale(120.0), (150.0, 50.0));
    let (top, step) = axis_scale(7.3);
    assert!(top >= 7.3 && top / step <= 5.0 + 1e-9);
}

fn month_row(start: &str, total: Option<f64>) -> CostRow {
    CostRow {
        start: start.into(),
        kwh: CostKwh {
            off_peak: 10.0,
            peak: 20.0,
            export: 0.0,
            solar: None,
            solar_used: None,
        },
        cost: total.map(|t| CostAmounts {
            off_peak: 1.0,
            peak: 2.0,
            subscription: 0.5,
            export: 0.0,
            total: t,
        }),
        solar_saving: None,
        supplier: None,
        hours_covered: 744,
        hours_expected: 744,
    }
}

#[test]
fn tooltip_lists_parts_and_last_year() {
    let row = month_row("2026-03-01", Some(3.5));
    let last = month_row("2025-03-01", Some(4.0));
    assert_eq!(
        month_tooltip(Lang::En, &row, Some(&last), Some("EUR")),
        "March · off-peak €1.00 · peak €2.00 · subscription €0.50 · Total €3.50 · 30.0\u{A0}kWh · Last year 30.0\u{A0}kWh, cost €4.00"
    );
    let none = month_row("2026-03-01", None);
    assert_eq!(
        month_tooltip(Lang::En, &none, None, None),
        "March · No price · 30.0\u{A0}kWh"
    );
}

#[test]
fn change_text_signs() {
    assert_eq!(change_text(Lang::En, 12.4), "+12\u{A0}%");
    assert_eq!(change_text(Lang::Fr, -3.0), "\u{2212}3\u{A0}%");
    assert_eq!(change_text(Lang::En, 0.2), "0\u{A0}%");
}

#[test]
fn month_lookup_by_start() {
    let mut r = report(1.0, 1.0, None, 1, 1);
    r.rows = vec![month_row("2026-01-01", None), month_row("2026-03-01", None)];
    assert!(row_of_month(&r, 3).is_some());
    assert!(row_of_month(&r, 2).is_none());
}
