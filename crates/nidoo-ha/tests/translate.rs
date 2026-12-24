use nidoo_ha::filter::DOMAINS;
use nidoo_ha::protocol::HaState;
use nidoo_ha::registry::Registries;
use nidoo_ha::translate::{
    self, Discovery, available, bridge_availability_topic, config_topic, discovery, object_id,
    state_topic, states, states_with,
};
use serde_json::{Value, json};

fn st(entity_id: &str, state: &str, attributes: Value) -> HaState {
    HaState::from_value(&json!({"entity_id": entity_id, "state": state, "attributes": attributes}))
        .unwrap()
}

/// A registry with one device "Kitchen lamp" (area kitchen) holding `entity_id`.
fn reg_with(entity_id: &str, entity: Value) -> Registries {
    let mut row = json!({"entity_id": entity_id, "device_id": "d1", "platform": "hue"});
    for (k, v) in entity.as_object().unwrap() {
        row[k] = v.clone();
    }
    Registries::from_lists(
        &json!([row]),
        &json!([{"id": "d1", "name": "Kitchen lamp", "area_id": "kitchen",
                 "manufacturer": "Signify", "model": "LCT015", "sw_version": "1.2"}]),
        &json!([{"area_id": "kitchen", "name": "Kitchen"}, {"area_id": "hall", "name": "Hall"}]),
    )
}

fn disc(state: &HaState, reg: &Registries) -> Discovery {
    discovery("nidoo", state, reg).expect("bridged domain")
}

fn suffixes(state: &HaState) -> Vec<(String, String)> {
    states(state)
        .into_iter()
        .map(|(s, p)| (s.to_owned(), p))
        .collect()
}

fn pair(s: &str, p: &str) -> (String, String) {
    (s.to_owned(), p.to_owned())
}

#[test]
fn topics_and_object_ids() {
    assert_eq!(object_id("light.kitchen"), "ha_light_kitchen");
    assert_eq!(
        config_topic("nidoo", "light", "ha_light_kitchen"),
        "nidoo/light/ha/ha_light_kitchen/config"
    );
    assert_eq!(
        state_topic("nidoo", "ha_light_kitchen", "state"),
        "nidoo/ha/ha_light_kitchen/state"
    );
    assert_eq!(
        bridge_availability_topic("nidoo"),
        "nidoo/ha/bridge/availability"
    );
    assert_eq!(
        translate::command_topic("nidoo", "ha_cover_x", Some("position")),
        "nidoo/ha/ha_cover_x/position/set"
    );
    assert_eq!(
        translate::command_topic("nidoo", "ha_cover_x", None),
        "nidoo/ha/ha_cover_x/set"
    );
}

#[test]
fn every_config_has_ids_availability_and_device() {
    let s = st(
        "switch.plug",
        "on",
        json!({"friendly_name": "Kitchen lamp Plug"}),
    );
    let d = disc(&s, &reg_with("switch.plug", json!({})));
    assert_eq!(d.component, "switch");
    assert_eq!(d.object_id, "ha_switch_plug");
    let c = &d.config;
    assert_eq!(c["unique_id"], "ha_switch_plug");
    assert_eq!(c["object_id"], "ha_switch_plug");
    assert_eq!(
        c["availability"],
        json!([{"topic": "nidoo/ha/bridge/availability"},
               {"topic": "nidoo/ha/ha_switch_plug/availability"}])
    );
    assert_eq!(c["availability_mode"], "all");
    assert_eq!(
        c["device"],
        json!({"identifiers": ["ha_d1"], "name": "Kitchen lamp", "manufacturer": "Signify",
               "model": "LCT015", "sw_version": "1.2", "suggested_area": "Kitchen"})
    );
    assert_eq!(c["state_topic"], "nidoo/ha/ha_switch_plug/state");
    assert_eq!(c["command_topic"], "nidoo/ha/ha_switch_plug/set");
}

#[test]
fn name_strips_the_device_prefix() {
    let s = st(
        "switch.plug",
        "on",
        json!({"friendly_name": "Kitchen lamp Plug"}),
    );
    assert_eq!(
        disc(&s, &reg_with("switch.plug", json!({})))["name"],
        "Plug"
    );
    // The registry's own names win over the friendly name.
    let named = reg_with("switch.plug", json!({"original_name": "Socket"}));
    assert_eq!(disc(&s, &named)["name"], "Socket");
    let renamed = reg_with(
        "switch.plug",
        json!({"name": "Coffee", "original_name": "Socket"}),
    );
    assert_eq!(disc(&s, &renamed)["name"], "Coffee");
}

#[test]
fn label_equal_to_device_is_null() {
    let s = st("light.k", "on", json!({"friendly_name": "Kitchen lamp"}));
    assert_eq!(
        disc(&s, &reg_with("light.k", json!({})))["name"],
        Value::Null
    );
}

#[test]
fn the_device_block_has_the_devices_room() {
    // An entity moved to another room than its device's: the device block, shared by all
    // the device's entities, keeps the device's room so it never depends on parse order.
    let s = st("light.k", "on", json!({}));
    let own = reg_with("light.k", json!({"area_id": "hall"}));
    assert_eq!(disc(&s, &own)["device"]["suggested_area"], "Kitchen");
    let device = reg_with("light.k", json!({}));
    assert_eq!(disc(&s, &device)["device"]["suggested_area"], "Kitchen");
    // With no device, the entity is its own device and its room is the entity's.
    let alone = Registries::from_lists(
        &json!([{"entity_id": "light.k", "area_id": "hall"}]),
        &json!([]),
        &json!([{"area_id": "hall", "name": "Hall"}]),
    );
    assert_eq!(disc(&s, &alone)["device"]["suggested_area"], "Hall");
}

#[test]
fn no_registry_row_uses_friendly_name_then_object_part() {
    let empty = Registries::default();
    let s = st("light.porch_lamp", "on", json!({"friendly_name": "Porch"}));
    let c = disc(&s, &empty).config;
    // Its own device, named after the entity, which is the device itself.
    assert_eq!(c["name"], Value::Null);
    assert_eq!(
        c["device"],
        json!({"identifiers": ["ha_light_porch_lamp"], "name": "Porch"})
    );
    let bare = st("light.porch_lamp", "on", json!({}));
    assert_eq!(disc(&bare, &empty)["device"]["name"], "porch lamp");
}

#[test]
fn other_domains_and_bad_ids_are_not_translated() {
    let empty = Registries::default();
    assert!(discovery("nidoo", &st("water_heater.tank", "on", json!({})), &empty).is_none());
    assert!(discovery("nidoo", &st("automation.x", "on", json!({})), &empty).is_none());
}

#[test]
fn every_bridged_domain_has_a_component_and_no_other() {
    for d in DOMAINS {
        assert!(translate::component(d).is_some(), "{d}");
    }
    assert!(translate::component("water_heater").is_none());
    assert!(translate::component("automation").is_none());
}

#[test]
fn unavailable_is_not_available() {
    assert!(!available(&st("switch.p", "unavailable", json!({}))));
    assert!(available(&st("switch.p", "unknown", json!({}))));
    assert!(available(&st("switch.p", "off", json!({}))));
    // An unavailable entity publishes no state.
    assert!(states(&st("switch.p", "unavailable", json!({}))).is_empty());
    assert!(states(&st("sensor.t", "unavailable", json!({}))).is_empty());
}

#[test]
fn unknown_is_published_so_no_stale_state_stays() {
    // The hub reads `None` as unknown on these kinds.
    for id in [
        "switch.p",
        "input_boolean.p",
        "binary_sensor.p",
        "lock.p",
        "fan.p",
        "sensor.t",
    ] {
        assert_eq!(
            suffixes(&st(id, "unknown", json!({}))),
            [pair("state", "None")],
            "{id}"
        );
    }
    // A JSON light has no unknown: its retained state is cleared.
    assert_eq!(
        suffixes(&st("light.p", "unknown", json!({}))),
        [pair("state", "")]
    );
    assert!(states(&st("cover.p", "unknown", json!({}))).is_empty());
}

#[test]
fn mdi_icons_are_dropped() {
    let s = st("switch.p", "on", json!({"icon": "mdi:power"}));
    assert!(
        disc(&s, &Registries::default())
            .config
            .get("icon")
            .is_none()
    );
}

#[test]
fn entity_category_from_the_registry() {
    let s = st("sensor.rssi", "-60", json!({}));
    let reg = reg_with("sensor.rssi", json!({"entity_category": "diagnostic"}));
    assert_eq!(disc(&s, &reg)["entity_category"], "diagnostic");
}

#[test]
fn switch_and_input_boolean() {
    for id in ["switch.p", "input_boolean.p"] {
        let d = disc(&st(id, "on", json!({})), &Registries::default());
        assert_eq!(d.component, "switch");
        assert_eq!(suffixes(&st(id, "on", json!({}))), [pair("state", "ON")]);
        assert_eq!(suffixes(&st(id, "off", json!({}))), [pair("state", "OFF")]);
    }
}

#[test]
fn light_config_and_state() {
    let attrs = json!({
        "supported_color_modes": ["color_temp", "xy"],
        "min_color_temp_kelvin": 2000,
        "max_color_temp_kelvin": 6500,
        "effect_list": ["none", "candle"],
        "brightness": 120,
        "color_mode": "xy",
        "hs_color": [30.5, 80.0],
        "color_temp_kelvin": null,
        "effect": "candle"
    });
    let s = st("light.k", "on", attrs);
    let c = disc(&s, &Registries::default()).config;
    assert_eq!(c["schema"], "json");
    assert_eq!(c["brightness"], true);
    assert_eq!(c["brightness_scale"], 255);
    assert_eq!(c["supported_color_modes"], json!(["color_temp", "hs"]));
    assert_eq!(c["min_mireds"], 153);
    assert_eq!(c["max_mireds"], 500);
    assert_eq!(c["effect"], true);
    assert_eq!(c["effect_list"], json!(["none", "candle"]));
    let out = suffixes(&s);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].0, "state");
    let payload: Value = serde_json::from_str(&out[0].1).unwrap();
    assert_eq!(
        payload,
        json!({"state": "ON", "brightness": 120, "color_mode": "hs",
               "color": {"h": 30.5, "s": 80.0}, "effect": "candle"})
    );
}

#[test]
fn light_color_temp_and_off() {
    let s = st(
        "light.k",
        "on",
        json!({"supported_color_modes": ["color_temp"], "color_mode": "color_temp",
               "brightness": 255, "color_temp_kelvin": 2700}),
    );
    let payload: Value = serde_json::from_str(&suffixes(&s)[0].1).unwrap();
    assert_eq!(
        payload,
        json!({"state": "ON", "brightness": 255, "color_mode": "color_temp", "color_temp": 370})
    );
    let off = st(
        "light.k",
        "off",
        json!({"supported_color_modes": ["onoff"]}),
    );
    let c = disc(&off, &Registries::default()).config;
    assert_eq!(c["brightness"], false);
    assert!(c.get("supported_color_modes").is_none());
    let payload: Value = serde_json::from_str(&suffixes(&off)[0].1).unwrap();
    assert_eq!(payload, json!({"state": "OFF"}));
}

#[test]
fn cover_config_and_state() {
    // OPEN 1 | CLOSE 2 | SET_POSITION 4 | STOP 8
    let s = st(
        "cover.shutter",
        "open",
        json!({"supported_features": 15, "current_position": 70, "device_class": "shutter"}),
    );
    let c = disc(&s, &Registries::default()).config;
    assert_eq!(c["device_class"], "shutter");
    assert_eq!(c["position_topic"], "nidoo/ha/ha_cover_shutter/position");
    assert_eq!(
        c["set_position_topic"],
        "nidoo/ha/ha_cover_shutter/position/set"
    );
    assert!(c.get("payload_stop").is_none());
    assert_eq!(
        suffixes(&s),
        [pair("state", "open"), pair("position", "70")]
    );
    assert_eq!(
        suffixes(&st("cover.g", "closing", json!({}))),
        [pair("state", "closing")]
    );
}

#[test]
fn cover_without_set_position_has_no_set_position_topic() {
    let s = st("cover.g", "closed", json!({"supported_features": 3}));
    let c = disc(&s, &Registries::default()).config;
    assert!(c.get("set_position_topic").is_none());
    assert!(c.get("position_topic").is_none());
    // No STOP: the stop payload is null so the hub offers no stop.
    assert_eq!(c["payload_stop"], Value::Null);
}

#[test]
fn climate_config_and_state() {
    let s = st(
        "climate.living",
        "heat",
        json!({"hvac_modes": ["off", "heat", "auto"], "min_temp": 7, "max_temp": 30,
               "target_temp_step": 0.5, "temperature": 20.5, "current_temperature": 19.2,
               "hvac_action": "heating"}),
    );
    let c = disc(&s, &Registries::default()).config;
    assert_eq!(c["modes"], json!(["off", "heat", "auto"]));
    assert_eq!(c["mode_state_topic"], "nidoo/ha/ha_climate_living/mode");
    assert_eq!(
        c["mode_command_topic"],
        "nidoo/ha/ha_climate_living/mode/set"
    );
    assert_eq!(
        c["temperature_state_topic"],
        "nidoo/ha/ha_climate_living/temperature"
    );
    assert_eq!(
        c["temperature_command_topic"],
        "nidoo/ha/ha_climate_living/temperature/set"
    );
    assert_eq!(
        c["current_temperature_topic"],
        "nidoo/ha/ha_climate_living/current_temperature"
    );
    assert_eq!(c["action_topic"], "nidoo/ha/ha_climate_living/action");
    assert_eq!(c["min_temp"], 7.0);
    assert_eq!(c["max_temp"], 30.0);
    assert_eq!(c["temp_step"], 0.5);
    assert_eq!(
        suffixes(&s),
        [
            pair("mode", "heat"),
            pair("temperature", "20.5"),
            pair("current_temperature", "19.2"),
            pair("action", "heating"),
        ]
    );
}

#[test]
fn sensor_and_binary_sensor() {
    let s = st(
        "sensor.t",
        "21.4",
        json!({"unit_of_measurement": "°C", "device_class": "temperature",
               "state_class": "measurement"}),
    );
    let c = disc(&s, &Registries::default()).config;
    assert_eq!(c["unit_of_measurement"], "°C");
    assert_eq!(c["device_class"], "temperature");
    assert_eq!(c["state_class"], "measurement");
    assert!(c.get("command_topic").is_none());
    assert_eq!(suffixes(&s), [pair("state", "21.4")]);
    let b = st("binary_sensor.door", "on", json!({"device_class": "door"}));
    assert_eq!(disc(&b, &Registries::default())["device_class"], "door");
    assert_eq!(suffixes(&b), [pair("state", "ON")]);
}

#[test]
fn lock_config_and_state() {
    let s = st("lock.front", "locked", json!({"supported_features": 1}));
    let c = disc(&s, &Registries::default()).config;
    assert_eq!(c["payload_open"], "OPEN");
    assert_eq!(suffixes(&s), [pair("state", "LOCKED")]);
    assert_eq!(
        suffixes(&st("lock.front", "jammed", json!({}))),
        [pair("state", "JAMMED")]
    );
    let plain = disc(
        &st("lock.back", "unlocked", json!({})),
        &Registries::default(),
    );
    assert!(plain.config.get("payload_open").is_none());
}

#[test]
fn fan_config_and_state() {
    // SET_SPEED 1 | PRESET_MODE 8
    let s = st(
        "fan.ceiling",
        "on",
        json!({"supported_features": 9, "percentage": 66, "preset_mode": "sleep",
               "preset_modes": ["sleep", "auto"]}),
    );
    let c = disc(&s, &Registries::default()).config;
    assert_eq!(
        c["percentage_state_topic"],
        "nidoo/ha/ha_fan_ceiling/percentage"
    );
    assert_eq!(
        c["percentage_command_topic"],
        "nidoo/ha/ha_fan_ceiling/percentage/set"
    );
    assert_eq!(
        c["preset_mode_state_topic"],
        "nidoo/ha/ha_fan_ceiling/preset"
    );
    assert_eq!(
        c["preset_mode_command_topic"],
        "nidoo/ha/ha_fan_ceiling/preset/set"
    );
    assert_eq!(c["preset_modes"], json!(["sleep", "auto"]));
    assert_eq!(
        suffixes(&s),
        [
            pair("state", "ON"),
            pair("percentage", "66"),
            pair("preset", "sleep")
        ]
    );
    let plain = disc(&st("fan.desk", "off", json!({})), &Registries::default());
    assert!(plain.config.get("percentage_command_topic").is_none());
    assert!(plain.config.get("preset_modes").is_none());
}

#[test]
fn media_player_config_and_state() {
    // PAUSE 1 | PREVIOUS 16 | NEXT 32 | PLAY 16384
    let s = st(
        "media_player.sonos",
        "playing",
        json!({"supported_features": 16433, "media_title": "Song", "media_artist": "Band",
               "media_album_name": "Album", "media_duration": 200, "media_position": 12.5,
               "media_position_updated_at": "2026-12-06T10:00:00+00:00",
               "source": "Radio", "source_list": ["Radio", "TV"],
               "entity_picture": "/api/media_player_proxy/media_player.sonos?token=abc"}),
    );
    let c = disc(&s, &Registries::default()).config;
    assert_eq!(
        c["supported_features"],
        json!(["play", "pause", "next", "previous"])
    );
    let payload: Value = serde_json::from_str(&suffixes(&s)[0].1).unwrap();
    assert_eq!(
        payload,
        json!({"state": "playing", "title": "Song", "artist": "Band", "album": "Album",
               "duration_s": 200.0, "position_s": 12.5,
               "position_at": "2026-12-06T10:00:00+00:00", "source": "Radio",
               "source_list": [{"id": "Radio", "name": "Radio"}, {"id": "TV", "name": "TV"}]})
    );
}

#[test]
fn media_relative_picture_is_dropped_and_absolute_kept() {
    let s = st(
        "media_player.sonos",
        "paused",
        json!({"entity_picture": "https://img.example/a.jpg"}),
    );
    let payload: Value = serde_json::from_str(&suffixes(&s)[0].1).unwrap();
    assert_eq!(payload["image_url"], "https://img.example/a.jpg");
    assert_eq!(payload["state"], "paused");
}

#[test]
fn media_other_states_are_idle() {
    for word in ["off", "standby", "on", "idle"] {
        let s = st(
            "media_player.tv",
            word,
            json!({"source": "HDMI", "media_title": "x"}),
        );
        let payload: Value = serde_json::from_str(&suffixes(&s)[0].1).unwrap();
        assert_eq!(
            payload,
            json!({"state": "idle", "source": "HDMI"}),
            "{word}"
        );
    }
    let buffering = st("media_player.tv", "buffering", json!({}));
    let payload: Value = serde_json::from_str(&suffixes(&buffering)[0].1).unwrap();
    assert_eq!(payload["state"], "playing");
}

#[test]
fn scene_and_button() {
    let scene = disc(
        &st("scene.movie", "2026-12-06T10:00:00+00:00", json!({})),
        &Registries::default(),
    );
    assert_eq!(scene.component, "scene");
    assert_eq!(scene.config["command_topic"], "nidoo/ha/ha_scene_movie/set");
    assert_eq!(scene.config["payload_on"], "ON");
    assert!(scene.config.get("state_topic").is_none());
    assert!(states(&st("scene.movie", "2026-12-06T10:00:00+00:00", json!({}))).is_empty());
    let button = disc(
        &st("button.restart", "unknown", json!({})),
        &Registries::default(),
    );
    assert_eq!(button.component, "button");
    assert_eq!(button.config["payload_press"], "PRESS");
    assert!(
        states(&st(
            "button.restart",
            "2026-12-06T10:00:00+00:00",
            json!({})
        ))
        .is_empty()
    );
}

#[test]
fn the_device_prefix_is_only_stripped_at_a_word_boundary() {
    let s = st(
        "light.shade",
        "on",
        json!({"friendly_name": "Kitchen lampshade"}),
    );
    assert_eq!(
        disc(&s, &reg_with("light.shade", json!({})))["name"],
        "Kitchen lampshade"
    );
}

#[test]
fn climate_presets_are_published_when_supported() {
    let s = st(
        "climate.living",
        "heat",
        json!({"supported_features": 17, "preset_mode": "away",
               "preset_modes": ["away", "eco"]}),
    );
    let c = disc(&s, &Registries::default()).config;
    assert_eq!(
        c["preset_mode_state_topic"],
        "nidoo/ha/ha_climate_living/preset"
    );
    assert_eq!(
        c["preset_mode_command_topic"],
        "nidoo/ha/ha_climate_living/preset/set"
    );
    assert_eq!(c["preset_modes"], json!(["away", "eco"]));
    // Home Assistant's own list is the whole choice: `none` is not implied.
    assert_eq!(c["preset_modes_complete"], json!(true));
    assert!(suffixes(&s).contains(&pair("preset", "away")));

    for attributes in [
        json!({"supported_features": 1, "preset_modes": ["eco"]}),
        json!({"supported_features": 17, "preset_modes": []}),
    ] {
        let plain = st("climate.living", "heat", attributes);
        assert!(
            disc(&plain, &Registries::default())
                .config
                .get("preset_modes")
                .is_none()
        );
    }
}

/// A climate whose preset goes back to null clears the retained preset: the hub reads `None` as
/// no preset, where publishing nothing would leave the old one shown.
#[test]
fn a_climate_without_an_active_preset_publishes_none() {
    for attributes in [
        json!({"supported_features": 17, "preset_modes": ["away", "eco"], "preset_mode": null}),
        json!({"supported_features": 17, "preset_modes": ["away", "eco"]}),
    ] {
        let s = st("climate.living", "heat", attributes);
        assert!(suffixes(&s).contains(&pair("preset", "None")));
    }

    // No preset topic was announced: nothing to clear.
    for attributes in [
        json!({"supported_features": 1, "preset_modes": ["eco"], "preset_mode": null}),
        json!({"supported_features": 17, "preset_modes": [], "preset_mode": null}),
        json!({"supported_features": 17, "preset_mode": null}),
    ] {
        let plain = st("climate.living", "heat", attributes);
        assert!(suffixes(&plain).iter().all(|(s, _)| s != "preset"));
    }
}

/// The preset topic follows what discovery announced, from the capabilities the climate has
/// shown: a climate that drops preset support while off still clears its retained preset, and
/// only the preset check reads them (a stale `hvac_action` is not published).
#[test]
fn a_climate_preset_follows_the_shown_capabilities() {
    let now = st("climate.living", "off", json!({"supported_features": 1}));
    let shown = st(
        "climate.living",
        "off",
        json!({"supported_features": 17, "preset_modes": ["away", "eco"], "hvac_action": "heating"}),
    );
    let out: Vec<(&str, String)> = states_with(&now, &shown);
    assert!(out.contains(&("preset", "None".to_owned())));
    assert!(out.iter().all(|(s, _)| *s != "action"));
    assert!(states(&now).iter().all(|(s, _)| *s != "preset"));
}

/// Every control: START, PAUSE, STOP, RETURN_HOME, LOCATE, FAN_SPEED (and STATE, BATTERY).
const VACUUM_ALL: u64 = 8192 | 4 | 8 | 16 | 512 | 32 | 4096 | 64;

#[test]
fn vacuum_with_battery_and_fan_speed() {
    let s = st(
        "vacuum.robot",
        "cleaning",
        json!({"supported_features": VACUUM_ALL, "battery_level": 73,
               "fan_speed": "turbo", "fan_speed_list": ["quiet", "turbo"]}),
    );
    let d = disc(&s, &Registries::default());
    assert_eq!(d.component, "vacuum");
    let o = "nidoo/ha/ha_vacuum_robot";
    assert_eq!(d["state_topic"], format!("{o}/state"));
    assert_eq!(d["command_topic"], format!("{o}/set"));
    assert_eq!(
        d["supported_features"],
        json!([
            "start",
            "pause",
            "stop",
            "return_home",
            "locate",
            "fan_speed"
        ])
    );
    assert_eq!(d["set_fan_speed_topic"], format!("{o}/fan_speed/set"));
    assert_eq!(d["fan_speed_list"], json!(["quiet", "turbo"]));
    let [(suffix, payload)] = <[_; 1]>::try_from(states(&s)).unwrap();
    assert_eq!(suffix, "state");
    assert_eq!(
        serde_json::from_str::<Value>(&payload).unwrap(),
        json!({"state": "cleaning", "battery_level": 73, "fan_speed": "turbo"})
    );
}

#[test]
fn vacuum_without_battery_or_fan_speed() {
    let s = st(
        "vacuum.robot",
        "docked",
        json!({"supported_features": 8192 | 16}),
    );
    let d = disc(&s, &Registries::default());
    assert_eq!(d["supported_features"], json!(["start", "return_home"]));
    assert_eq!(d["set_fan_speed_topic"], Value::Null);
    assert_eq!(d["fan_speed_list"], Value::Null);
    assert_eq!(suffixes(&s), [pair("state", r#"{"state":"docked"}"#)]);
}

#[test]
fn vacuum_without_features_has_no_control() {
    // A list, even empty: with none at all the hub would assume HA's MQTT defaults.
    let s = st("vacuum.robot", "idle", json!({"fan_speed_list": ["quiet"]}));
    let d = disc(&s, &Registries::default());
    assert_eq!(d["supported_features"], json!([]));
    assert_eq!(d["set_fan_speed_topic"], Value::Null);
    assert_eq!(d["fan_speed_list"], Value::Null);
}

#[test]
fn vacuum_fan_speed_needs_a_list() {
    for attributes in [
        json!({"supported_features": 32}),
        json!({"supported_features": 32, "fan_speed_list": []}),
    ] {
        let s = st("vacuum.robot", "idle", attributes);
        let d = disc(&s, &Registries::default());
        assert_eq!(d["supported_features"], json!([]));
        assert_eq!(d["set_fan_speed_topic"], Value::Null);
    }
}

#[test]
fn vacuum_states() {
    for word in ["cleaning", "docked", "paused", "idle", "returning", "error"] {
        assert_eq!(
            suffixes(&st("vacuum.robot", word, json!({}))),
            [pair("state", &format!(r#"{{"state":"{word}"}}"#))]
        );
    }
    // Unknown, or a word Nidoo does not have, clears the activity.
    for word in ["unknown", "mopping"] {
        assert_eq!(
            suffixes(&st("vacuum.robot", word, json!({}))),
            [pair("state", r#"{"state":null}"#)]
        );
    }
    assert!(states(&st("vacuum.robot", "unavailable", json!({}))).is_empty());
}

#[test]
fn a_tilting_cover_gets_tilt_topics_and_reports_its_tilt() {
    // SET_POSITION (4) | STOP (8) | SET_TILT_POSITION (128).
    let s = st(
        "cover.venetian",
        "open",
        json!({"supported_features": 143, "current_position": 100, "current_tilt_position": 35}),
    );
    let config = disc(&s, &Registries::default()).config;
    assert_eq!(
        config["tilt_status_topic"],
        "nidoo/ha/ha_cover_venetian/tilt"
    );
    assert_eq!(
        config["tilt_command_topic"],
        "nidoo/ha/ha_cover_venetian/tilt/set"
    );
    assert!(suffixes(&s).contains(&pair("tilt", "35")));

    // Without SET_TILT_POSITION there is no tilt control.
    let plain = st("cover.shutter", "open", json!({"supported_features": 15}));
    let config = disc(&plain, &Registries::default()).config;
    assert!(config.get("tilt_command_topic").is_none());
    assert!(config.get("tilt_status_topic").is_none());
}
