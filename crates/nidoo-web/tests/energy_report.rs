#![cfg(target_arch = "wasm32")]

use chrono::{Datelike, NaiveDate};
use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use leptos::task::tick;
use leptos_router::components::Router;
use nidoo_web::energy_report::year_ranges;
use nidoo_web::i18n::Lang;
use nidoo_web::screens::energy_report::EnergyReportScreen;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::*;
#[path = "support/fetch_stub.rs"]
mod fetch_stub;
use fetch_stub::FetchStub;
wasm_bindgen_test_configure!(run_in_browser);

fn today() -> NaiveDate {
    let d = js_sys::Date::new_0();
    NaiveDate::from_ymd_opt(
        d.get_utc_full_year() as i32,
        d.get_utc_month() + 1,
        d.get_utc_date(),
    )
    .unwrap()
}

fn row(start: &str, off: f64, peak: f64, total: Option<f64>) -> serde_json::Value {
    serde_json::json!({
        "start": start,
        "kwh": {"off_peak": off, "peak": peak, "export": 0.0, "solar": null, "solar_used": null},
        "cost": total.map(|t| serde_json::json!({
            "off_peak": t * 0.3, "peak": t * 0.5, "subscription": t * 0.2, "export": 0.0, "total": t
        })),
        "solar_saving": null,
        "supplier": "Octopus",
        "hours_covered": 744,
        "hours_expected": 744,
    })
}

fn report(from: NaiveDate, to: NaiveDate, rows: Vec<serde_json::Value>, covered: u32) -> String {
    serde_json::json!({
        "from": from.to_string(),
        "to": to.to_string(),
        "per": "month",
        "currency": "EUR",
        "rows": rows,
        "totals": {
            "kwh": {"off_peak": 200.0, "peak": 100.0, "export": 0.0, "solar": null, "solar_used": null},
            "cost": {"off_peak": 4.0, "peak": 6.0, "subscription": 2.34, "export": 0.0, "total": 12.34},
            "solar_saving": 3.0,
            "days_without_price": 0,
            "hours_covered": covered,
            "hours_expected": 1488,
        },
    })
    .to_string()
}

async fn settle() {
    for _ in 0..8 {
        TimeoutFuture::new(15).await;
        tick().await;
    }
}

#[wasm_bindgen_test]
async fn report_renders_months_and_tiles() {
    // Headless Chrome renders French; pin the language the screen reads.
    web_sys::window()
        .unwrap()
        .local_storage()
        .unwrap()
        .unwrap()
        .set_item("nidoo.lang", "en")
        .unwrap();
    let today = today();
    let ((from, to), (last_from, last_to)) = year_ranges(today.year(), today);
    let stub = FetchStub::install();
    // gloo's `Request::get` leaves a trailing `&` on the query; sibling tests stub it too.
    let url =
        |f: NaiveDate, t: NaiveDate| format!("/api/v1/energy/cost?from={f}&to={t}&per=month&");
    let this_year = report(
        from,
        to,
        vec![
            row(&format!("{}-01-01", from.year()), 120.0, 60.0, Some(7.0)),
            row(&format!("{}-02-01", from.year()), 80.0, 40.0, None),
        ],
        1488,
    );
    // Last year answers with under 95 % of its hours: the change tile stays empty.
    let last_year = report(
        last_from,
        last_to,
        vec![row(
            &format!("{}-01-01", last_from.year()),
            100.0,
            50.0,
            Some(6.0),
        )],
        700,
    );
    stub.reply("GET", &url(from, to), 200, &this_year);
    stub.reply("GET", &url(last_from, last_to), 200, &last_year);

    let document = web_sys::window().unwrap().document().unwrap();
    let host = document.create_element("div").unwrap();
    document.body().unwrap().append_child(&host).unwrap();
    std::mem::forget(leptos::mount::mount_to(
        host.clone().unchecked_into(),
        move || {
            provide_context(RwSignal::new(Lang::En));
            nidoo_web::nav::install_nav();
            view! {
                <Router>
                    <EnergyReportScreen />
                </Router>
            }
        },
    ));
    // The screen awaits two fetches in turn; poll (up to ~6 s) rather than guess a settle time.
    for _ in 0..240 {
        if host
            .query_selector(".energy-report__tile-value")
            .unwrap()
            .is_some()
        {
            break;
        }
        TimeoutFuture::new(25).await;
    }
    settle().await;
    let seen = format!(
        "requests: {:?}; page: {}",
        stub.requests()
            .iter()
            .map(|r| format!("{} {}", r.method, r.url))
            .collect::<Vec<_>>(),
        host.text_content().unwrap_or_default()
    );

    let texts = |selector: &str| -> Vec<String> {
        let nodes = host.query_selector_all(selector).unwrap();
        (0..nodes.length())
            .map(|i| nodes.item(i).unwrap().text_content().unwrap_or_default())
            .collect()
    };
    let values = texts(".energy-report__tile-value");
    assert_eq!(values.len(), 5, "{values:?}; {seen}");
    assert_eq!(values[0], "€12.34", "{values:?}; {seen}");
    assert_eq!(
        values[4], "—",
        "change tile with a partial last year: {values:?}"
    );
    assert_eq!(texts(".energy-report__table tbody tr").len(), 2);
    assert_eq!(
        host.query_selector_all(".energy-report__column")
            .unwrap()
            .length(),
        2
    );
    assert!(
        host.query_selector(".energy-report__no-price")
            .unwrap()
            .is_some(),
        "the priceless month is marked"
    );
}
