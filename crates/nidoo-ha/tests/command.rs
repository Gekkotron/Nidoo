use nidoo_ha::command::{ServiceCall, command, is_command_topic};
use serde_json::{Value, json};

/// The entity ids the bridge knows, by object id.
fn lookup(object_id: &str) -> Option<String> {
    let known = [
        "light.k",
        "switch.plug",
        "input_boolean.guest",
        "cover.shutter",
        "climate.living",
        "lock.front",
        "fan.ceiling",
        "media_player.sonos",
        "scene.movie",
        "button.restart",
        "vacuum.robot",
        "sensor.t",
    ];
    known
        .iter()
        .find(|id| nidoo_ha::translate::object_id(id) == object_id)
        .map(|id| (*id).to_owned())
}

fn call(topic_tail: &str, payload: &str) -> Option<ServiceCall> {
    command("nidoo", &format!("nidoo/ha/{topic_tail}"), payload, lookup)
}

fn expect(topic_tail: &str, payload: &str, domain: &str, service: &str, data: Value) {
    let got = call(topic_tail, payload).unwrap_or_else(|| panic!("{topic_tail} {payload}"));
    assert_eq!(got.domain, domain, "{topic_tail} {payload}");
    assert_eq!(got.service, service, "{topic_tail} {payload}");
    assert_eq!(Value::Object(got.data), data, "{topic_tail} {payload}");
}

#[test]
fn command_topics_are_recognised() {
    assert!(is_command_topic("nidoo", "nidoo/ha/ha_light_k/set"));
    assert!(is_command_topic(
        "nidoo",
        "nidoo/ha/ha_cover_x/position/set"
    ));
    assert!(!is_command_topic("nidoo", "nidoo/ha/ha_light_k/state"));
    assert!(!is_command_topic("nidoo", "nidoo/ha/bridge/availability"));
    assert!(!is_command_topic(
        "nidoo",
        "nidoo/light/ha/ha_light_k/config"
    ));
    assert!(!is_command_topic("nidoo", "other/ha/ha_light_k/set"));
    assert!(!is_command_topic("nidoo", "nidoo/ha/ha_x/a/b/set"));
}

#[test]
fn light_json_on_with_brightness_and_hs() {
    let entity = call(
        "ha_light_k/set",
        r#"{"state":"ON","brightness":120,"color":{"h":30,"s":80}}"#,
    )
    .unwrap();
    assert_eq!(entity.entity_id, "light.k");
    expect(
        "ha_light_k/set",
        r#"{"state":"ON","brightness":120,"color":{"h":30,"s":80}}"#,
        "light",
        "turn_on",
        json!({"brightness": 120, "hs_color": [30.0, 80.0]}),
    );
    expect(
        "ha_light_k/set",
        r#"{"state":"ON","effect":"candle","color_temp":370}"#,
        "light",
        "turn_on",
        json!({"effect": "candle", "color_temp_kelvin": 2702}),
    );
    expect(
        "ha_light_k/set",
        r#"{"state":"ON"}"#,
        "light",
        "turn_on",
        json!({}),
    );
}

#[test]
fn light_off() {
    expect(
        "ha_light_k/set",
        r#"{"state":"OFF"}"#,
        "light",
        "turn_off",
        json!({}),
    );
    expect("ha_light_k/set", "OFF", "light", "turn_off", json!({}));
}

#[test]
fn switch_and_input_boolean() {
    expect("ha_switch_plug/set", "ON", "switch", "turn_on", json!({}));
    expect("ha_switch_plug/set", "OFF", "switch", "turn_off", json!({}));
    expect(
        "ha_input_boolean_guest/set",
        "ON",
        "input_boolean",
        "turn_on",
        json!({}),
    );
}

#[test]
fn cover_open_close_stop_position() {
    expect(
        "ha_cover_shutter/set",
        "OPEN",
        "cover",
        "open_cover",
        json!({}),
    );
    expect(
        "ha_cover_shutter/set",
        "CLOSE",
        "cover",
        "close_cover",
        json!({}),
    );
    expect(
        "ha_cover_shutter/set",
        "STOP",
        "cover",
        "stop_cover",
        json!({}),
    );
    expect(
        "ha_cover_shutter/position/set",
        "40",
        "cover",
        "set_cover_position",
        json!({"position": 40}),
    );
}

#[test]
fn climate_mode_and_temperature() {
    expect(
        "ha_climate_living/mode/set",
        "heat",
        "climate",
        "set_hvac_mode",
        json!({"hvac_mode": "heat"}),
    );
    expect(
        "ha_climate_living/temperature/set",
        "20.5",
        "climate",
        "set_temperature",
        json!({"temperature": 20.5}),
    );
    expect(
        "ha_climate_living/preset/set",
        "away",
        "climate",
        "set_preset_mode",
        json!({"preset_mode": "away"}),
    );
}

#[test]
fn lock_lock_unlock_open() {
    expect("ha_lock_front/set", "LOCK", "lock", "lock", json!({}));
    expect("ha_lock_front/set", "UNLOCK", "lock", "unlock", json!({}));
    expect("ha_lock_front/set", "OPEN", "lock", "open", json!({}));
}

#[test]
fn fan_power_percentage_preset() {
    expect("ha_fan_ceiling/set", "ON", "fan", "turn_on", json!({}));
    expect("ha_fan_ceiling/set", "OFF", "fan", "turn_off", json!({}));
    expect(
        "ha_fan_ceiling/percentage/set",
        "66",
        "fan",
        "set_percentage",
        json!({"percentage": 66}),
    );
    expect(
        "ha_fan_ceiling/preset/set",
        "sleep",
        "fan",
        "set_preset_mode",
        json!({"preset_mode": "sleep"}),
    );
}

#[test]
fn media_play_pause_next_previous() {
    for (word, service) in [
        ("play", "media_play"),
        ("pause", "media_pause"),
        ("next", "media_next_track"),
        ("previous", "media_previous_track"),
    ] {
        expect(
            "ha_media_player_sonos/set",
            &json!({"command": word}).to_string(),
            "media_player",
            service,
            json!({}),
        );
    }
}

#[test]
fn scene_on_and_button_press() {
    expect("ha_scene_movie/set", "ON", "scene", "turn_on", json!({}));
    expect(
        "ha_button_restart/set",
        "PRESS",
        "button",
        "press",
        json!({}),
    );
}

#[test]
fn garbage_is_dropped() {
    assert!(call("ha_light_k/set", "{not json").is_none());
    assert!(call("ha_light_k/set", r#"{"state":"MAYBE"}"#).is_none());
    assert!(call("ha_switch_plug/set", "TOGGLE").is_none());
    assert!(call("ha_cover_shutter/position/set", "140").is_none());
    assert!(call("ha_cover_shutter/position/set", "abc").is_none());
    assert!(call("ha_fan_ceiling/percentage/set", "-1").is_none());
    assert!(call("ha_climate_living/temperature/set", "hot").is_none());
    assert!(call("ha_climate_living/mode/set", "").is_none());
    assert!(call("ha_media_player_sonos/set", r#"{"command":"play_media"}"#).is_none());
    assert!(call("ha_unknown_thing/set", "ON").is_none());
    // A sensor takes no command.
    assert!(call("ha_sensor_t/set", "ON").is_none());
    // A field the domain does not have.
    assert!(call("ha_switch_plug/position/set", "10").is_none());
    assert!(call("ha_scene_movie/set", "OFF").is_none());
}

#[test]
fn vacuum_commands() {
    for (payload, service) in [
        ("start", "start"),
        ("pause", "pause"),
        ("stop", "stop"),
        ("return_to_base", "return_to_base"),
        ("locate", "locate"),
    ] {
        expect("ha_vacuum_robot/set", payload, "vacuum", service, json!({}));
    }
    expect(
        "ha_vacuum_robot/fan_speed/set",
        "turbo",
        "vacuum",
        "set_fan_speed",
        json!({"fan_speed": "turbo"}),
    );
    assert_eq!(call("ha_vacuum_robot/set", "clean_spot"), None);
    assert_eq!(call("ha_vacuum_robot/fan_speed/set", ""), None);
}

#[test]
fn cover_tilt_becomes_set_cover_tilt_position() {
    expect(
        "ha_cover_shutter/tilt/set",
        "35",
        "cover",
        "set_cover_tilt_position",
        json!({"tilt_position": 35}),
    );
}
