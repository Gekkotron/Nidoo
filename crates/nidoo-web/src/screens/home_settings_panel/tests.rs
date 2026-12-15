use super::*;

fn draft(eco: &str, cold: &str, hot: &str) -> Draft {
    Draft {
        eco: eco.into(),
        mode: None,
        indoor: None,
        cold: cold.into(),
        hot: hot.into(),
        off_peak: vec![],
        off_peak_device: None,
        prices: vec![],
        currency: String::new(),
    }
}

#[test]
fn save_keeps_the_fields_this_panel_does_not_edit() {
    let stored = HomeSettings {
        energy_view: nidoo_api::EnergyView::Orbite,
        assist_min_c: Some(17.0),
        assist_max_c: Some(24.0),
        ..HomeSettings::default()
    };
    let edited = HomeSettings {
        eco_setpoint: Some(15.0),
        ..HomeSettings::default()
    };
    let saved = keep_stored_fields(&stored, edited);
    assert_eq!(saved.eco_setpoint, Some(15.0));
    assert_eq!(saved.energy_view, nidoo_api::EnergyView::Orbite);
    assert_eq!(
        (saved.assist_min_c, saved.assist_max_c),
        (Some(17.0), Some(24.0))
    );
}

#[test]
fn draft_device_round_trips() {
    let device = nidoo_api::OffPeakDevice {
        entity: "sensor.tariff".into(),
        values: vec!["OFF".into(), "OFF2".into()],
    };
    let settings = HomeSettings {
        off_peak_device: Some(device.clone()),
        ..HomeSettings::default()
    };
    let d = Draft::new(Lang::En, &settings);
    assert_eq!(off_peak_device(&d), Some(device.clone()));
    assert_eq!(draft_to_settings(&d).unwrap().off_peak_device, Some(device));
    let blank = Draft {
        off_peak_device: Some((String::new(), vec!["OFF".into()])),
        ..Draft::default()
    };
    assert_eq!(off_peak_device(&blank), None);
    let twice = Draft {
        off_peak_device: Some((
            "sensor.tariff".into(),
            vec!["B".into(), " A ".into(), "B".into(), "".into()],
        )),
        ..Draft::default()
    };
    assert_eq!(
        off_peak_device(&twice).unwrap().values,
        ["B".to_owned(), "A".to_owned()]
    );
}

#[test]
fn draft_parses_numbers() {
    let s = draft_to_settings(&draft("15,5", "", "27.5")).unwrap();
    assert_eq!(s.eco_setpoint, Some(15.5));
    assert_eq!(s.cold_below, None);
    assert_eq!(s.hot_above, Some(27.5));
    let field = draft_to_settings(&draft("abc", "", "")).unwrap_err();
    assert_eq!(field, Field::Eco);
    let field = draft_to_settings(&draft("", "", "x")).unwrap_err();
    assert_eq!(field, Field::Hot);
}

fn full(eco: &str, mode: Option<&str>) -> Draft {
    Draft {
        eco: eco.into(),
        mode: mode.map(Into::into),
        indoor: None,
        cold: "15".into(),
        hot: "26".into(),
        off_peak: vec![],
        off_peak_device: None,
        prices: vec![],
        currency: String::new(),
    }
}

#[test]
fn merge_untouched_field_takes_the_latest() {
    let base = full("15", None);
    let draft = full("15", Some("virtual_mode"));
    let latest = full("17", None);
    let got = merge(&base, &draft, &latest);
    assert_eq!(got.eco, "17");
    assert_eq!(got.mode.as_deref(), Some("virtual_mode"));
}

#[test]
fn merge_edited_field_keeps_the_edit() {
    let base = full("15", None);
    let draft = full("16", None);
    assert_eq!(merge(&base, &draft, &base).eco, "16");
}

#[test]
fn merge_edit_wins_over_a_change_elsewhere() {
    let base = full("15", None);
    let draft = full("16", None);
    let latest = full("18", None);
    assert_eq!(merge(&base, &draft, &latest).eco, "16");
}

#[test]
fn hub_messages_map_to_translated_rules() {
    let between = "eco_setpoint must be between 5 and 30 °C";
    assert_eq!(message_key(Field::Eco, between), Some(HomeText::EcoRange));
    assert_eq!(
        message_key(Field::Hot, "hot_above must be between 5 and 35 °C"),
        Some(HomeText::ThresholdRange)
    );
    assert_eq!(
        message_key(Field::Cold, "cold_below must be lower than hot_above"),
        Some(HomeText::OrderRule)
    );
    assert_eq!(
        message_key(Field::Mode, "mode_entity `x` is not a select"),
        Some(HomeText::EntityRule)
    );
    assert_eq!(
        message_key(Field::Indoor, "indoor_entity `x` is not an entity"),
        Some(HomeText::EntityRule)
    );
    assert_eq!(message_key(Field::Eco, "boom"), None);
}

#[test]
fn hub_messages_name_their_field() {
    assert_eq!(
        field_of_message("cold_below must be below hot_above"),
        Some(Field::Cold)
    );
    assert_eq!(
        field_of_message("eco_setpoint must be between 5 and 30"),
        Some(Field::Eco)
    );
    assert_eq!(field_of_message("mode_entity: unknown"), Some(Field::Mode));
    assert_eq!(
        field_of_message("indoor_entity: unknown"),
        Some(Field::Indoor)
    );
    assert_eq!(field_of_message("boom"), None);
}

fn window(start: &str, end: &str) -> OffPeakWindow {
    OffPeakWindow {
        start: start.into(),
        end: end.into(),
    }
}

#[test]
fn refilled_numbers_use_the_language_decimal_mark() {
    let s = draft_to_settings(&draft("15,5", "16", "27.25")).unwrap();
    let fr = Draft::new(Lang::Fr, &s);
    assert_eq!((fr.eco.as_str(), fr.cold.as_str()), ("15,5", "16"));
    assert_eq!(fr.hot, "27,25");
    let en = Draft::new(Lang::En, &s);
    assert_eq!((en.eco.as_str(), en.hot.as_str()), ("15.5", "27.25"));
    // What was refilled reads back as the same numbers in either language.
    assert_eq!(draft_to_settings(&fr).unwrap().eco_setpoint, Some(15.5));
    assert_eq!(draft_to_settings(&en).unwrap().hot_above, Some(27.25));
}

#[test]
fn draft_round_trips_off_peak() {
    let d = Draft {
        off_peak: vec![("01:34".into(), "07:04".into())],
        ..draft("", "", "")
    };
    let s = draft_to_settings(&d).unwrap();
    assert_eq!(s.off_peak, vec![window("01:34", "07:04")]);
    assert!(s.off_peak_history.is_empty());
    assert_eq!(Draft::new(Lang::En, &s).off_peak, d.off_peak);
}

#[test]
fn draft_drops_blank_windows() {
    let d = Draft {
        off_peak: vec![("".into(), "".into()), ("22:00".into(), "06:00".into())],
        ..draft("", "", "")
    };
    assert_eq!(
        draft_to_settings(&d).unwrap().off_peak,
        vec![window("22:00", "06:00")]
    );
}

#[test]
fn merge_keeps_edited_windows() {
    let base = full("15", None);
    let draft = Draft {
        off_peak: vec![("12:05".into(), "14:34".into())],
        ..full("15", None)
    };
    let latest = full("17", None);
    let got = merge(&base, &draft, &latest);
    assert_eq!(got.off_peak, draft.off_peak);
    assert_eq!(got.eco, "17");
    let untouched = merge(&base, &base, &draft);
    assert_eq!(untouched.off_peak, draft.off_peak);
}

#[test]
fn off_peak_messages_map_to_field() {
    let overlap = "off_peak windows 1 and 2 overlap";
    assert_eq!(field_of_message(overlap), Some(Field::OffPeak));
    assert_eq!(
        message_key(Field::OffPeak, overlap),
        Some(HomeText::WindowsOverlap)
    );
    assert_eq!(
        message_key(Field::OffPeak, "off_peak window 1: bad time"),
        Some(HomeText::BadTime)
    );
    assert_eq!(
        message_key(Field::OffPeak, "off_peak window 2: start equals end"),
        Some(HomeText::StartEqualsEnd)
    );
}

fn price_period(since: &str, peak: f64, off_peak: Option<f64>) -> nidoo_api::PricePeriod {
    nidoo_api::PricePeriod {
        since: since.into(),
        supplier: Some("Octopus".into()),
        peak_kwh: peak,
        off_peak_kwh: off_peak,
        subscription_month: 12.5,
        export_kwh: 0.04,
    }
}

#[test]
fn draft_round_trips_prices() {
    let s = HomeSettings {
        prices: Some(vec![
            price_period("2026-01-01", 0.1807, Some(0.1486)),
            price_period("2026-08-01", 0.2, None),
        ]),
        currency: Some("EUR".into()),
        ..HomeSettings::default()
    };
    let fr = Draft::new(Lang::Fr, &s);
    assert_eq!(fr.prices[0].peak, "0,1807");
    assert_eq!(fr.prices[0].subscription, "12,5");
    assert_eq!(fr.prices[1].off_peak, "");
    assert_eq!(fr.currency, "EUR");
    let back = draft_to_settings(&fr).unwrap();
    assert_eq!(back.prices, s.prices);
    assert_eq!(back.currency, s.currency);
    assert_eq!(
        draft_to_settings(&Draft::new(Lang::En, &s)).unwrap().prices,
        s.prices
    );
}

#[test]
fn web_always_sends_prices_and_currency_when_chosen() {
    let s = draft_to_settings(&Draft::default()).unwrap();
    assert_eq!(s.prices, Some(vec![]));
    assert_eq!(s.currency, None);
}

#[test]
fn bad_price_points_at_prices_field() {
    let row = PriceRow {
        since: "2026-01-01".into(),
        peak: "0,18x".into(),
        ..PriceRow::default()
    };
    let d = Draft {
        prices: vec![row],
        currency: "EUR".into(),
        ..Draft::default()
    };
    assert_eq!(draft_to_settings(&d).unwrap_err(), Field::Prices);
}

#[test]
fn empty_off_peak_price_is_single_price() {
    let row = PriceRow {
        since: "2026-01-01".into(),
        supplier: "  ".into(),
        peak: "0,2".into(),
        ..PriceRow::default()
    };
    let p = price_rows_to_periods(Lang::Fr, &[row]).unwrap();
    assert_eq!(p[0].off_peak_kwh, None);
    assert_eq!(p[0].supplier, None);
    assert_eq!((p[0].subscription_month, p[0].export_kwh), (0.0, 0.0));
}

#[test]
fn merge_keeps_other_browser_prices_change() {
    let base = full("15", None);
    let theirs = Draft {
        prices: vec![PriceRow {
            since: "2026-01-01".into(),
            peak: "0,2".into(),
            ..PriceRow::default()
        }],
        currency: "EUR".into(),
        ..full("15", None)
    };
    // Untouched here: the hub's newer prices and currency win.
    let got = merge(&base, &base, &theirs);
    assert_eq!(got.prices, theirs.prices);
    assert_eq!(got.currency, "EUR");
    // Edited here: our edit wins.
    let mine = Draft {
        currency: "USD".into(),
        ..full("15", None)
    };
    assert_eq!(merge(&base, &mine, &theirs).currency, "USD");
}

#[test]
fn hub_prices_message_maps_to_field() {
    assert_eq!(
        field_of_message("prices: two periods start on 2026-02-01"),
        Some(Field::Prices)
    );
    assert_eq!(
        field_of_message("prices need a currency"),
        Some(Field::Prices)
    );
    assert_eq!(
        field_of_message("currency must be a three-letter code, e.g. EUR"),
        Some(Field::Currency)
    );
}

#[test]
fn a_code_the_picker_does_not_offer_shows_other_whenever_it_arrives() {
    // The draft can be refilled after the panel opened (direct visit, another tab, the MCP).
    assert!(prices::shows_other("SEK", false));
    assert_eq!(prices::select_value("SEK", false), "other");
    assert!(!prices::shows_other("EUR", false));
    assert_eq!(prices::select_value("EUR", false), "EUR");
    assert!(!prices::shows_other("", false));
    assert_eq!(prices::select_value("", false), "");
    // Picked by hand: Other stays on while the code is typed, even one that is offered.
    assert!(prices::shows_other("", true));
    assert_eq!(prices::select_value("EUR", true), "other");
}

#[test]
fn the_empty_currency_choice_is_only_offered_while_none_is_set() {
    assert!(prices::offers_blank(""));
    assert!(prices::offers_blank("  "));
    assert!(!prices::offers_blank("EUR"));
    assert!(!prices::offers_blank("SEK"));
}
