//! The electricity price block of the Home panel: the house currency and dated price periods.

use leptos::prelude::*;

use nidoo_api::PricePeriod;

use super::{Draft, Field};
use crate::i18n::format::{input_number, parse_decimal};
use crate::i18n::{HomeText, Lang, home_text};

/// The currencies offered in the picker; any other code is typed.
const CURRENCIES: [&str; 4] = ["EUR", "USD", "GBP", "CHF"];

/// One price period as typed: dates as `YYYY-MM-DD`, prices as text in the language's decimal mark.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct PriceRow {
    pub since: String,
    pub supplier: String,
    pub peak: String,
    pub off_peak: String,
    pub subscription: String,
    pub export: String,
}

impl PriceRow {
    /// The row for a stored period, numbers written the way `lang` writes them.
    pub fn new(lang: Lang, p: &PricePeriod) -> Self {
        PriceRow {
            since: p.since.clone(),
            supplier: p.supplier.clone().unwrap_or_default(),
            peak: input_number(lang, p.peak_kwh),
            off_peak: p
                .off_peak_kwh
                .map(|v| input_number(lang, v))
                .unwrap_or_default(),
            subscription: input_number(lang, p.subscription_month),
            export: input_number(lang, p.export_kwh),
        }
    }

    fn is_blank(&self) -> bool {
        [
            &self.since,
            &self.supplier,
            &self.peak,
            &self.off_peak,
            &self.subscription,
            &self.export,
        ]
        .iter()
        .all(|t| t.trim().is_empty())
    }
}

/// A price typed by hand; empty is `default` when there is one. Anything else that is no number
/// is an error.
fn price(text: &str, default: Option<f64>) -> Result<Option<f64>, Field> {
    if text.trim().is_empty() {
        return Ok(default);
    }
    parse_decimal(text).map(Some).ok_or(Field::Prices)
}

/// The periods to save for the typed rows: blank rows dropped; an empty supplier or off-peak price
/// is `None`, an empty subscription or export is 0; a missing or bad peak price is an error.
pub fn price_rows_to_periods(_lang: Lang, rows: &[PriceRow]) -> Result<Vec<PricePeriod>, Field> {
    rows.iter()
        .filter(|r| !r.is_blank())
        .map(|r| {
            let supplier = r.supplier.trim();
            Ok(PricePeriod {
                since: r.since.trim().to_owned(),
                supplier: (!supplier.is_empty()).then(|| supplier.to_owned()),
                peak_kwh: price(&r.peak, None)?.ok_or(Field::Prices)?,
                off_peak_kwh: price(&r.off_peak, None)?,
                subscription_month: price(&r.subscription, Some(0.0))?.unwrap_or_default(),
                export_kwh: price(&r.export, Some(0.0))?.unwrap_or_default(),
            })
        })
        .collect()
}

/// The currency picker, the period rows and add/delete. `children` render under the block, where
/// the caller shows its validation messages.
#[component]
pub fn PriceEditor(draft: RwSignal<Draft>, children: Children) -> impl IntoView {
    let lang = use_context::<RwSignal<Lang>>();
    let t = move |k: HomeText| home_text(lang.map_or(Lang::En, |l| l.get()), k);
    // "Other" is on when the code is not one of the offered ones, or was picked.
    let other =
        RwSignal::new(draft.with_untracked(|d| {
            !d.currency.is_empty() && !CURRENCIES.contains(&d.currency.as_str())
        }));
    let select_value = move || {
        draft.with(|d| {
            if other.get() {
                "other".to_owned()
            } else {
                d.currency.clone()
            }
        })
    };
    let pick = move |ev| {
        let v = event_target_value(&ev);
        if v == "other" {
            other.set(true);
            draft.update(|d| {
                if CURRENCIES.contains(&d.currency.as_str()) {
                    d.currency.clear();
                }
            });
        } else {
            other.set(false);
            draft.update(|d| d.currency = v);
        }
    };
    let has_off_peak = move || {
        draft.with(|d| {
            !d.off_peak.is_empty()
                || d.off_peak_device.is_some()
                || d.prices.iter().any(|r| !r.off_peak.trim().is_empty())
        })
    };
    view! {
        <div class="climate-field home-settings__prices">
            <span class="climate-field__label">{move || t(HomeText::PricesTitle)}</span>
            <p class="settings__hint">{move || t(HomeText::PricesHint)}</p>
            <div class="home-settings__window">
                <label class="climate-field__label" for="home-Currency">
                    {move || t(HomeText::Currency)}
                </label>
                <select
                    id="home-Currency"
                    class="field"
                    prop:value=select_value
                    on:change=pick
                >
                    <option value="">{move || t(HomeText::CurrencyChoose)}</option>
                    {CURRENCIES
                        .iter()
                        .map(|c| view! { <option value=*c>{*c}</option> })
                        .collect_view()}
                    <option value="other">{move || t(HomeText::CurrencyOther)}</option>
                </select>
                {move || {
                    other
                        .get()
                        .then(|| {
                            view! {
                                <input
                                    class="field"
                                    type="text"
                                    maxlength="3"
                                    aria-label=move || t(HomeText::CurrencyOther)
                                    prop:value=move || draft.with(|d| d.currency.clone())
                                    on:input=move |ev| {
                                        let v = event_target_value(&ev).to_uppercase();
                                        draft.update(|d| d.currency = v);
                                    }
                                />
                            }
                        })
                }}
            </div>
            {move || {
                let rows = draft.with(|d| d.prices.len());
                let off_peak = has_off_peak();
                (0..rows)
                    .map(|i| {
                        let get = move |f: fn(&PriceRow) -> &String| {
                            move || {
                                draft.with(|d| d.prices.get(i).map(|r| f(r).clone()).unwrap_or_default())
                            }
                        };
                        let set = move |f: fn(&mut PriceRow) -> &mut String| {
                            move |ev| {
                                let v = event_target_value(&ev);
                                draft.update(|d| {
                                    if let Some(row) = d.prices.get_mut(i) {
                                        *f(row) = v;
                                    }
                                });
                            }
                        };
                        let text = move |label: HomeText,
                                         f: fn(&PriceRow) -> &String,
                                         g: fn(&mut PriceRow) -> &mut String,
                                         date: bool| {
                            view! {
                                <label class="home-settings__price-field">
                                    <span class="climate-field__label">{move || t(label)}</span>
                                    <input
                                        class="field"
                                        type=if date { "date" } else { "text" }
                                        inputmode="decimal"
                                        prop:value=get(f)
                                        on:change=set(g)
                                    />
                                </label>
                            }
                        };
                        view! {
                            <div class="home-settings__price">
                                {text(HomeText::PriceSince, |r| &r.since, |r| &mut r.since, true)}
                                <label class="home-settings__price-field">
                                    <span class="climate-field__label">{move || t(HomeText::PriceSupplier)}</span>
                                    <input
                                        class="field"
                                        type="search"
                                        maxlength="60"
                                        prop:value=get(|r| &r.supplier)
                                        on:change=set(|r| &mut r.supplier)
                                    />
                                </label>
                                {text(HomeText::PricePeak, |r| &r.peak, |r| &mut r.peak, false)}
                                {off_peak
                                    .then(|| {
                                        text(
                                            HomeText::PriceOffPeak,
                                            |r| &r.off_peak,
                                            |r| &mut r.off_peak,
                                            false,
                                        )
                                    })}
                                {text(
                                    HomeText::PriceSubscription,
                                    |r| &r.subscription,
                                    |r| &mut r.subscription,
                                    false,
                                )}
                                {text(HomeText::PriceExport, |r| &r.export, |r| &mut r.export, false)}
                                <button
                                    type="button"
                                    class="btn btn--compact"
                                    on:click=move |_| {
                                        draft.update(|d| {
                                            if i < d.prices.len() {
                                                d.prices.remove(i);
                                            }
                                        })
                                    }
                                >
                                    {move || t(HomeText::RemoveWindow)}
                                </button>
                            </div>
                        }
                    })
                    .collect_view()
            }}
            <button
                type="button"
                class="btn btn--compact home-settings__add"
                on:click=move |_| draft.update(|d| d.prices.push(PriceRow::default()))
            >
                {move || t(HomeText::AddPrice)}
            </button>
            {children()}
        </div>
    }
}
