//! HA entities as MQTT discovery configs and state payloads, under the reserved `ha` sub-tree
//! of the first discovery prefix `P`:
//!
//! - config `P/<component>/ha/<o>/config`, where `<o>` is [`object_id`];
//! - state `P/ha/<o>/<suffix>` (`state`, `position`, `mode`, …), retained;
//! - commands `P/ha/<o>/set` and `P/ha/<o>/<field>/set`;
//! - availability `P/ha/<o>/availability` and, for the whole bridge, `P/ha/bridge/availability`.
//!
//! Each domain publishes the payloads the matching Nidoo kind reads natively, so no template
//! is needed.

use std::ops::Index;

use serde_json::{Map, Value, json};

use crate::protocol::HaState;
use crate::registry::Registries;

/// The sub-tree under the prefix that holds the bridge's state and command topics.
pub const SUBTREE: &str = "ha";

/// One entity's discovery config.
#[derive(Debug, Clone, PartialEq)]
pub struct Discovery {
    pub component: &'static str,
    pub object_id: String,
    pub config: Value,
}

impl Index<&str> for Discovery {
    type Output = Value;
    fn index(&self, key: &str) -> &Value {
        &self.config[key]
    }
}

/// `ha_` followed by the entity id with `.` replaced by `_` (`light.k` → `ha_light_k`).
pub fn object_id(entity_id: &str) -> String {
    format!("ha_{}", entity_id.replace('.', "_"))
}

/// The retained config topic.
pub fn config_topic(prefix: &str, component: &str, object_id: &str) -> String {
    format!("{prefix}/{component}/{SUBTREE}/{object_id}/config")
}

/// A state topic of the entity.
pub fn state_topic(prefix: &str, object_id: &str, suffix: &str) -> String {
    format!("{prefix}/{SUBTREE}/{object_id}/{suffix}")
}

/// The command topic of the entity, or of one of its fields.
pub fn command_topic(prefix: &str, object_id: &str, field: Option<&str>) -> String {
    match field {
        Some(field) => format!("{prefix}/{SUBTREE}/{object_id}/{field}/set"),
        None => format!("{prefix}/{SUBTREE}/{object_id}/set"),
    }
}

/// The entity's own `online` / `offline` topic.
pub fn availability_topic(prefix: &str, object_id: &str) -> String {
    state_topic(prefix, object_id, "availability")
}

/// The whole bridge's `online` / `offline` topic.
pub fn bridge_availability_topic(prefix: &str) -> String {
    format!("{prefix}/{SUBTREE}/bridge/availability")
}

/// Whether the entity is reachable: HA says `unavailable` when it is not.
pub fn available(state: &HaState) -> bool {
    state.state != "unavailable"
}

/// The Nidoo component for an HA domain; `None` outside the bridged domains.
pub fn component(domain: &str) -> Option<&'static str> {
    Some(match domain {
        "light" => "light",
        "switch" | "input_boolean" => "switch",
        "cover" => "cover",
        "climate" => "climate",
        "sensor" => "sensor",
        "binary_sensor" => "binary_sensor",
        "lock" => "lock",
        "fan" => "fan",
        "media_player" => "media_player",
        "scene" => "scene",
        "button" => "button",
        "vacuum" => "vacuum",
        _ => return None,
    })
}

fn attr<'a>(state: &'a HaState, key: &str) -> Option<&'a Value> {
    state.attributes.get(key).filter(|v| !v.is_null())
}

fn attr_str<'a>(state: &'a HaState, key: &str) -> Option<&'a str> {
    attr(state, key).and_then(Value::as_str)
}

fn attr_f64(state: &HaState, key: &str) -> Option<f64> {
    attr(state, key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
}

/// The climate's `preset_modes` when it supports presets (SUPPORT_PRESET_MODE) and lists some:
/// then its preset topics are announced.
fn climate_presets(state: &HaState) -> Option<&Value> {
    attr(state, "preset_modes")
        .filter(|p| features(state) & 16 != 0 && p.as_array().is_some_and(|a| !a.is_empty()))
}

fn features(state: &HaState) -> u64 {
    attr(state, "supported_features")
        .and_then(Value::as_u64)
        .unwrap_or(0)
}

/// A number as MQTT text: `70`, `20.5`.
fn number_text(value: &Value) -> Option<String> {
    value.is_number().then(|| value.to_string())
}

/// Kelvin as mireds, rounded down as HA does.
fn mireds(kelvin: f64) -> Option<u64> {
    (kelvin > 0.0).then(|| (1_000_000.0 / kelvin).floor() as u64)
}

/// The entity's label and its device block. With an HA device, the label drops the device
/// name and is `null` when nothing is left, and the block's room is the device's own: it is
/// shared by every entity of the device, so an entity moved to another room must not move it.
/// Without one, the entity gets a device of its own, named after it and in its room, and is
/// that device (`null` label).
fn naming(state: &HaState, reg: &Registries, object_id: &str) -> (Value, Value) {
    let row = reg.entities.get(&state.entity_id);
    let own = row.and_then(|r| {
        [&r.name, &r.original_name]
            .into_iter()
            .flatten()
            .map(|n| n.trim())
            .find(|n| !n.is_empty())
    });
    let friendly = attr_str(state, "friendly_name")
        .map(str::trim)
        .filter(|n| !n.is_empty());
    let object_part = || {
        state
            .entity_id
            .split_once('.')
            .map_or(state.entity_id.as_str(), |(_, o)| o)
            .replace('_', " ")
    };
    match reg.device_of(&state.entity_id) {
        Some(device) => {
            let device_name = device.display_name().map(str::to_owned);
            let label = own.or(friendly).map(|label| match &device_name {
                Some(dn) => label
                    .strip_prefix(dn.as_str())
                    .filter(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
                    .map(str::trim_start)
                    .unwrap_or(label),
                None => label,
            });
            let label = label.filter(|l| !l.is_empty()).map(str::to_owned);
            let name = if label.is_none() && device_name.is_none() {
                // Neither the entity nor its device has a name: the entity id part.
                Value::from(object_part())
            } else {
                label.map_or(Value::Null, Value::from)
            };
            let mut block = Map::new();
            block.insert("identifiers".into(), json!([format!("ha_{}", device.id)]));
            if let Some(dn) = device_name {
                block.insert("name".into(), Value::from(dn));
            }
            for (key, value) in [
                ("manufacturer", &device.manufacturer),
                ("model", &device.model),
                ("sw_version", &device.sw_version),
            ] {
                if let Some(v) = value.as_deref().filter(|v| !v.is_empty()) {
                    block.insert(key.into(), Value::from(v));
                }
            }
            if let Some(area) = device.area_id.as_ref().and_then(|a| reg.areas.get(a)) {
                block.insert("suggested_area".into(), Value::from(area.name.as_str()));
            }
            (name, Value::Object(block))
        }
        None => {
            let name = own
                .or(friendly)
                .map(str::to_owned)
                .unwrap_or_else(object_part);
            let mut block = Map::new();
            block.insert("identifiers".into(), json!([object_id]));
            block.insert("name".into(), Value::from(name));
            if let Some(area) = reg.area_name(&state.entity_id) {
                block.insert("suggested_area".into(), Value::from(area));
            }
            (Value::Null, Value::Object(block))
        }
    }
}

/// The discovery config of a bridged entity; `None` outside the bridged domains.
pub fn discovery(prefix: &str, state: &HaState, reg: &Registries) -> Option<Discovery> {
    let component = component(state.domain())?;
    let o = object_id(&state.entity_id);
    let (name, device) = naming(state, reg, &o);
    let mut c = Map::new();
    let mut put = |key: &str, value: Value| {
        c.insert(key.to_owned(), value);
    };
    put("unique_id", Value::from(o.clone()));
    put("object_id", Value::from(o.clone()));
    put("name", name);
    put("device", device);
    put(
        "availability",
        json!([{"topic": bridge_availability_topic(prefix)},
               {"topic": availability_topic(prefix, &o)}]),
    );
    put("availability_mode", Value::from("all"));
    if let Some(category) = reg
        .entities
        .get(&state.entity_id)
        .and_then(|r| r.entity_category.as_deref())
    {
        put("entity_category", Value::from(category));
    }
    for key in ["device_class", "unit_of_measurement", "state_class"] {
        if let Some(v) = attr_str(state, key) {
            put(key, Value::from(v));
        }
    }
    let state_t = |suffix: &str| Value::from(state_topic(prefix, &o, suffix));
    let command_t = |field: Option<&str>| Value::from(command_topic(prefix, &o, field));
    match state.domain() {
        "light" => {
            put("schema", Value::from("json"));
            put("state_topic", state_t("state"));
            put("command_topic", command_t(None));
            let modes: Vec<String> = attr(state, "supported_color_modes")
                .and_then(Value::as_array)
                .map(|m| {
                    m.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            let dimmable = modes.iter().any(|m| m != "onoff");
            put("brightness", Value::from(dimmable));
            put("brightness_scale", Value::from(255));
            let mut nidoo_modes = Vec::new();
            if modes.iter().any(|m| m == "color_temp") {
                nidoo_modes.push("color_temp");
            }
            if modes
                .iter()
                .any(|m| matches!(m.as_str(), "hs" | "xy" | "rgb" | "rgbw" | "rgbww"))
            {
                nidoo_modes.push("hs");
            }
            if !nidoo_modes.is_empty() {
                put("supported_color_modes", json!(nidoo_modes));
            }
            if let Some(m) = attr_f64(state, "max_color_temp_kelvin").and_then(mireds) {
                put("min_mireds", Value::from(m));
            }
            if let Some(m) = attr_f64(state, "min_color_temp_kelvin").and_then(mireds) {
                put("max_mireds", Value::from(m));
            }
            if let Some(list) = attr(state, "effect_list").filter(|l| l.is_array()) {
                put("effect", Value::from(true));
                put("effect_list", list.clone());
            }
        }
        "switch" | "input_boolean" | "binary_sensor" | "sensor" => {
            put("state_topic", state_t("state"));
            if !matches!(state.domain(), "binary_sensor" | "sensor") {
                put("command_topic", command_t(None));
            }
        }
        "cover" => {
            put("state_topic", state_t("state"));
            put("command_topic", command_t(None));
            let f = features(state);
            if f & 4 != 0 {
                put("position_topic", state_t("position"));
                put("set_position_topic", command_t(Some("position")));
            }
            // SET_TILT_POSITION; tilt is 0..=100 on both sides.
            if f & 128 != 0 {
                put("tilt_status_topic", state_t("tilt"));
                put("tilt_command_topic", command_t(Some("tilt")));
            }
            if f & 8 == 0 {
                put("payload_stop", Value::Null);
            }
        }
        "climate" => {
            if let Some(modes) = attr(state, "hvac_modes").filter(|m| m.is_array()) {
                put("modes", modes.clone());
            }
            put("mode_state_topic", state_t("mode"));
            put("mode_command_topic", command_t(Some("mode")));
            put("temperature_state_topic", state_t("temperature"));
            put("temperature_command_topic", command_t(Some("temperature")));
            put("current_temperature_topic", state_t("current_temperature"));
            if let Some(presets) = climate_presets(state) {
                put("preset_mode_state_topic", state_t("preset"));
                put("preset_mode_command_topic", command_t(Some("preset")));
                put("preset_modes", presets.clone());
                // Home Assistant refuses a `none` the entity does not list.
                put("preset_modes_complete", Value::from(true));
            }
            if attr(state, "hvac_action").is_some() {
                put("action_topic", state_t("action"));
            }
            for (ha, nidoo) in [
                ("min_temp", "min_temp"),
                ("max_temp", "max_temp"),
                ("target_temp_step", "temp_step"),
            ] {
                if let Some(v) = attr_f64(state, ha) {
                    put(nidoo, Value::from(v));
                }
            }
        }
        "lock" => {
            put("state_topic", state_t("state"));
            put("command_topic", command_t(None));
            if features(state) & 1 != 0 {
                put("payload_open", Value::from("OPEN"));
            }
        }
        "fan" => {
            put("state_topic", state_t("state"));
            put("command_topic", command_t(None));
            let f = features(state);
            if f & 1 != 0 {
                put("percentage_state_topic", state_t("percentage"));
                put("percentage_command_topic", command_t(Some("percentage")));
            }
            if f & 8 != 0
                && let Some(presets) = attr(state, "preset_modes")
                    .filter(|p| p.as_array().is_some_and(|a| !a.is_empty()))
            {
                put("preset_mode_state_topic", state_t("preset"));
                put("preset_mode_command_topic", command_t(Some("preset")));
                put("preset_modes", presets.clone());
            }
        }
        "media_player" => {
            put("state_topic", state_t("state"));
            put("command_topic", command_t(None));
            let f = features(state);
            let list: Vec<&str> = [
                (16384, "play"),
                (1, "pause"),
                (32, "next"),
                (16, "previous"),
            ]
            .into_iter()
            .filter(|(bit, _)| f & bit != 0)
            .map(|(_, name)| name)
            .collect();
            put("supported_features", json!(list));
        }
        "scene" => {
            put("command_topic", command_t(None));
            put("payload_on", Value::from("ON"));
        }
        "button" => {
            put("command_topic", command_t(None));
            put("payload_press", Value::from("PRESS"));
        }
        "vacuum" => {
            put("state_topic", state_t("state"));
            put("command_topic", command_t(None));
            let f = features(state);
            // Always a list: without one the hub assumes HA's MQTT default controls.
            let mut list: Vec<&str> = [
                (8192, "start"),
                (4, "pause"),
                (8, "stop"),
                (16, "return_home"),
                (512, "locate"),
            ]
            .into_iter()
            .filter(|(bit, _)| f & bit != 0)
            .map(|(_, name)| name)
            .collect();
            if f & 32 != 0
                && let Some(speeds) = attr(state, "fan_speed_list")
                    .filter(|s| s.as_array().is_some_and(|a| !a.is_empty()))
            {
                list.push("fan_speed");
                put("set_fan_speed_topic", command_t(Some("fan_speed")));
                put("fan_speed_list", speeds.clone());
            }
            put("supported_features", json!(list));
        }
        _ => return None,
    }
    Some(Discovery {
        component,
        object_id: o,
        config: Value::Object(c),
    })
}

/// HA's word for a state it does not know.
const UNKNOWN: &str = "unknown";

/// The payload the hub reads as an unknown value.
const NONE: &str = "None";

fn on_off(word: &str) -> Option<&'static str> {
    match word {
        "on" => Some("ON"),
        "off" => Some("OFF"),
        _ => None,
    }
}

/// The state publishes of the entity: `(suffix, payload)`, in a fixed order. Empty when it is
/// unavailable. An unknown state replaces the retained one, so a stale value never comes back:
/// `None`, which the hub reads as unknown, or for a light (whose JSON state has no unknown)
/// an empty payload that clears it. A cover, climate or media player publishes nothing.
/// `state` must carry the capabilities its discovery was built from; see [`states_with`].
pub fn states(state: &HaState) -> Vec<(&'static str, String)> {
    states_with(state, state)
}

/// [`states`] of `state`, with `shown` the state merged with every capability the entity has
/// shown, which its discovery is built from. Only the preset check reads it, so a climate
/// publishes its preset exactly when discovery announced the topic, even while HA leaves
/// `preset_modes` out (a climate that drops preset support when off): its retained preset
/// is then cleared rather than left shown. The values published still come from `state`.
pub fn states_with(state: &HaState, shown: &HaState) -> Vec<(&'static str, String)> {
    if !available(state) {
        return Vec::new();
    }
    let word = state.state.as_str();
    let mut out = Vec::new();
    match state.domain() {
        "switch" | "input_boolean" | "binary_sensor" => {
            if let Some(w) = on_off(word) {
                out.push(("state", w.to_owned()));
            } else if word == UNKNOWN {
                out.push(("state", NONE.to_owned()));
            }
        }
        "sensor" => {
            let payload = if word == UNKNOWN { NONE } else { word };
            out.push(("state", payload.to_owned()));
        }
        "light" => {
            if let Some(w) = on_off(word) {
                out.push(("state", light_payload(state, w)));
            } else if word == UNKNOWN {
                out.push(("state", String::new()));
            }
        }
        "cover" => {
            if matches!(word, "open" | "closed" | "opening" | "closing") {
                out.push(("state", word.to_owned()));
            }
            if let Some(p) = attr(state, "current_position").and_then(number_text) {
                out.push(("position", p));
            }
            if let Some(t) = attr(state, "current_tilt_position").and_then(number_text) {
                out.push(("tilt", t));
            }
        }
        "climate" => {
            if word != "unknown" {
                out.push(("mode", word.to_owned()));
            }
            for (key, suffix) in [
                ("temperature", "temperature"),
                ("current_temperature", "current_temperature"),
            ] {
                if let Some(v) = attr(state, key).and_then(number_text) {
                    out.push((suffix, v));
                }
            }
            if climate_presets(shown).is_some() {
                // No active preset clears the retained one, which would otherwise stay shown.
                let preset = attr_str(state, "preset_mode").unwrap_or(NONE);
                out.push(("preset", preset.to_owned()));
            }
            if let Some(action) = attr_str(state, "hvac_action") {
                out.push(("action", action.to_owned()));
            }
        }
        "lock" => {
            if matches!(
                word,
                "locked" | "unlocked" | "locking" | "unlocking" | "jammed" | "open" | "opening"
            ) {
                out.push(("state", word.to_ascii_uppercase()));
            } else if word == UNKNOWN {
                out.push(("state", NONE.to_owned()));
            }
        }
        "fan" => {
            if let Some(w) = on_off(word) {
                out.push(("state", w.to_owned()));
                if let Some(p) = attr(state, "percentage").and_then(number_text) {
                    out.push(("percentage", p));
                }
                if let Some(preset) = attr_str(state, "preset_mode") {
                    out.push(("preset", preset.to_owned()));
                }
            } else if word == UNKNOWN {
                out.push(("state", NONE.to_owned()));
            }
        }
        "vacuum" => out.push(("state", vacuum_payload(state))),
        "media_player" if word != "unknown" => {
            out.push(("state", media_payload(state)));
        }
        _ => {}
    }
    out
}

/// The JSON-schema light state.
fn light_payload(state: &HaState, word: &str) -> String {
    let mut p = Map::new();
    p.insert("state".into(), Value::from(word));
    if word == "ON" {
        if let Some(b) = attr(state, "brightness").filter(|b| b.is_number()) {
            p.insert("brightness".into(), b.clone());
        }
        match attr_str(state, "color_mode") {
            Some("color_temp") => {
                let mireds = attr_f64(state, "color_temp_kelvin")
                    .and_then(mireds)
                    .or_else(|| attr(state, "color_temp").and_then(Value::as_u64));
                p.insert("color_mode".into(), Value::from("color_temp"));
                if let Some(m) = mireds {
                    p.insert("color_temp".into(), Value::from(m));
                }
            }
            Some("hs" | "xy" | "rgb" | "rgbw" | "rgbww") => {
                let hs = attr(state, "hs_color")
                    .and_then(Value::as_array)
                    .filter(|a| a.len() == 2)
                    .and_then(|a| Some((a[0].as_f64()?, a[1].as_f64()?)));
                if let Some((h, s)) = hs {
                    p.insert("color_mode".into(), Value::from("hs"));
                    p.insert("color".into(), json!({"h": h, "s": s}));
                }
            }
            _ => {}
        }
        if let Some(effect) = attr_str(state, "effect") {
            p.insert("effect".into(), Value::from(effect));
        }
    }
    Value::Object(p).to_string()
}

/// The JSON vacuum state. A word Nidoo does not know (`unknown` among them) is `null`,
/// so a stale activity does not stay.
fn vacuum_payload(state: &HaState) -> String {
    let word = state.state.as_str();
    let known = matches!(
        word,
        "cleaning" | "docked" | "paused" | "idle" | "returning" | "error"
    );
    let mut p = Map::new();
    p.insert("state".into(), json!(known.then_some(word)));
    if let Some(level) = attr(state, "battery_level").filter(|b| b.is_number()) {
        p.insert("battery_level".into(), level.clone());
    }
    if let Some(speed) = attr_str(state, "fan_speed") {
        p.insert("fan_speed".into(), Value::from(speed));
    }
    Value::Object(p).to_string()
}

/// Nidoo's media-player JSON.
fn media_payload(state: &HaState) -> String {
    let word = match state.state.as_str() {
        "playing" | "buffering" => "playing",
        "paused" => "paused",
        _ => "idle",
    };
    let mut p = Map::new();
    p.insert("state".into(), Value::from(word));
    let text = |p: &mut Map<String, Value>, ha: &str, nidoo: &str| {
        if let Some(v) = attr_str(state, ha) {
            p.insert(nidoo.into(), Value::from(v));
        }
    };
    if word != "idle" {
        text(&mut p, "media_title", "title");
        text(&mut p, "media_artist", "artist");
        text(&mut p, "media_album_name", "album");
        for (ha, nidoo) in [
            ("media_duration", "duration_s"),
            ("media_position", "position_s"),
        ] {
            if let Some(v) = attr_f64(state, ha).filter(|v| *v >= 0.0) {
                p.insert(nidoo.into(), Value::from(v));
            }
        }
        text(&mut p, "media_position_updated_at", "position_at");
        if let Some(url) = attr_str(state, "entity_picture").filter(|u| {
            let lower = u.to_ascii_lowercase();
            lower.starts_with("https://") || lower.starts_with("http://")
        }) {
            p.insert("image_url".into(), Value::from(url));
        }
    }
    text(&mut p, "source", "source");
    if let Some(list) = attr(state, "source_list").and_then(Value::as_array) {
        let choices: Vec<Value> = list
            .iter()
            .filter_map(Value::as_str)
            .map(|s| json!({"id": s, "name": s}))
            .collect();
        if !choices.is_empty() {
            p.insert("source_list".into(), Value::Array(choices));
        }
    }
    Value::Object(p).to_string()
}
