//! Amounts of money and per-kWh prices in the UI language.

use crate::i18n::Lang;
use crate::i18n::format::decimal_grouped;

const NBSP: char = '\u{A0}';
const MINUS: char = '\u{2212}';

/// "€", "$" or "£" for EUR, USD, GBP; `None` for any other code (shown as the code).
pub fn currency_symbol(code: &str) -> Option<&'static str> {
    match code {
        "EUR" => Some("€"),
        "USD" => Some("$"),
        "GBP" => Some("£"),
        _ => None,
    }
}

/// `amount` with `decimals` places and the currency: "3,42 €" / "€3.42", "3,42 CHF" / "CHF 3.42".
fn format(lang: Lang, amount: f64, currency: &str, decimals: usize, suffix: &str) -> String {
    let digits = decimal_grouped(lang, amount.abs(), decimals);
    let sign = if amount < 0.0 && digits.bytes().any(|b| matches!(b, b'1'..=b'9')) {
        MINUS.to_string()
    } else {
        String::new()
    };
    let symbol = currency_symbol(currency);
    match (lang, symbol) {
        (Lang::Fr, _) => {
            format!("{sign}{digits}{NBSP}{}{suffix}", symbol.unwrap_or(currency))
        }
        (Lang::En, Some(s)) => format!("{sign}{s}{digits}{suffix}"),
        (Lang::En, None) => format!("{sign}{currency} {digits}{suffix}"),
    }
}

/// An amount with two decimals: "3,42 €" (French) / "€3.42" (English); negative with U+2212.
pub fn money(lang: Lang, amount: f64, currency: &str) -> String {
    format(lang, amount, currency, 2, "")
}

/// A price per kWh with four decimals: "0,1807 €/kWh" / "€0.1807/kWh".
pub fn unit_price(lang: Lang, price: f64, currency: &str) -> String {
    format(lang, price, currency, 4, "/kWh")
}

#[cfg(test)]
mod tests;
