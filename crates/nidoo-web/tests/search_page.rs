#![cfg(target_arch = "wasm32")]
//! The Search page: the hint and Favorites, the live filter from the `?q=` of the address, the
//! accented query, the no-match and cap lines, and rows that follow a rename or the language while
//! the page is open.

use leptos::prelude::{Set, Update};
use nidoo_core::model::Kind;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

#[path = "support/search_harness.rs"]
mod harness;
use harness::*;
use nidoo_web::i18n::Lang;

#[wasm_bindgen_test]
async fn empty_shows_hint_and_favorites() {
    let (areas, mut entities) = kitchen_house();
    entities[1].ui.favorite = true;
    let m = mount("/search", areas, entities).await;
    assert!(text_of(&m).contains("Type a name, a room or a kind of device"));
    assert_eq!(card_count(&m), 1, "only the favorite is drawn");
    assert!(text_of(&m).contains("Garage lamp"));
}

#[wasm_bindgen_test]
async fn empty_without_favorites_shows_only_the_hint() {
    let (areas, entities) = kitchen_house();
    let m = mount("/search", areas, entities).await;
    assert!(text_of(&m).contains("Type a name, a room or a kind of device"));
    assert!(!text_of(&m).contains("Favorites"));
    assert!(!text_of(&m).contains("Nothing here"));
    assert_eq!(card_count(&m), 0);
}

#[wasm_bindgen_test]
async fn typing_filters_after_debounce() {
    let (areas, entities) = kitchen_house();
    let m = mount("/search", areas, entities).await;
    let before = window().history().unwrap().length().unwrap();
    type_in(&input(&m), "kitchen");
    // Not before the debounce: the address and the results still show the empty search.
    settle().await;
    assert_eq!(window().location().search().unwrap(), "");
    assert!(text_of(&m).contains("Type a name, a room or a kind of device"));
    debounce().await;
    settle().await;
    assert_eq!(window().location().pathname().unwrap(), "/search");
    assert_eq!(window().location().search().unwrap(), "?q=kitchen");
    assert_eq!(window().history().unwrap().length().unwrap(), before);
    assert!(text_of(&m).contains("Kitchen lamp"));
    assert!(!text_of(&m).contains("Garage lamp"));
    assert_eq!(card_count(&m), 1);
}

#[wasm_bindgen_test]
async fn url_query_restores_accented_field() {
    let (areas, mut entities) = kitchen_house();
    entities[0].name = "Lumière".into();
    // "lumière" is also the French word for a light: the other device must not be one.
    entities[1].name = "Garage plug".into();
    entities[1].kind = Kind::Switch;
    entities[1].protocol_kind = Kind::Switch;
    entities[1].component = Kind::Switch.component().to_string();
    let m = mount("/search?q=lumi%C3%A8re", areas, entities).await;
    assert_eq!(input(&m).value(), "lumière");
    assert!(text_of(&m).contains("Lumière"));
    assert_eq!(card_count(&m), 1);
}

#[wasm_bindgen_test]
async fn no_match_and_cap_lines() {
    let (areas, mut entities) = kitchen_house();
    for i in 0..68 {
        entities.push(light(
            &format!("light.n{i}"),
            &format!("Spare lamp {i}"),
            "garage",
        ));
    }
    let m = mount("/search", areas, entities).await;
    type_in(&input(&m), "zzz");
    debounce().await;
    settle().await;
    assert!(text_of(&m).contains("Nothing matches “zzz”"));
    assert_eq!(card_count(&m), 0);
    type_in(&input(&m), "lamp");
    debounce().await;
    settle().await;
    assert!(
        text_of(&m).contains("Showing 60 of 70 — type more to narrow it down"),
        "{}",
        text_of(&m)
    );
    assert_eq!(card_count(&m), 60);
}

#[wasm_bindgen_test]
async fn finds_flows_and_settings_pages_beside_devices() {
    let (areas, entities) = kitchen_house();
    let m = mount_with("/search?q=kitchen", areas, entities, |house| {
        house.flows.set(vec![nidoo_api::FlowView {
            definition: nidoo_core::flow::Flow {
                id: "kitchen_fan".into(),
                name: "Kitchen fan at night".into(),
                ..Default::default()
            },
            invalid: None,
            active_run: None,
            runs: Vec::new(),
        }]);
    })
    .await;
    assert!(text_of(&m).contains("Kitchen lamp"));
    assert!(text_of(&m).contains("Pages"));
    let link = m
        .host
        .query_selector("a.search__page[href='/flows/kitchen_fan']")
        .unwrap()
        .expect("the flow's link");
    assert!(
        link.text_content()
            .unwrap()
            .contains("Kitchen fan at night")
    );

    type_in(&input(&m), "broker");
    debounce().await;
    settle().await;
    assert!(
        m.host
            .query_selector("a.search__page[href='/settings/broker']")
            .unwrap()
            .is_some()
    );
    assert!(!text_of(&m).contains("Nothing matches"));
    assert_eq!(card_count(&m), 0);
}

fn flow(id: &str, name: &str, description: Option<&str>) -> nidoo_api::FlowView {
    nidoo_api::FlowView {
        definition: nidoo_core::flow::Flow {
            id: id.into(),
            name: name.into(),
            description: description.map(Into::into),
            ..Default::default()
        },
        invalid: None,
        active_run: None,
        runs: Vec::new(),
    }
}

fn page_row(m: &Mounted, href: &str) -> String {
    m.host
        .query_selector(&format!("a.search__page[href='{href}']"))
        .unwrap()
        .unwrap_or_else(|| panic!("the row of {href}"))
        .text_content()
        .unwrap_or_default()
}

#[wasm_bindgen_test]
async fn page_row_follows_a_renamed_flow() {
    let (areas, entities) = kitchen_house();
    let (m, house, _) = mount_live("/search?q=kitchen", areas, entities, |house| {
        house.flows.set(vec![flow(
            "kitchen_fan",
            "Kitchen fan at night",
            Some("Runs the hood"),
        )]);
    })
    .await;
    let row = page_row(&m, "/flows/kitchen_fan");
    assert!(row.contains("Kitchen fan at night"), "{row}");
    assert!(row.contains("Runs the hood"), "{row}");

    // A FlowsChanged push renames it and rewrites its description: same link, new words.
    house.flows.set(vec![flow(
        "kitchen_fan",
        "Kitchen extractor",
        Some("Clears the steam"),
    )]);
    settle().await;
    let row = page_row(&m, "/flows/kitchen_fan");
    assert!(row.contains("Kitchen extractor"), "{row}");
    assert!(row.contains("Clears the steam"), "{row}");
    assert!(!row.contains("Kitchen fan at night"), "{row}");
    assert!(!row.contains("Runs the hood"), "{row}");
}

#[wasm_bindgen_test]
async fn settings_row_follows_the_language() {
    let (areas, entities) = kitchen_house();
    let (m, _, lang) = mount_live("/search?q=broker", areas, entities, |_| {}).await;
    let hit = |l: Lang| {
        nidoo_web::search::page_hits("broker", l, &[], &[], &[])
            .into_iter()
            .find(|h| h.href == "/settings/broker")
            .expect("the broker page matches in both languages")
    };
    let (en, fr) = (hit(Lang::En), hit(Lang::Fr));
    assert_ne!(
        en.hint, fr.hint,
        "the hint must differ to tell the languages apart"
    );
    let row = page_row(&m, "/settings/broker");
    assert!(row.contains(en.hint.as_deref().unwrap()), "{row}");

    lang.set(Lang::Fr);
    settle().await;
    let row = page_row(&m, "/settings/broker");
    assert!(row.contains(&fr.title), "{row}");
    assert!(row.contains(fr.hint.as_deref().unwrap()), "{row}");
    assert!(!row.contains(en.hint.as_deref().unwrap()), "{row}");
}

#[wasm_bindgen_test]
async fn room_tile_follows_its_count() {
    let (areas, entities) = kitchen_house();
    let (m, house, _) = mount_live("/search?q=kitchen", areas, entities, |_| {}).await;
    let tile = || {
        m.host
            .query_selector("a.search__room[href='/rooms/kitchen'] .search__room-count")
            .unwrap()
            .expect("the kitchen tile")
            .text_content()
            .unwrap_or_default()
    };
    assert_eq!(tile(), "1");

    // A device joins the kitchen: the tile's count follows.
    let spot = light("light.k2", "Spot", "kitchen");
    house.entities.update(|m| {
        m.insert(spot.id.clone(), spot);
    });
    settle().await;
    assert_eq!(tile(), "2");
}
