//! The Zigbee devices of the house, with the discovery topics the hub ignored.
//!
//! Admin / diagnostics screen reached from Settings; the top nav no longer links to it, and
//! user-facing groups moved to [`crate::screens::groups`].

use std::collections::{BTreeMap, BTreeSet};

use leptos::prelude::*;
use leptos_router::components::A;
use nidoo_api::{AreaView, DeviceView, EntityView};

use crate::format::{list_label, room_name, wrap_id};
use crate::house::House;
use crate::i18n::devices::{
    DeviceText, availability_text, devices_count, ignored_topics, link_quality_badge,
    show_more_devices, use_device_text,
};
use crate::i18n::{Lang, use_lang};
use crate::icons::MAGNIFIER;
use crate::screens::entity_sheet::availability_class;

/// Rows rendered at first, and added by each "Show more": a house with 300+ devices would
/// otherwise mount every row at once.
const DEVICE_PAGE: usize = 60;

/// The rows to render now: the cap, or all of them when fewer are left.
fn visible_count(limit: usize, total: usize) -> usize {
    limit.min(total)
}

/// The row cap together with the search it was raised for, so a new search reads the first
/// page in the same render instead of re-mounting the old cap's rows until an effect resets it.
#[derive(Clone, Debug, PartialEq)]
struct Paging {
    query: String,
    limit: usize,
}

impl Default for Paging {
    fn default() -> Self {
        Self::first_page("")
    }
}

impl Paging {
    /// The paging after the search box changes to `query`: its first page, whatever was
    /// raised before, so going back to an earlier search does not bring its old cap back.
    fn first_page(query: &str) -> Self {
        Self {
            query: query.to_owned(),
            limit: DEVICE_PAGE,
        }
    }

    /// The cap for `query`: the raised one if it belongs to `query`, else the first page.
    fn limit_for(&self, query: &str) -> usize {
        if self.query == query {
            self.limit
        } else {
            DEVICE_PAGE
        }
    }

    /// The paging after a "Show more" press while `query` is shown: one page more.
    fn more(&self, query: &str) -> Self {
        Self {
            query: query.to_owned(),
            limit: self.limit_for(query) + DEVICE_PAGE,
        }
    }
}

/// How many rows the next "Show more" press adds: a page, or what is left.
fn next_step(limit: usize, total: usize) -> usize {
    DEVICE_PAGE.min(total.saturating_sub(limit))
}

/// True when the device's name, model, vendor, IEEE address or one of its `rooms` contains
/// `query`, ignoring case. A blank query matches everything.
fn matches(device: &DeviceView, rooms: &[String], query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || [
            Some(device.friendly_name.as_str()),
            device.model.as_deref(),
            device.vendor.as_deref(),
            Some(device.ieee.as_str()),
        ]
        .into_iter()
        .flatten()
        .chain(rooms.iter().map(String::as_str))
        .any(|field| field.to_lowercase().contains(&query))
}

/// The rooms of the device's entities by name, sorted and without repeats.
pub(crate) fn device_rooms(
    device: &DeviceView,
    entities: &BTreeMap<String, EntityView>,
    areas: &[AreaView],
) -> Vec<String> {
    let rooms: BTreeSet<String> = device
        .entity_ids
        .iter()
        .filter_map(|id| entities.get(id))
        .filter_map(|e| room_name(areas, &e.area))
        .collect();
    rooms.into_iter().collect()
}

/// The rooms as one line, "No room" when the device has none.
fn room_line(lang: Lang, rooms: &[String]) -> String {
    if rooms.is_empty() {
        crate::i18n::devices::device_text(lang, DeviceText::NoRoom).to_owned()
    } else {
        rooms.join(", ")
    }
}

/// "Model · Vendor", whichever of the two is known.
fn model_line(device: &DeviceView) -> String {
    let parts: Vec<&str> = [device.model.as_deref(), device.vendor.as_deref()]
        .into_iter()
        .flatten()
        .collect();
    if parts.is_empty() {
        "—".to_owned()
    } else {
        parts.join(" · ")
    }
}

#[component]
fn DeviceRow(device: DeviceView, expanded: RwSignal<Option<String>>) -> impl IntoView {
    let house = expect_context::<House>();
    let lang = use_lang();
    let t = use_device_text();
    let id = device.id.clone();
    let open = {
        let id = id.clone();
        Memo::new(move |_| expanded.with(|e| e.as_deref() == Some(id.as_str())))
    };
    let toggle = move |_| {
        let id = id.clone();
        expanded.update(|e| {
            *e = if e.as_deref() == Some(id.as_str()) {
                None
            } else {
                Some(id)
            }
        });
    };
    let room = {
        let device = device.clone();
        move || {
            house.entities.with(|m| {
                house
                    .areas
                    .with(|a| room_line(lang(), &device_rooms(&device, m, a)))
            })
        }
    };
    let ids = device.entity_ids.clone();
    let links = move || {
        house.entities.with(|m| {
            ids.iter()
                .filter_map(|id| m.get(id).cloned())
                .collect::<Vec<_>>()
        })
    };
    let entity_count = device.entity_ids.len();
    view! {
        <li class="device" class:device--open=move || open.get()>
            <button
                type="button"
                class="device__head"
                aria-expanded=move || open.get().to_string()
                on:click=toggle
            >
                <span
                    class=availability_class(device.availability)
                    title=move || availability_text(lang(), device.availability)
                ></span>
                <span class="device__titles">
                    <span class="device__name">{wrap_id(&device.friendly_name)}</span>
                    <span class="device__room">{room}</span>
                    <span class="device__model">{model_line(&device)}</span>
                </span>
                <span class="device__badges">
                    {device
                        .update
                        .clone()
                        .filter(|u| u.available)
                        .map(|u| {
                            view! {
                                <span class="chip-badge device__update-badge" title=move || t(DeviceText::FirmwareUpdate)>
                                    {format!("v{}", u.latest.unwrap_or_default())}
                                </span>
                            }
                        })}
                    {device
                        .battery
                        .map(|b| view! { <span class="chip-badge">{format!("{b}\u{a0}%")}</span> })}
                    {device
                        .linkquality
                        .map(|q| view! { <span class="chip-badge">{move || link_quality_badge(q)}</span> })}
                    <span class="chip-badge" title=move || t(DeviceText::Entities)>
                        {entity_count}
                    </span>
                </span>
            </button>
            <Show when=move || open.get()>
                <div class="device__body">
                    <ul class="sheet__links">
                        {links()
                            .into_iter()
                            .map(|e| {
                                let href = format!("/entity/{}", crate::api::encode_id(&e.id));
                                view! {
                                    <li>
                                        <A href=href>{move || wrap_id(&list_label(lang(), &e))}</A>
                                    </li>
                                }
                            })
                            .collect_view()}
                    </ul>
                </div>
            </Show>
        </li>
    }
}

#[component]
pub fn DevicesScreen() -> impl IntoView {
    let house = expect_context::<House>();
    let query = RwSignal::new(String::new());
    let expanded = RwSignal::new(None::<String>);
    let filtered = Memo::new(move |_| {
        let query = query.get();
        let mut devices: Vec<DeviceView> = house.devices.with(|d| {
            house.entities.with(|m| {
                house.areas.with(|a| {
                    d.iter()
                        .filter(|d| matches(d, &device_rooms(d, m, a), &query))
                        .cloned()
                        .collect()
                })
            })
        });
        devices.sort_by_key(|d| d.friendly_name.to_lowercase());
        devices
    });
    let total = Memo::new(move |_| house.devices.with(Vec::len));
    // A new search starts again from the first page: the cap is read against the query, and
    // typing resets it, so returning to an earlier search does not restore its raised cap.
    let paging = RwSignal::new(Paging::default());
    let limit = Memo::new(move |_| query.with(|q| paging.with(|p| p.limit_for(q))));
    let visible = Memo::new(move |_| {
        filtered.with(|f| {
            f.iter()
                .take(visible_count(limit.get(), f.len()))
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    let more = Memo::new(move |_| next_step(limit.get(), filtered.with(Vec::len)));
    let lang = use_lang();
    let t = use_device_text();

    view! {
        <div class="devices">
            <h1 class="devices__title">{move || t(DeviceText::Zigbee2mqttDevices)}</h1>
            <label class="devices__search">
                <span class="devices__search-icon" inner_html=MAGNIFIER></span>
                <input
                    class="devices__search-input"
                    type="search"
                    placeholder=move || t(DeviceText::SearchPlaceholder)
                    aria-label=move || t(DeviceText::SearchDevices)
                    prop:value=move || query.get()
                    on:input=move |ev| {
                        let next = event_target_value(&ev);
                        paging.set(Paging::first_page(&next));
                        query.set(next);
                    }
                />
            </label>
            <p class="devices__count">
                {move || devices_count(lang(), filtered.with(Vec::len), total.get())}
            </p>
            <ul class="device-list">
                <For
                    each=move || visible.get()
                    key=|d| d.id.clone()
                    children=move |device| view! { <DeviceRow device expanded /> }
                />
            </ul>
            <Show when=move || { more.get() > 0 }>
                <button
                    type="button"
                    class="btn devices__more"
                    on:click=move |_| {
                        let next = query.with_untracked(|q| paging.with_untracked(|p| p.more(q)));
                        paging.set(next);
                    }
                >
                    {move || show_more_devices(lang(), more.get())}
                </button>
            </Show>
            <section class="sheet__panel">
                <h2 class="sheet__heading">
                    {move || ignored_topics(lang(), house.ignored.with(Vec::len))}
                </h2>
                <ul class="ignored-list">
                    <For
                        each=move || house.ignored.get()
                        key=|i| i.topic.clone()
                        children=|item| {
                            view! {
                                <li class="ignored-list__item">
                                    <code class="ignored-list__topic">{wrap_id(&item.topic)}</code>
                                    <span class="ignored-list__reason">{item.reason}</span>
                                </li>
                            }
                        }
                    />
                </ul>
            </section>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::{DEVICE_PAGE, Paging, matches, next_step, room_line, visible_count};
    use crate::i18n::Lang;
    use nidoo_api::DeviceView;
    use nidoo_core::model::Availability;

    fn device() -> DeviceView {
        DeviceView {
            id: "d1".into(),
            ieee: "0x00158D0001ABCDEF".into(),
            friendly_name: "Salon/Lamp".into(),
            model: Some("TS0601".into()),
            vendor: Some("Tuya".into()),
            description: None,
            supported: true,
            interview_state: "SUCCESSFUL".into(),
            power_source: None,
            entity_ids: vec![],
            availability: Availability::Online,
            battery: None,
            linkquality: None,
            last_seen: None,
            update: None,
        }
    }

    #[test]
    fn filter_matches_name_model_vendor_and_ieee_ignoring_case() {
        let d = device();
        assert!(matches(&d, &[], ""));
        assert!(matches(&d, &[], "  "));
        assert!(matches(&d, &[], "salon"));
        assert!(matches(&d, &[], "ts06"));
        assert!(matches(&d, &[], "TUYA"));
        assert!(matches(&d, &[], "abcdef"));
        assert!(!matches(&d, &[], "ikea"));
    }

    #[test]
    fn filter_tolerates_missing_model_and_vendor() {
        let d = DeviceView {
            model: None,
            vendor: None,
            ..device()
        };
        assert!(!matches(&d, &[], "tuya"));
        assert!(matches(&d, &[], "lamp"));
    }

    #[test]
    fn filter_matches_the_device_rooms() {
        let d = device();
        let rooms = vec!["Bedroom".to_owned()];
        assert!(matches(&d, &rooms, "bed"));
        assert!(!matches(&d, &[], "bed"));
    }

    #[test]
    fn the_cap_shows_a_page_then_all_that_is_left() {
        assert_eq!(visible_count(DEVICE_PAGE, 10), 10);
        assert_eq!(visible_count(DEVICE_PAGE, 300), DEVICE_PAGE);
        assert_eq!(visible_count(2 * DEVICE_PAGE, 130), 2 * DEVICE_PAGE);
        assert_eq!(visible_count(3 * DEVICE_PAGE, 130), 130);
    }

    #[test]
    fn show_more_adds_a_page_or_the_remainder_and_vanishes_at_the_end() {
        assert_eq!(next_step(DEVICE_PAGE, 300), DEVICE_PAGE);
        assert_eq!(next_step(DEVICE_PAGE, DEVICE_PAGE + 5), 5);
        assert_eq!(next_step(DEVICE_PAGE, DEVICE_PAGE), 0);
        assert_eq!(next_step(DEVICE_PAGE, 3), 0);
    }

    #[test]
    fn the_cap_belongs_to_the_query_it_was_raised_for() {
        let paging = Paging::default().more("lamp").more("lamp");
        assert_eq!(paging.limit_for("lamp"), 3 * DEVICE_PAGE);
        // A new query reads the first page at once, before anything resets the stored cap.
        assert_eq!(paging.limit_for("lam"), DEVICE_PAGE);
        assert_eq!(paging.limit_for(""), DEVICE_PAGE);
        assert_eq!(Paging::default().limit_for(""), DEVICE_PAGE);
    }

    #[test]
    fn show_more_after_a_new_query_adds_a_page_to_the_first_page() {
        let paging = Paging::default().more("").more("");
        assert_eq!(paging.limit_for(""), 3 * DEVICE_PAGE);
        let paging = paging.more("lamp");
        assert_eq!(paging.limit_for("lamp"), 2 * DEVICE_PAGE);
        // Going back to the earlier query starts over too: the old cap is gone.
        assert_eq!(paging.limit_for(""), DEVICE_PAGE);
    }

    #[test]
    fn typing_a_query_then_going_back_starts_from_the_first_page() {
        // "Show more" twice on the unfiltered list, type "x", then clear the box.
        let paging = Paging::default().more("").more("");
        assert_eq!(paging.limit_for(""), 3 * DEVICE_PAGE);
        let paging = Paging::first_page("x");
        assert_eq!(paging.limit_for("x"), DEVICE_PAGE);
        let paging = Paging::first_page("");
        assert_eq!(paging.limit_for(""), DEVICE_PAGE);
        // "Show more" after going back adds a single page to the first one.
        assert_eq!(paging.more("").limit_for(""), 2 * DEVICE_PAGE);
    }

    #[test]
    fn room_line_joins_rooms_or_says_no_room() {
        assert_eq!(room_line(Lang::En, &[]), "No room");
        assert_eq!(room_line(Lang::Fr, &[]), "Sans pièce");
        assert_eq!(
            room_line(Lang::En, &["Bedroom".to_owned(), "Office".to_owned()]),
            "Bedroom, Office"
        );
    }
}
