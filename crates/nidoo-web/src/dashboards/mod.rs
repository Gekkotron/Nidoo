pub mod camera_widget;
pub mod config_sheet;
pub mod edit;
pub mod energy_stat;
pub mod flow_button;
pub mod grid;
pub mod history_widget;
pub mod library;
pub mod room_group;
pub mod widget;

use leptos::prelude::*;
use nidoo_api::DashboardView;
use nidoo_core::dashboard::Dashboard;

use crate::api;
use crate::house::House;
use crate::i18n::{
    Key, Lang, dashboard_copy_name, dashboard_import_failed, dashboard_import_newer, text,
};
use nidoo_core::dashboard::{ImportError, copy_of, export_json, parse_import};

/// Saves an empty "New dashboard" after the last one and adds it to `house`; returns its id.
/// The name is written in `lang`, the language active at the click, and is never re-translated.
/// `None` when the save fails: the list stays as it was and the edit-mode task owns error display.
pub(crate) async fn create_dashboard(house: House, lang: Lang) -> Option<String> {
    let order = house
        .dashboards
        .with_untracked(|list| list.iter().map(|d| d.dashboard.order).max().unwrap_or(0) + 1);
    let d = Dashboard {
        id: format!("d_{}", gen_id()),
        name: text(lang, Key::NewDashboard).to_owned(),
        order,
        widgets: Vec::new(),
        show_header: false,
    };
    let saved = api::put_dashboard(&d).await.ok()?;
    let id = saved.id.clone();
    house.dashboards.update(|list| {
        list.push(DashboardView {
            dashboard: saved,
            synthesized: false,
        });
    });
    Some(id)
}

/// Saves `d` (its id and order are replaced) after the last dashboard and adds it to `house`;
/// returns its id, or the hub's error.
async fn save_as_new(
    house: House,
    d: Dashboard,
    name: String,
) -> Result<String, nidoo_api::ApiError> {
    let order = house
        .dashboards
        .with_untracked(|list| list.iter().map(|v| v.dashboard.order).max().unwrap_or(0) + 1);
    let copy = copy_of(&d, format!("d_{}", gen_id()), name, order);
    let saved = api::put_dashboard(&copy).await?;
    let id = saved.id.clone();
    house.dashboards.update(|list| {
        list.push(DashboardView {
            dashboard: saved,
            synthesized: false,
        });
    });
    Ok(id)
}

/// Saves a copy of `source`, named "<name> (copy)" in `lang`; returns its id.
pub(crate) async fn duplicate_dashboard(
    house: House,
    lang: Lang,
    source: Dashboard,
) -> Result<String, nidoo_api::ApiError> {
    let name = dashboard_copy_name(lang, &source.name);
    save_as_new(house, source, name).await
}

/// The text of the dashboard export file.
pub(crate) fn export_text(d: &Dashboard) -> String {
    export_json(d)
}

/// The file name of an export: `nidoo-dashboard-kitchen.json`, accents folded so "Séjour"
/// gives `nidoo-dashboard-sejour.json`.
pub(crate) fn export_file_name(d: &Dashboard) -> String {
    let slug: String = nidoo_api::search::fold(&d.name)
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let slug = slug
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if slug.is_empty() {
        "nidoo-dashboard.json".to_owned()
    } else {
        format!("nidoo-dashboard-{slug}.json")
    }
}

/// Reads the text of a picked file as a dashboard and saves it as a new one; returns its id, or
/// the sentence to show when the file or the hub refuses it.
pub(crate) async fn import_dashboard(
    house: House,
    lang: Lang,
    text: &str,
) -> Result<String, String> {
    let d = parse_import(text).map_err(|e| match e {
        ImportError::Newer(_) => dashboard_import_newer(lang).to_owned(),
        ImportError::Unreadable(detail) => dashboard_import_failed(lang, &detail),
    })?;
    let name = if d.name.trim().is_empty() {
        text_of(lang, Key::NewDashboard)
    } else {
        d.name.clone()
    };
    save_as_new(house, d, name).await.map_err(|e| e.error)
}

fn text_of(lang: Lang, key: Key) -> String {
    text(lang, key).to_owned()
}

/// A short URL-safe id from the clock; avoids a uuid dependency for a single-user client.
fn gen_id() -> String {
    format!("{:x}", js_sys::Date::now() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> Dashboard {
        Dashboard {
            id: "d".into(),
            name: name.into(),
            order: 0,
            widgets: Vec::new(),
            show_header: false,
        }
    }

    #[test]
    fn export_file_names_fold_accents_instead_of_dropping_letters() {
        let file = |name: &str| export_file_name(&named(name));
        assert_eq!(file("Séjour"), "nidoo-dashboard-sejour.json");
        assert_eq!(file("Été"), "nidoo-dashboard-ete.json");
        assert_eq!(
            file("Chambre d'Amélie  2"),
            "nidoo-dashboard-chambre-d-amelie-2.json"
        );
        assert_eq!(file("Œuvre"), "nidoo-dashboard-oeuvre.json");
        assert_eq!(file("客厅"), "nidoo-dashboard.json");
        assert_eq!(file("   "), "nidoo-dashboard.json");
    }
}
