use super::*;

fn slot(local: &str, off_peak: f64, peak: f64, export: f64) -> GridSlot {
    GridSlot {
        start: 0,
        local: local.into(),
        off_peak,
        peak,
        export,
    }
}

fn day(slots: Vec<GridSlot>, tariffs: bool, has_export: bool) -> GridDay {
    let sum = |f: fn(&GridSlot) -> f64| slots.iter().map(f).sum();
    GridDay {
        date: "2026-10-23".into(),
        today: "2026-10-24".into(),
        first_date: Some("2026-01-15".into()),
        day_slots: 48,
        totals: GridTotals {
            off_peak: sum(|s| s.off_peak),
            peak: sum(|s| s.peak),
            export: sum(|s| s.export),
        },
        slots,
        bands: vec![],
        has_export,
        tariffs,
        cost: None,
    }
}

#[test]
fn stale_reply_is_rejected() {
    let d = day(vec![], true, false); // date 2026-10-23, today 2026-10-24
    assert!(accepts(Some("2026-10-23"), &d));
    assert!(!accepts(Some("2026-10-22"), &d));
    // Today is asked as `None`: only a reply for the hub's today answers it.
    assert!(!accepts(None, &d));
    let today = GridDay {
        date: "2026-10-24".into(),
        ..d
    };
    assert!(accepts(None, &today));
}

#[test]
fn shown_day_follows_the_request() {
    assert_eq!(
        shown_day(Some("2026-10-20"), Some("2026-10-24")).as_deref(),
        Some("2026-10-20")
    );
    assert_eq!(
        shown_day(None, Some("2026-10-24")).as_deref(),
        Some("2026-10-24")
    );
    assert_eq!(shown_day(None, None), None);
    assert_eq!(
        shown_day(Some("2026-10-20"), None).as_deref(),
        Some("2026-10-20")
    );
}

#[test]
fn day_labels() {
    assert_eq!(day_label(Lang::En, "2026-10-24", "2026-10-24"), "Today");
    assert_eq!(day_label(Lang::En, "2026-10-23", "2026-10-24"), "Yesterday");
    assert_eq!(
        day_label(Lang::En, "2026-10-22", "2026-10-24"),
        "Thu Oct 22"
    );
    assert_eq!(
        day_label(Lang::Fr, "2026-10-22", "2026-10-24"),
        "Jeu. 22 oct."
    );
    assert_eq!(
        day_label(Lang::Fr, "2026-10-24", "2026-10-24"),
        "Aujourd'hui"
    );
    assert_eq!(day_label(Lang::Fr, "2026-10-23", "2026-10-24"), "Hier");
    assert_eq!(day_label(Lang::En, "garbage", "2026-10-24"), "garbage");
}

#[test]
fn shift_day_bounds() {
    let first = Some("2026-01-15");
    assert_eq!(shift_day("2026-10-24", 1, first, "2026-10-24"), None);
    assert_eq!(
        shift_day("2026-10-24", -1, first, "2026-10-24").as_deref(),
        Some("2026-10-23")
    );
    assert_eq!(shift_day("2026-01-15", -1, first, "2026-10-24"), None);
    assert_eq!(
        shift_day("2026-10-23", 1, None, "2026-10-24").as_deref(),
        Some("2026-10-24")
    );
}

#[test]
fn scale_rounds_up() {
    let d = day(vec![slot("00:00", 1.0, 0.73, 0.0)], true, false);
    assert_eq!(scale(&d), Scale { up: 2.0, down: 0.0 });
    let d = day(vec![slot("00:00", 0.1, 0.0, 1.2)], true, true);
    assert_eq!(scale(&d), Scale { up: 0.5, down: 1.5 });
}

#[test]
fn ticks_every_3h_or_6h() {
    assert_eq!(tick_hours(48, false), vec![0, 6, 12, 18, 24, 30, 36, 42]);
    assert_eq!(tick_hours(48, true), vec![0, 12, 24, 36]);
    assert_eq!(tick_hours(50, true), vec![0, 12, 24, 36, 48]);
}

#[test]
fn slot_range_wraps_midnight() {
    assert_eq!(slot_range("14:30"), "14:30–15:00");
    assert_eq!(slot_range("23:30"), "23:30–00:00");
    assert_eq!(slot_range("01:00"), "01:00–01:30");
}

#[test]
fn tooltip_omits_zero_parts() {
    let s = slot("14:30", 0.21, 0.1, 0.05);
    assert_eq!(
        tooltip(Lang::En, &s, true, EnergyText::Sold),
        "14:30–15:00 · off-peak 0.21 · peak 0.10 · sold 0.05\u{a0}kWh"
    );
    assert_eq!(
        tooltip(Lang::Fr, &s, true, EnergyText::ExportedLost),
        "14:30–15:00 · heures creuses 0,21 · heures pleines 0,10 · injecté (perdu) 0,05\u{a0}kWh"
    );
    let s = slot("14:30", 0.0, 0.1, 0.0);
    assert_eq!(
        tooltip(Lang::En, &s, true, EnergyText::Exported),
        "14:30–15:00 · peak 0.10\u{a0}kWh"
    );
    let s = slot("14:30", 0.2, 0.1, 0.0);
    assert_eq!(
        tooltip(Lang::En, &s, false, EnergyText::Exported),
        "14:30–15:00 · bought 0.30\u{a0}kWh"
    );
    let s = slot("14:30", 0.0, 0.0, 0.0);
    assert_eq!(
        tooltip(Lang::En, &s, true, EnergyText::Exported),
        "14:30–15:00 · 0\u{a0}kWh"
    );
}

#[test]
fn totals_without_tariffs_or_export() {
    let d = day(vec![slot("00:00", 7.21, 9.9, 3.12)], true, true);
    assert_eq!(
        totals_text(Lang::En, &d),
        (
            "Bought 17.1\u{a0}kWh".to_string(),
            Some("off-peak 7.2 · peak 9.9".to_string()),
            Some("Exported 3.1\u{a0}kWh".to_string())
        )
    );
    assert_eq!(
        totals_text(Lang::Fr, &d),
        (
            "Acheté 17,1\u{a0}kWh".to_string(),
            Some("heures creuses 7,2 · heures pleines 9,9".to_string()),
            Some("Injecté 3,1\u{a0}kWh".to_string())
        )
    );
    let d = day(vec![slot("00:00", 0.0, 2.0, 0.0)], false, false);
    assert_eq!(
        totals_text(Lang::En, &d),
        ("Bought 2.0\u{a0}kWh".to_string(), None, None)
    );
}

#[test]
fn x_of_spans_the_full_day() {
    let mut d = day(vec![slot("00:00", 0.0, 0.0, 0.0)], true, false);
    d.slots[0].start = 1_000;
    assert_eq!(x_of(1_000, &d), 0.0);
    assert_eq!(x_of(1_000 + 24 * 1_800, &d), 0.5);
    assert_eq!(x_of(1_000 + 96 * 1_800, &d), 1.0);
    assert_eq!(x_of(0, &d), 0.0);
    assert_eq!(x_of(5, &day(vec![], true, false)), 0.0);
}

#[test]
fn has_data_needs_a_nonzero_slot() {
    assert!(!has_data(&day(
        vec![slot("00:00", 0.0, 0.0, 0.0)],
        true,
        false
    )));
    assert!(has_data(&day(
        vec![slot("00:00", 0.0, 0.0, 0.1)],
        true,
        true
    )));
}

#[test]
fn aria_summary_reads_the_totals() {
    let d = day(vec![slot("00:00", 7.21, 9.9, 3.12)], true, true);
    assert_eq!(
        aria_summary(Lang::En, &d),
        "Grid on Yesterday: bought 17.1\u{a0}kWh, off-peak 7.2 · peak 9.9, exported 3.1\u{a0}kWh."
    );
    assert_eq!(
        aria_summary(Lang::Fr, &d),
        "Réseau, hier\u{a0}: acheté 17,1\u{a0}kWh, heures creuses 7,2 · heures pleines 9,9, injecté 3,1\u{a0}kWh."
    );
}

fn cost(off_peak: f64, peak: f64, subscription: f64, export: f64) -> DayCost {
    DayCost {
        currency: "EUR".into(),
        supplier: None,
        off_peak,
        peak,
        subscription,
        export,
        total: off_peak + peak + subscription - export,
    }
}

#[test]
fn cost_line_fr() {
    assert_eq!(
        cost_line(Lang::Fr, &cost(1.10, 1.80, 0.52, 0.0), true),
        "3,42\u{a0}€ · HC 1,10 · HP 1,80 · abo 0,52"
    );
}

#[test]
fn cost_line_en() {
    assert_eq!(
        cost_line(Lang::En, &cost(1.10, 1.80, 0.52, 0.0), true),
        "€3.42 · off-peak 1.10 · peak 1.80 · subscription 0.52"
    );
}

#[test]
fn cost_line_single_price() {
    assert_eq!(
        cost_line(Lang::Fr, &cost(0.0, 2.38, 0.52, 0.0), false),
        "2,90\u{a0}€ · énergie 2,38 · abo 0,52"
    );
}

#[test]
fn cost_line_shows_export_income() {
    let with = cost_line(Lang::Fr, &cost(1.10, 1.80, 0.52, 0.20), true);
    assert!(with.ends_with(" · revente 0,20"), "{with}");
    let without = cost_line(Lang::Fr, &cost(1.10, 1.80, 0.52, 0.004), true);
    assert!(!without.contains("revente"), "{without}");
}

#[test]
fn a_missing_cost_invites_to_add_prices_only_when_the_house_has_none() {
    use nidoo_api::{HomeSettings, PricePeriod};
    let period = PricePeriod {
        since: "2026-01-01".into(),
        supplier: None,
        peak_kwh: 0.2,
        off_peak_kwh: None,
        subscription_month: 0.0,
        export_kwh: 0.0,
    };
    let none = HomeSettings::default();
    assert_eq!(missing_cost(&none), EnergyText::AddPrices);
    let no_currency = HomeSettings {
        prices: Some(vec![period.clone()]),
        ..HomeSettings::default()
    };
    assert_eq!(missing_cost(&no_currency), EnergyText::AddPrices);
    let no_period = HomeSettings {
        currency: Some("EUR".into()),
        prices: Some(vec![]),
        ..HomeSettings::default()
    };
    assert_eq!(missing_cost(&no_period), EnergyText::AddPrices);
    // Prices are set, so a day without a cost is one before the first period.
    let priced = HomeSettings {
        currency: Some("EUR".into()),
        prices: Some(vec![period]),
        ..HomeSettings::default()
    };
    assert_eq!(missing_cost(&priced), EnergyText::NoPriceForDay);
}

#[test]
fn export_is_sold_only_when_it_earns() {
    let mut d = day(vec![slot("00:00", 1.0, 1.0, 2.0)], true, true);
    assert_eq!(export_label(&d), EnergyText::Exported);
    d.cost = Some(cost(0.1, 0.2, 0.5, 0.0));
    assert_eq!(export_label(&d), EnergyText::ExportedLost);
    assert_eq!(
        totals_text(Lang::Fr, &d).2,
        Some("Injecté (perdu) 2,0\u{a0}kWh".to_string())
    );
    d.cost = Some(cost(0.1, 0.2, 0.5, 0.12));
    assert_eq!(export_label(&d), EnergyText::Sold);
    assert_eq!(
        totals_text(Lang::Fr, &d).2,
        Some("Vendu 2,0\u{a0}kWh".to_string())
    );
    // Under half a cent the cost line shows no resale, so the totals don't say sold either; nor
    // lost, since export does pay.
    d.cost = Some(cost(0.1, 0.2, 0.5, 0.003));
    assert_eq!(export_label(&d), EnergyText::Exported);
    assert!(!cost_line(Lang::Fr, d.cost.as_ref().unwrap(), true).contains("revente"));
    d.cost = Some(cost(0.1, 0.2, 0.5, 0.005));
    assert_eq!(export_label(&d), EnergyText::Sold);
    assert!(cost_line(Lang::Fr, d.cost.as_ref().unwrap(), true).ends_with(" · revente 0,01"));
    let mut quiet = day(vec![slot("00:00", 1.0, 1.0, 0.0)], true, true);
    quiet.cost = Some(cost(0.1, 0.2, 0.5, 0.0));
    assert_eq!(export_label(&quiet), EnergyText::Exported);
}
