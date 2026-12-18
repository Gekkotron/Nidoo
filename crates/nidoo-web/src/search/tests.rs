use std::collections::BTreeMap;

use super::{SEARCH_CAP, search_results};
use nidoo_api::{AreaView, EntityView, GroupMemberView, GroupView};
use nidoo_core::model::{
    Capabilities, EntityCategory, EntityState, Kind, UNASSIGNED_AREA, UiOverride,
};

fn entity(id: &str, name: &str, kind: Kind, area: &str) -> EntityView {
    EntityView {
        id: id.into(),
        device_id: None,
        name: name.into(),
        device_name: None,
        label: None,
        kind,
        component: kind.component().to_string(),
        protocol_kind: kind,
        device_class: None,
        unit: None,
        icon: None,
        category: EntityCategory::Primary,
        enabled_by_default: true,
        area: area.into(),
        part_of: None,
        capabilities: Capabilities::default(),
        ui: UiOverride::default(),
        state: EntityState::default(),
    }
}

fn light(id: &str, name: &str, area: &str) -> EntityView {
    entity(id, name, Kind::Light, area)
}

fn area(id: &str, name: &str) -> AreaView {
    AreaView {
        id: id.into(),
        name: name.into(),
        icon: None,
        order: None,
        entity_count: 1,
        primary_count: 1,
        group_names: Default::default(),
        group_favorites: Default::default(),
    }
}

fn two_rooms() -> Vec<AreaView> {
    vec![area("kitchen", "Kitchen"), area("garage", "Garage")]
}

fn ids(r: &super::SearchResults) -> Vec<&str> {
    r.sections
        .iter()
        .flat_map(|s| s.ids.iter().map(String::as_str))
        .collect()
}

#[test]
fn stop_words_only_is_none() {
    let all = [light("a", "Lamp", "kitchen")];
    assert!(search_results("le", all.iter(), &two_rooms(), &[], &BTreeMap::new()).is_none());
    assert!(search_results("the", all.iter(), &two_rooms(), &[], &BTreeMap::new()).is_none());
}

#[test]
fn matches_name_room_and_french_kind() {
    let all = [light("a", "Lamp", "kitchen"), light("b", "Lamp", "garage")];
    let r = search_results(
        "kitchen lampe",
        all.iter(),
        &two_rooms(),
        &[],
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(ids(&r), ["a"]);
}

#[test]
fn energy_and_security_entities_are_included() {
    let mut grid = entity("grid", "Grid power", Kind::Sensor, "kitchen");
    grid.device_class = Some("power".into());
    grid.ui.energy_role = Some("grid".into());
    let mut door = entity("door", "Door", Kind::BinarySensor, "kitchen");
    door.device_class = Some("door".into());
    let all = [grid, door];
    let r = search_results("kitchen", all.iter(), &two_rooms(), &[], &BTreeMap::new()).unwrap();
    assert_eq!(r.total, 2);
    assert!(ids(&r).contains(&"grid") && ids(&r).contains(&"door"));
}

#[test]
fn hidden_and_non_primary_are_out() {
    let mut hidden = light("h", "Lamp hidden", "kitchen");
    hidden.ui.hidden = true;
    let mut diag = light("d", "Lamp diag", "kitchen");
    diag.category = EntityCategory::Diagnostic;
    let mut generic = entity("g", "Lamp generic", Kind::Generic, "kitchen");
    generic.component = "update".into();
    let all = [hidden, diag, generic, light("ok", "Lamp ok", "kitchen")];
    let r = search_results("lamp", all.iter(), &two_rooms(), &[], &BTreeMap::new()).unwrap();
    assert_eq!(ids(&r), ["ok"]);
}

#[test]
fn hide_members_group_shows_group_only() {
    let mut member = light("a", "Lamp A", "kitchen");
    member.ui.favorite = true;
    let group_entity = light("group_x", "Lamp group", "kitchen");
    let group = GroupView {
        id: "x".into(),
        name: "Lamp group".into(),
        kind: Kind::Light,
        members: vec![GroupMemberView {
            id: "a".into(),
            name: "Lamp A".into(),
            present: true,
            mismatch: false,
        }],
        hide_members: true,
        entity: group_entity.clone(),
        used_by_flows: Vec::new(),
    };
    let groups = BTreeMap::from([("x".to_string(), group)]);
    let all = [member, group_entity];
    let r = search_results("lamp", all.iter(), &two_rooms(), &[], &groups).unwrap();
    assert_eq!(ids(&r), ["group_x"]);
}

#[test]
fn paired_humidity_folded_only_when_both_match() {
    let mut temp = entity("t", "Probe temperature", Kind::Sensor, "kitchen");
    temp.device_class = Some("temperature".into());
    temp.device_id = Some("d1".into());
    let mut hum = entity("h", "Probe humidity", Kind::Sensor, "kitchen");
    hum.device_class = Some("humidity".into());
    hum.device_id = Some("d1".into());
    let all = [temp, hum];
    let both = search_results("kitchen", all.iter(), &two_rooms(), &[], &BTreeMap::new()).unwrap();
    assert_eq!(ids(&both), ["t"]);
    let humidity =
        search_results("humidite", all.iter(), &two_rooms(), &[], &BTreeMap::new()).unwrap();
    assert_eq!(ids(&humidity), ["h"]);
}

#[test]
fn sections_in_sidebar_order_unknown_area_last() {
    let areas = vec![area("b", "Room B"), area("a", "Room A")];
    let all = [
        light("la", "Lamp", "a"),
        light("lgone", "Lamp", "gone"),
        light("lb", "Lamp", "b"),
        light("lu", "Lamp", UNASSIGNED_AREA),
    ];
    let r = search_results("lamp", all.iter(), &areas, &[], &BTreeMap::new()).unwrap();
    let order: Vec<&str> = r.sections.iter().map(|s| s.area.as_str()).collect();
    assert_eq!(order, ["b", "a", UNASSIGNED_AREA]);
    let last = &r.sections[2].ids;
    assert!(last.contains(&"lgone".to_string()) && last.contains(&"lu".to_string()));
}

#[test]
fn cap_cuts_flattened_list() {
    let mut all = Vec::new();
    for i in 0..40 {
        all.push(light(&format!("k{i}"), &format!("Lamp {i:02}"), "kitchen"));
    }
    for i in 0..30 {
        all.push(light(&format!("g{i}"), &format!("Lamp {i:02}"), "garage"));
    }
    let r = search_results("lamp", all.iter(), &two_rooms(), &[], &BTreeMap::new()).unwrap();
    assert_eq!(r.total, 70);
    assert_eq!(r.shown, SEARCH_CAP);
    assert_eq!(ids(&r).len(), SEARCH_CAP);
    assert_eq!(r.sections[0].ids.len(), 40);
    assert_eq!(r.sections[1].ids.len(), 20);
}

#[test]
fn room_hits_with_sidebar_count_never_unassigned() {
    let areas = vec![
        area("kitchen", "Kitchen"),
        area(UNASSIGNED_AREA, "Unassigned"),
    ];
    let all = [
        light("a", "Lamp", "kitchen"),
        light("b", "Lamp", "kitchen"),
        light("c", "Lamp", UNASSIGNED_AREA),
    ];
    let r = search_results("kitchen", all.iter(), &areas, &[], &BTreeMap::new()).unwrap();
    assert_eq!(r.rooms.len(), 1);
    assert_eq!((r.rooms[0].id.as_str(), r.rooms[0].count), ("kitchen", 2));
    let r = search_results("unassigned", all.iter(), &areas, &[], &BTreeMap::new()).unwrap();
    assert!(r.rooms.is_empty());
}

mod pages {
    use super::super::{PAGE_CAP, PageKind, page_hits};
    use crate::i18n::Lang;
    use nidoo_api::{AmbianceView, Dashboard, DashboardView, FlowView};
    use nidoo_core::flow::Flow;

    fn flow(id: &str, name: &str, description: Option<&str>) -> FlowView {
        FlowView {
            definition: Flow {
                id: id.into(),
                name: name.into(),
                description: description.map(Into::into),
                ..Flow::default()
            },
            invalid: None,
            active_run: None,
            runs: Vec::new(),
        }
    }

    fn ambiance(id: &str, name: &str, subtitle: Option<&str>) -> AmbianceView {
        AmbianceView {
            id: id.into(),
            ambiance: Some(nidoo_api::Ambiance {
                id: id.into(),
                name: name.into(),
                subtitle: subtitle.map(Into::into),
                icon: None,
                pinned: false,
                order: 0,
                actions: Vec::new(),
                extra: Default::default(),
            }),
            invalid: None,
        }
    }

    fn dashboard(id: &str, name: &str) -> DashboardView {
        DashboardView {
            dashboard: Dashboard {
                id: id.into(),
                name: name.into(),
                order: 0,
                widgets: Vec::new(),
                show_header: false,
            },
            synthesized: false,
        }
    }

    fn hits(
        q: &str,
        f: &[FlowView],
        a: &[AmbianceView],
        d: &[DashboardView],
    ) -> Vec<(PageKind, String)> {
        page_hits(q, Lang::En, f, a, d)
            .into_iter()
            .map(|h| (h.kind, h.href))
            .collect()
    }

    #[test]
    fn no_words_no_hits() {
        assert!(hits("", &[flow("a", "Alpha", None)], &[], &[]).is_empty());
        assert!(hits("the", &[flow("a", "Alpha", None)], &[], &[]).is_empty());
    }

    #[test]
    fn finds_each_kind_with_its_link() {
        let f = [flow("porch_light", "Porch light at dusk", None)];
        let a = [ambiance("movie", "Movie night", Some("Dim and warm"))];
        let d = [dashboard("main", "Main wall")];
        assert_eq!(
            hits("porch", &f, &a, &d),
            [(PageKind::Flow, "/flows/porch_light".to_owned())]
        );
        assert_eq!(
            hits("warm", &f, &a, &d),
            [(PageKind::Ambiance, "/ambiances/movie".to_owned())]
        );
        assert_eq!(
            hits("wall", &f, &a, &d),
            [(PageKind::Dashboard, "/dashboards/main".to_owned())]
        );
    }

    #[test]
    fn matches_description_id_and_folds_accents() {
        let f = [flow("x1", "Arrosage", Some("Éteint le jardin"))];
        assert_eq!(hits("eteint jardin", &f, &[], &[]).len(), 1);
        assert_eq!(hits("x1", &f, &[], &[]).len(), 1);
        assert!(hits("garage", &f, &[], &[]).is_empty());
    }

    #[test]
    fn every_word_must_match() {
        let f = [flow("a", "Porch light", None), flow("b", "Porch fan", None)];
        assert_eq!(hits("porch fan", &f, &[], &[]).len(), 1);
    }

    #[test]
    fn unreadable_ambiance_is_found_by_its_id() {
        let a = [AmbianceView {
            id: "broken".into(),
            ambiance: None,
            invalid: Some("bad".into()),
        }];
        assert_eq!(hits("broken", &[], &a, &[]).len(), 1);
    }

    #[test]
    fn settings_pages_are_found_by_title_in_either_language() {
        let en = page_hits("broker", Lang::En, &[], &[], &[]);
        assert!(en.iter().any(|h| h.href == "/settings/broker"));
        assert!(en.iter().all(|h| h.kind == PageKind::Settings));
        let fr = page_hits("sauvegarde", Lang::Fr, &[], &[], &[]);
        assert!(fr.iter().any(|h| h.href == "/settings/backup"));
    }

    #[test]
    fn ids_are_encoded_in_the_link() {
        let f = [flow("a b", "Spaced", None)];
        assert_eq!(hits("spaced", &f, &[], &[])[0].1, "/flows/a%20b");
    }

    #[test]
    fn each_kind_is_capped() {
        let f: Vec<FlowView> = (0..PAGE_CAP + 5)
            .map(|i| flow(&format!("f{i}"), &format!("Lamp flow {i}"), None))
            .collect();
        assert_eq!(hits("lamp", &f, &[], &[]).len(), PAGE_CAP);
    }

    #[test]
    fn order_is_dashboards_flows_ambiances_settings() {
        let f = [flow("f", "Zebra flow", None)];
        let a = [ambiance("a", "Zebra mood", None)];
        let d = [dashboard("d", "Zebra board")];
        let kinds: Vec<PageKind> = hits("zebra", &f, &a, &d).into_iter().map(|h| h.0).collect();
        assert_eq!(
            kinds,
            [PageKind::Dashboard, PageKind::Flow, PageKind::Ambiance]
        );
    }
}
