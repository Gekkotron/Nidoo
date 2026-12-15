use chrono::NaiveDate;

use super::*;

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

fn period(since: &str) -> PricePeriod {
    PricePeriod {
        since: since.to_owned(),
        supplier: None,
        peak_kwh: 0.20,
        off_peak_kwh: None,
        subscription_month: 0.0,
        export_kwh: 0.0,
    }
}

fn err(r: Result<(), String>) -> String {
    r.unwrap_err()
}

#[test]
fn price_on_before_first_is_none() {
    let ps = [period("2025-08-01"), period("2026-02-01")];
    assert!(price_on(&ps, d("2025-07-31")).is_none());
}

#[test]
fn price_on_change_date_uses_new_period() {
    let ps = [period("2026-02-01"), period("2025-08-01")];
    assert_eq!(price_on(&ps, d("2026-02-01")).unwrap().since, "2026-02-01");
    assert_eq!(price_on(&ps, d("2026-01-31")).unwrap().since, "2025-08-01");
}

#[test]
fn single_price_charges_off_peak_at_peak() {
    let c = energy_cost(&period("2026-01-01"), 2.0, 3.0, 0.0);
    assert!((c.off_peak - 0.40).abs() < 1e-9);
    assert!((c.peak - 0.60).abs() < 1e-9);
    assert_eq!(c.subscription, 0.0);
}

#[test]
fn export_income_lowers_total() {
    let p = PricePeriod {
        export_kwh: 0.10,
        ..period("2026-01-01")
    };
    let c = energy_cost(&p, 2.0, 3.0, 5.0);
    assert!((c.export - 0.50).abs() < 1e-9);
    assert!((c.total() - (c.off_peak + c.peak - 0.50)).abs() < 1e-9);
}

#[test]
fn subscription_prorates_by_days_in_month() {
    let p = PricePeriod {
        subscription_month: 15.39,
        ..period("2025-01-01")
    };
    assert!((subscription_for_day(&p, d("2026-02-10")) - 15.39 / 28.0).abs() < 1e-9);
    assert!((subscription_for_day(&p, d("2026-01-10")) - 15.39 / 31.0).abs() < 1e-9);
    assert!((subscription_for_day(&p, d("2028-02-10")) - 15.39 / 29.0).abs() < 1e-9);
    assert!((subscription_for_day(&p, d("2026-12-10")) - 15.39 / 31.0).abs() < 1e-9);
}

#[test]
fn solar_saving_values_each_rate() {
    let p = PricePeriod {
        off_peak_kwh: Some(0.15),
        ..period("2026-01-01")
    };
    assert!((solar_saving(&p, 2.0, 3.0) - (0.30 + 0.60)).abs() < 1e-9);
}

#[test]
fn validate_messages() {
    let ok = |s: &str| period(s);
    assert!(
        err(validate_prices(
            &[ok("2026-01-01"), ok("nope")],
            Some("EUR")
        ))
        .starts_with("prices: period 2: since")
    );
    assert!(
        err(validate_prices(
            &[ok("2026-02-01"), ok("2026-02-01")],
            Some("EUR")
        ))
        .starts_with("prices: two periods start on 2026-02-01")
    );
    for bad in [-1.0, f64::NAN] {
        let p = PricePeriod {
            peak_kwh: bad,
            ..ok("2026-01-01")
        };
        assert!(
            err(validate_prices(&[p], Some("EUR"))).starts_with("prices: period 1: prices must be")
        );
    }
    let p = PricePeriod {
        supplier: Some("x".repeat(61)),
        ..ok("2026-01-01")
    };
    assert!(err(validate_prices(&[p], Some("EUR"))).starts_with("prices: period 1: supplier"));
    assert!(err(validate_prices(&[ok("2026-01-01")], None)).starts_with("prices need a currency"));
    assert!(err(validate_currency("eur")).starts_with("currency must be a three-letter code"));
    assert!(validate_currency("EUR").is_ok());
    assert!(validate_prices(&[], None).is_ok());
    assert!(err(validate_prices(&[], Some("eu"))).starts_with("currency must be"));
}

#[test]
fn unpadded_since_is_rejected() {
    let e = err(validate_prices(&[period("2026-2-1")], Some("EUR")));
    assert!(e.starts_with("prices: period 1: since"));
}

#[test]
fn sort_prices_orders_by_date() {
    let mut ps = [
        period("2026-10-01"),
        period("2025-08-01"),
        period("2026-02-01"),
    ];
    sort_prices(&mut ps);
    let order: Vec<_> = ps.iter().map(|p| p.since.as_str()).collect();
    assert_eq!(order, ["2025-08-01", "2026-02-01", "2026-10-01"]);
}
