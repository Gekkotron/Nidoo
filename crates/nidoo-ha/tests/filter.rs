use nidoo_ha::filter::{DOMAINS, Filter, glob};
use nidoo_ha::registry::{EntityRow, Registries};
use serde_json::json;

fn row(value: serde_json::Value) -> EntityRow {
    serde_json::from_value(value).unwrap()
}

#[test]
fn glob_matches_star_and_question_mark() {
    assert!(glob("light.*", "light.k"));
    assert!(glob("*", "anything.at_all"));
    assert!(glob("*.garage_?", "cover.garage_1"));
    assert!(!glob("*.garage_?", "cover.garage_12"));
    assert!(glob("sensor.*_temperature", "sensor.kitchen_temperature"));
    assert!(!glob("sensor.*_temperature", "sensor.kitchen_humidity"));
    assert!(glob("light.k", "light.k"));
    assert!(!glob("light.k", "light.kk"));
    assert!(glob("*a*b*", "xxaxxbxx"));
}

#[test]
fn the_bridged_domains() {
    assert_eq!(DOMAINS.len(), 13);
    for d in [
        "light",
        "switch",
        "input_boolean",
        "cover",
        "climate",
        "sensor",
        "binary_sensor",
        "lock",
        "fan",
        "media_player",
        "scene",
        "button",
        "vacuum",
    ] {
        assert!(DOMAINS.contains(&d), "{d}");
    }
}

#[test]
fn filter_skips_disabled_hidden_mqtt_and_other_domains() {
    let f = Filter::default();
    let plain = row(json!({"entity_id": "light.k", "platform": "hue"}));
    assert!(f.bridged("light.k", Some(&plain)));
    // A YAML entity has no registry row.
    assert!(f.bridged("light.k", None));
    let disabled = row(json!({"entity_id": "light.k", "platform": "hue", "disabled_by": "user"}));
    assert!(!f.bridged("light.k", Some(&disabled)));
    let hidden =
        row(json!({"entity_id": "light.k", "platform": "hue", "hidden_by": "integration"}));
    assert!(!f.bridged("light.k", Some(&hidden)));
    let mqtt = row(json!({"entity_id": "light.k", "platform": "mqtt"}));
    assert!(!f.bridged("light.k", Some(&mqtt)));
    assert!(f.bridged("vacuum.robot", None));
    assert!(!f.bridged("water_heater.tank", None));
    assert!(!f.bridged("automation.morning", None));
}

#[test]
fn include_then_exclude() {
    let f = Filter {
        include: vec!["light.*".into(), "switch.*".into()],
        exclude: vec!["*.garage_*".into()],
    };
    assert!(f.bridged("light.kitchen", None));
    assert!(f.bridged("switch.plug", None));
    assert!(!f.bridged("light.garage_ceiling", None));
    assert!(!f.bridged("sensor.temperature", None));
    let only_exclude = Filter {
        include: vec![],
        exclude: vec!["sensor.*".into()],
    };
    assert!(only_exclude.bridged("light.kitchen", None));
    assert!(!only_exclude.bridged("sensor.temperature", None));
}

#[test]
fn registries_read_the_list_results() {
    let reg = Registries::from_lists(
        &json!([{"entity_id": "light.k", "device_id": "d1", "area_id": null, "platform": "hue",
                 "name": null, "original_name": "Ceiling", "unknown_field": 1}]),
        &json!([{"id": "d1", "name": "Kitchen lamp", "name_by_user": null, "area_id": "kitchen",
                 "manufacturer": "Signify", "model": "LCT015", "sw_version": "1.2"}]),
        &json!([{"area_id": "kitchen", "name": "Kitchen"}]),
    );
    let e = &reg.entities["light.k"];
    assert_eq!(e.device_id.as_deref(), Some("d1"));
    assert_eq!(e.original_name.as_deref(), Some("Ceiling"));
    assert_eq!(reg.devices["d1"].manufacturer.as_deref(), Some("Signify"));
    assert_eq!(reg.areas["kitchen"].name, "Kitchen");
    // A list that is not an array is empty, and a bad row is skipped.
    let empty = Registries::from_lists(&json!(null), &json!([{"bad": true}]), &json!({}));
    assert!(empty.entities.is_empty() && empty.devices.is_empty() && empty.areas.is_empty());
}
