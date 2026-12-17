//! CSV export of what the history page and the grid day card draw: pure builders (RFC 4180,
//! comma separated, UTF-8 with a byte-order mark so a spreadsheet reads the accents) and the
//! browser download.

use chrono::{DateTime, SecondsFormat, TimeZone, Utc};
use chrono_tz::Europe::Paris;
use nidoo_api::{DailyPer, GridDay, HistoryDaily, HistorySeries};

/// What opens every file, so Excel reads UTF-8.
const BOM: &str = "\u{feff}";

/// One field, quoted when it holds a comma, a quote or a line break.
pub fn escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

/// A number as written in the file; a value that is not finite is an empty cell.
fn num(v: f64) -> String {
    if v.is_finite() {
        v.to_string()
    } else {
        String::new()
    }
}

fn local(unix: i64) -> DateTime<chrono_tz::Tz> {
    Paris
        .timestamp_opt(unix, 0)
        .single()
        .unwrap_or_else(|| Paris.from_utc_datetime(&Utc.timestamp_opt(0, 0).unwrap().naive_utc()))
}

/// House time, ISO 8601 with its offset: `2026-12-13T10:30:00+01:00`.
fn iso(unix: i64) -> String {
    local(unix).to_rfc3339_opts(SecondsFormat::Secs, false)
}

fn file(header: &str, rows: impl Iterator<Item = String>) -> String {
    let mut out = String::from(BOM);
    out.push_str(header);
    out.push_str("\r\n");
    for row in rows {
        out.push_str(&row);
        out.push_str("\r\n");
    }
    out
}

/// A chart series: one row per point with its mean, its lowest and highest reading, and the
/// `unit` they are in (an empty cell when unknown).
pub fn series_csv(s: &HistorySeries, unit: Option<&str>) -> String {
    let unit = escape(unit.unwrap_or_default());
    file(
        "time,unix,mean,min,max,unit",
        s.points.iter().map(|&(t, mean, min, max)| {
            format!(
                "{},{t},{},{},{},{unit}",
                iso(t),
                num(mean),
                num(min),
                num(max)
            )
        }),
    )
}

/// Daily bars: one row per bucket, `time` being the house-local hour, day or month it starts.
pub fn daily_csv(d: &HistoryDaily, per: DailyPer) -> String {
    file(
        "time,unix,kwh",
        d.days.iter().map(|&(t, kwh)| {
            let time = match per {
                DailyPer::Hour => iso(t),
                DailyPer::Day => local(t).format("%Y-%m-%d").to_string(),
                DailyPer::Month => local(t).format("%Y-%m").to_string(),
            };
            format!("{time},{t},{}", num(kwh))
        }),
    )
}

/// The grid day: one row per half hour.
pub fn grid_day_csv(d: &GridDay) -> String {
    file(
        "time,unix,off_peak_kwh,peak_kwh,export_kwh",
        d.slots.iter().map(|s| {
            format!(
                "{},{},{},{},{}",
                iso(s.start),
                s.start,
                num(s.off_peak),
                num(s.peak),
                num(s.export)
            )
        }),
    )
}

/// The house-local date of `unix`, `YYYY-MM-DD`.
pub fn day_of(unix: i64) -> String {
    local(unix).format("%Y-%m-%d").to_string()
}

/// `nidoo-<what>-<tag>.csv`, with `what` cut down to letters, digits and dashes.
pub fn file_name(what: &str, tag: &str) -> String {
    let clean = |s: &str| {
        let s: String = s
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        s.split('-')
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("-")
    };
    format!("nidoo-{}-{}.csv", clean(what), clean(tag))
}

/// Hands `csv` to the browser as a file called `name`.
pub fn download(name: &str, csv: &str) {
    download_as(name, csv, "text/csv;charset=utf-8");
}

/// Hands `json` to the browser as a file called `name`.
pub fn download_json(name: &str, json: &str) {
    download_as(name, json, "application/json");
}

/// Hands `body` to the browser as a file called `name`, of content type `mime`.
#[cfg(target_arch = "wasm32")]
pub fn download_as(name: &str, body: &str, mime: &str) {
    use wasm_bindgen::JsCast;
    let run = || -> Option<()> {
        let parts = js_sys::Array::of1(&wasm_bindgen::JsValue::from_str(body));
        let opts = web_sys::BlobPropertyBag::new();
        opts.set_type(mime);
        let blob = web_sys::Blob::new_with_str_sequence_and_options(&parts, &opts).ok()?;
        let url = web_sys::Url::create_object_url_with_blob(&blob).ok()?;
        let click = || -> Option<()> {
            let doc = web_sys::window()?.document()?;
            let body = doc.body()?;
            let a = doc
                .create_element("a")
                .ok()?
                .dyn_into::<web_sys::HtmlElement>()
                .ok()?;
            a.set_attribute("href", &url).ok()?;
            a.set_attribute("download", name).ok()?;
            // Firefox ignores a click on an anchor outside the document.
            body.append_child(&a).ok()?;
            a.click();
            let _ = body.remove_child(&a);
            Some(())
        };
        let _ = click();
        // Some browsers (Safari, Firefox) read the object only after the click
        // returns: release it a bit later, as `backup_settings::save_zip` does.
        leptos::task::spawn_local(async move {
            gloo_timers::future::TimeoutFuture::new(10_000).await;
            let _ = web_sys::Url::revoke_object_url(&url);
        });
        Some(())
    };
    let _ = run();
}

#[cfg(not(target_arch = "wasm32"))]
pub fn download_as(_name: &str, _body: &str, _mime: &str) {}

#[cfg(test)]
mod tests {
    use super::*;
    use nidoo_api::GridSlot;

    fn body(csv: &str) -> Vec<String> {
        csv.strip_prefix(BOM)
            .unwrap()
            .split("\r\n")
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect()
    }

    #[test]
    fn escape_quotes_only_what_needs_it() {
        assert_eq!(escape("plain"), "plain");
        assert_eq!(escape("a,b"), "\"a,b\"");
        assert_eq!(escape("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(escape("two\nlines"), "\"two\nlines\"");
    }

    #[test]
    fn a_series_has_a_row_per_point_in_house_time() {
        // 2026-12-13 09:00:00Z is 10:00 in Paris (winter); 2026-07-01 10:00:00Z is 12:00 (summer).
        let s = HistorySeries {
            window: 300,
            points: vec![
                (1_797_152_400, 20.5, 20.0, 21.0),
                (1_782_900_000, 1.0, 1.0, 1.0),
            ],
            span: None,
        };
        let lines = body(&series_csv(&s, Some("°C")));
        assert_eq!(lines[0], "time,unix,mean,min,max,unit");
        assert_eq!(
            lines[1],
            "2026-12-13T10:00:00+01:00,1797152400,20.5,20,21,°C"
        );
        assert!(lines[2].starts_with("2026-07-01T12:00:00+02:00,1782900000,1,1,1,°C"));
        assert_eq!(lines.len(), 3);
    }

    #[test]
    fn a_non_finite_value_is_an_empty_cell() {
        let s = HistorySeries {
            window: 60,
            points: vec![(0, f64::NAN, 1.0, f64::INFINITY)],
            span: None,
        };
        assert_eq!(
            body(&series_csv(&s, None))[1],
            "1970-01-01T01:00:00+01:00,0,,1,,"
        );
    }

    #[test]
    fn a_series_names_its_unit_on_every_row() {
        // A counter's day chart draws its paired power sensor: the rows say watts.
        let s = HistorySeries {
            window: 60,
            points: vec![(0, 1500.0, 1200.0, 1800.0)],
            span: None,
        };
        assert_eq!(
            body(&series_csv(&s, Some("W")))[1],
            "1970-01-01T01:00:00+01:00,0,1500,1200,1800,W"
        );
        // A unit with a comma is quoted.
        assert!(body(&series_csv(&s, Some("a,b")))[1].ends_with(",\"a,b\""));
    }

    #[test]
    fn bars_are_labelled_by_their_unit() {
        // 2026-12-12 23:00:00Z = 2026-12-13 00:00 Paris.
        let d = HistoryDaily {
            days: vec![(1_797_116_400, 12.25)],
            span: None,
        };
        assert_eq!(
            body(&daily_csv(&d, DailyPer::Day))[1],
            "2026-12-13,1797116400,12.25"
        );
        assert_eq!(
            body(&daily_csv(&d, DailyPer::Month))[1],
            "2026-12,1797116400,12.25"
        );
        assert_eq!(
            body(&daily_csv(&d, DailyPer::Hour))[1],
            "2026-12-13T00:00:00+01:00,1797116400,12.25"
        );
        assert_eq!(body(&daily_csv(&d, DailyPer::Day))[0], "time,unix,kwh");
    }

    #[test]
    fn the_grid_day_has_a_row_per_half_hour() {
        let slot = |start, off_peak, peak, export| GridSlot {
            start,
            local: String::new(),
            off_peak,
            peak,
            export,
        };
        let d = GridDay {
            date: "2026-12-13".into(),
            today: "2026-12-13".into(),
            first_date: None,
            day_slots: 48,
            slots: vec![
                slot(1_797_116_400, 0.5, 0.0, 0.0),
                slot(1_797_118_200, 0.0, 0.25, 0.1),
            ],
            bands: vec![],
            totals: nidoo_api::GridTotals {
                off_peak: 0.5,
                peak: 0.25,
                export: 0.1,
            },
            has_export: true,
            tariffs: true,
            cost: None,
        };
        let lines = body(&grid_day_csv(&d));
        assert_eq!(lines[0], "time,unix,off_peak_kwh,peak_kwh,export_kwh");
        assert_eq!(lines[1], "2026-12-13T00:00:00+01:00,1797116400,0.5,0,0");
        assert_eq!(lines[2], "2026-12-13T00:30:00+01:00,1797118200,0,0.25,0.1");
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(
            file_name("Linky / Index", "2026-12-13"),
            "nidoo-linky-index-2026-12-13.csv"
        );
        assert_eq!(
            file_name("sensor.temp_salon", "7d"),
            "nidoo-sensor-temp-salon-7d.csv"
        );
    }

    /// The user guide's "Export to CSV" paragraph, which lists each file's columns.
    fn export_doc() -> &'static str {
        let doc = include_str!("../../../docs/users/history.md");
        let start = doc
            .find("### Export to CSV")
            .expect("history.md has an Export to CSV section");
        let rest = &doc[start..];
        let end = rest[3..].find("\n#").map_or(rest.len(), |i| i + 3);
        &rest[..end]
    }

    /// `(`a`, `b`)`: how the guide writes a header's columns.
    fn as_documented(csv: &str) -> String {
        let header = &body(csv)[0];
        let cols: Vec<String> = header.split(',').map(|c| format!("`{c}`")).collect();
        format!("({})", cols.join(", "))
    }

    #[test]
    fn the_user_guide_lists_every_export_column() {
        let doc = export_doc();
        let series = HistorySeries {
            window: 60,
            points: vec![],
            span: None,
        };
        let daily = HistoryDaily {
            days: vec![],
            span: None,
        };
        let grid = GridDay {
            date: String::new(),
            today: String::new(),
            first_date: None,
            day_slots: 48,
            slots: vec![],
            bands: vec![],
            totals: nidoo_api::GridTotals {
                off_peak: 0.0,
                peak: 0.0,
                export: 0.0,
            },
            has_export: false,
            tariffs: false,
            cost: None,
        };
        for csv in [
            series_csv(&series, None),
            daily_csv(&daily, DailyPer::Day),
            grid_day_csv(&grid),
        ] {
            let cols = as_documented(&csv);
            assert!(
                doc.contains(&cols),
                "docs/users/history.md does not list {cols}"
            );
        }
    }
}
