//! Dashboards as files: the JSON a dashboard is exported to and imported from, and the copy a
//! duplicate or an import saves. The hub still validates the result on save.

use serde::Serialize;
use serde_json::Value;

use super::{Dashboard, WidgetKind};

/// The `format` tag of an export.
pub const EXPORT_FORMAT: &str = "nidoo-dashboard";
/// The export layout version; an import refuses a newer one.
pub const EXPORT_VERSION: u32 = 1;

#[derive(Serialize)]
struct Export<'a> {
    format: &'static str,
    version: u32,
    dashboard: &'a Dashboard,
}

/// Why a file is not a dashboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportError {
    /// Not JSON, or not shaped like a dashboard (the detail is serde's).
    Unreadable(String),
    /// Written by a newer Nidoo.
    Newer(u32),
}

/// The file an export downloads: the dashboard under a `format` and `version` tag, pretty
/// printed so it diffs and edits by hand.
pub fn export_json(d: &Dashboard) -> String {
    serde_json::to_string_pretty(&Export {
        format: EXPORT_FORMAT,
        version: EXPORT_VERSION,
        dashboard: d,
    })
    .unwrap_or_default()
}

/// Reads an export, or a bare dashboard document (what `GET /api/v1/dashboards/{id}` and the
/// MCP `get_dashboard` return). Widgets of a kind this build does not know are dropped, as
/// `decode_dashboard` does. The id and order are the file's: save through [`copy_of`].
pub fn parse_import(text: &str) -> Result<Dashboard, ImportError> {
    let mut value: Value =
        serde_json::from_str(text).map_err(|e| ImportError::Unreadable(e.to_string()))?;
    if value.get("format").and_then(Value::as_str) == Some(EXPORT_FORMAT) {
        let version = value.get("version").and_then(Value::as_u64).unwrap_or(1);
        if version > u64::from(EXPORT_VERSION) {
            return Err(ImportError::Newer(version as u32));
        }
        value = value
            .get_mut("dashboard")
            .map(Value::take)
            .ok_or_else(|| ImportError::Unreadable("missing `dashboard`".into()))?;
    } else if value.get("dashboard").is_some_and(Value::is_object) {
        // The API and MCP view: `{"dashboard": {...}, "synthesized": bool}`.
        value = value["dashboard"].take();
    }
    if let Some(widgets) = value.get_mut("widgets").and_then(Value::as_array_mut) {
        widgets.retain(|w| {
            w.get("kind")
                .is_none_or(|k| serde_json::from_value::<WidgetKind>(k.clone()).is_ok())
        });
    }
    // A hand-written file may leave out the bookkeeping.
    if let Some(map) = value.as_object_mut() {
        map.entry("id")
            .or_insert_with(|| Value::String(String::new()));
        map.entry("order").or_insert_with(|| Value::from(0));
    }
    serde_json::from_value(value).map_err(|e| ImportError::Unreadable(e.to_string()))
}

/// `source` saved as a new dashboard: a new id, name and order, everything else kept.
pub fn copy_of(source: &Dashboard, id: String, name: String, order: u32) -> Dashboard {
    Dashboard {
        id,
        name,
        order,
        ..source.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dashboard::{Cell, Span, Widget, WidgetConfig};

    fn sample() -> Dashboard {
        Dashboard {
            id: "d_1".into(),
            name: "Kitchen".into(),
            order: 3,
            show_header: true,
            widgets: vec![Widget {
                id: "w1".into(),
                kind: WidgetKind::Light,
                span: Span::X2x1,
                config: WidgetConfig::Entity {
                    entity_id: "light.a".into(),
                    title: Some("Lamp".into()),
                },
                pos: Some(Cell { row: 1, col: 2 }),
            }],
        }
    }

    #[test]
    fn an_export_reads_back_the_same_dashboard() {
        let d = sample();
        assert_eq!(parse_import(&export_json(&d)), Ok(d));
    }

    #[test]
    fn an_export_is_tagged() {
        let v: Value = serde_json::from_str(&export_json(&sample())).unwrap();
        assert_eq!(v["format"], EXPORT_FORMAT);
        assert_eq!(v["version"], EXPORT_VERSION);
    }

    #[test]
    fn a_bare_dashboard_document_imports_too() {
        let d = sample();
        let bare = serde_json::to_string(&d).unwrap();
        assert_eq!(parse_import(&bare), Ok(d));
    }

    #[test]
    fn an_api_dashboard_view_imports() {
        // `GET /api/v1/dashboards/{id}` and MCP `get_dashboard` wrap the dashboard.
        let d = sample();
        let view = serde_json::json!({ "dashboard": d, "synthesized": false }).to_string();
        assert_eq!(parse_import(&view), Ok(d));
    }

    #[test]
    fn a_file_without_id_or_order_imports() {
        let d = parse_import(r#"{"name":"X","widgets":[]}"#).unwrap();
        assert_eq!((d.id.as_str(), d.order, d.name.as_str()), ("", 0, "X"));
    }

    #[test]
    fn unknown_widget_kinds_are_dropped() {
        let text = r#"{"name":"X","widgets":[
            {"id":"a","kind":"hologram","span":"1x1","config":{"entity_id":"x"}},
            {"id":"b","kind":"light","span":"1x1","config":{"entity_id":"light.a"}}]}"#;
        let d = parse_import(text).unwrap();
        assert_eq!(d.widgets.len(), 1);
        assert_eq!(d.widgets[0].id, "b");
    }

    #[test]
    fn a_newer_export_is_refused() {
        let text = r#"{"format":"nidoo-dashboard","version":99,"dashboard":{}}"#;
        assert_eq!(parse_import(text), Err(ImportError::Newer(99)));
    }

    #[test]
    fn junk_is_unreadable() {
        assert!(matches!(
            parse_import("not json"),
            Err(ImportError::Unreadable(_))
        ));
        assert!(matches!(
            parse_import(r#"{"widgets": 3}"#),
            Err(ImportError::Unreadable(_))
        ));
        assert!(matches!(
            parse_import(r#"{"format":"nidoo-dashboard","version":1}"#),
            Err(ImportError::Unreadable(_))
        ));
    }

    #[test]
    fn a_copy_keeps_the_widgets_and_takes_the_new_identity() {
        let src = sample();
        let c = copy_of(&src, "d_2".into(), "Kitchen (copy)".into(), 4);
        assert_eq!(
            (c.id.as_str(), c.name.as_str(), c.order),
            ("d_2", "Kitchen (copy)", 4)
        );
        assert_eq!(c.widgets, src.widgets);
        assert_eq!(c.show_header, src.show_header);
    }
}
