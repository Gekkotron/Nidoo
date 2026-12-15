use super::*;
use crate::i18n::Lang::{En, Fr};

#[test]
fn french_money_trails_after_a_no_break_space() {
    assert_eq!(money(Fr, 3.42, "EUR"), "3,42\u{a0}€");
}

#[test]
fn english_money_prefixes_the_symbol() {
    assert_eq!(money(En, 3.42, "EUR"), "€3.42");
    assert_eq!(money(En, 3.42, "USD"), "$3.42");
    assert_eq!(money(En, 3.42, "GBP"), "£3.42");
}

#[test]
fn thousands_use_the_crate_separators() {
    assert_eq!(money(Fr, 1234.5, "EUR"), "1\u{202f}234,50\u{a0}€");
    assert_eq!(money(En, 1234.5, "EUR"), "€1\u{2009}234.50");
}

#[test]
fn unknown_currency_shows_its_code() {
    assert_eq!(money(En, 3.42, "CHF"), "CHF 3.42");
    assert_eq!(money(Fr, 3.42, "CHF"), "3,42\u{a0}CHF");
}

#[test]
fn unit_price_has_four_decimals_and_per_kwh() {
    assert_eq!(unit_price(Fr, 0.1807, "EUR"), "0,1807\u{a0}€/kWh");
    assert_eq!(unit_price(En, 0.1807, "EUR"), "€0.1807/kWh");
    assert_eq!(unit_price(En, 0.1807, "CHF"), "CHF 0.1807/kWh");
}

#[test]
fn negative_amounts_use_the_true_minus() {
    assert_eq!(money(Fr, -0.2, "EUR"), "−0,20\u{a0}€");
    assert_eq!(money(En, -0.2, "EUR"), "−€0.20");
}

#[test]
fn symbols_are_limited_to_three_currencies() {
    assert_eq!(currency_symbol("EUR"), Some("€"));
    assert_eq!(currency_symbol("USD"), Some("$"));
    assert_eq!(currency_symbol("GBP"), Some("£"));
    assert_eq!(currency_symbol("CHF"), None);
}
