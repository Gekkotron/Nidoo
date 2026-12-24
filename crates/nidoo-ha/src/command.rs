//! Commands on the bridge's topics as Home Assistant service calls.
//!
//! The hub publishes a command on `P/ha/<o>/set` or `P/ha/<o>/<field>/set` with the payload the
//! matching Nidoo kind sends (see `translate`). Anything that does not map cleanly is dropped:
//! the hub's confirm wait then reports the command as not accepted.

use serde_json::{Map, Value, json};

use crate::protocol::domain_of;
use crate::translate::SUBTREE;

/// One HA service call on one entity.
#[derive(Debug, Clone, PartialEq)]
pub struct ServiceCall {
    pub domain: String,
    pub service: String,
    pub entity_id: String,
    pub data: Map<String, Value>,
}

/// The object id and the field (`None` for `set` itself) of a command topic.
fn split(prefix: &str, topic: &str) -> Option<(String, Option<String>)> {
    let rest = topic
        .strip_prefix(prefix)?
        .strip_prefix('/')?
        .strip_prefix(SUBTREE)?
        .strip_prefix('/')?
        .strip_suffix("/set")?;
    let mut parts = rest.split('/');
    let object = parts.next().filter(|o| o.starts_with("ha_"))?;
    let field = parts.next();
    if parts.next().is_some() || field.is_some_and(str::is_empty) {
        return None;
    }
    Some((object.to_owned(), field.map(str::to_owned)))
}

/// Whether `topic` is one of the bridge's command topics.
pub fn is_command_topic(prefix: &str, topic: &str) -> bool {
    split(prefix, topic).is_some()
}

/// The service call for a command; `None` when the topic, the entity or the payload does not
/// map. `entity_of` turns an object id into the HA entity id the bridge published it from.
pub fn command(
    prefix: &str,
    topic: &str,
    payload: &str,
    entity_of: impl Fn(&str) -> Option<String>,
) -> Option<ServiceCall> {
    let (object, field) = split(prefix, topic)?;
    let entity_id = entity_of(&object)?;
    let domain = domain_of(&entity_id).to_owned();
    let word = payload.trim();
    let mut data = Map::new();
    let service = match (domain.as_str(), field.as_deref()) {
        ("light", None) => light(word, &mut data)?,
        ("switch" | "input_boolean", None) => turn(word)?,
        ("cover", None) => match word {
            "OPEN" => "open_cover",
            "CLOSE" => "close_cover",
            "STOP" => "stop_cover",
            _ => return None,
        },
        ("cover", Some("position")) => {
            data.insert("position".into(), json!(percent(word)?));
            "set_cover_position"
        }
        ("cover", Some("tilt")) => {
            data.insert("tilt_position".into(), json!(percent(word)?));
            "set_cover_tilt_position"
        }
        ("climate", Some("mode")) => {
            data.insert("hvac_mode".into(), json!(non_empty(word)?));
            "set_hvac_mode"
        }
        ("climate", Some("temperature")) => {
            let t: f64 = word.parse().ok().filter(|t: &f64| t.is_finite())?;
            data.insert("temperature".into(), json!(t));
            "set_temperature"
        }
        ("climate", Some("preset")) => {
            data.insert("preset_mode".into(), json!(non_empty(word)?));
            "set_preset_mode"
        }
        ("lock", None) => match word {
            "LOCK" => "lock",
            "UNLOCK" => "unlock",
            "OPEN" => "open",
            _ => return None,
        },
        ("fan", None) => turn(word)?,
        ("fan", Some("percentage")) => {
            data.insert("percentage".into(), json!(percent(word)?));
            "set_percentage"
        }
        ("fan", Some("preset")) => {
            data.insert("preset_mode".into(), json!(non_empty(word)?));
            "set_preset_mode"
        }
        ("media_player", None) => {
            let message: Value = serde_json::from_str(word).ok()?;
            match message.get("command")?.as_str()? {
                "play" => "media_play",
                "pause" => "media_pause",
                "next" => "media_next_track",
                "previous" => "media_previous_track",
                _ => return None,
            }
        }
        ("scene", None) if word == "ON" => "turn_on",
        ("button", None) if word == "PRESS" => "press",
        ("vacuum", None) => match word {
            "start" => "start",
            "pause" => "pause",
            "stop" => "stop",
            "return_to_base" => "return_to_base",
            "locate" => "locate",
            _ => return None,
        },
        ("vacuum", Some("fan_speed")) => {
            data.insert("fan_speed".into(), json!(non_empty(word)?));
            "set_fan_speed"
        }
        _ => return None,
    };
    Some(ServiceCall {
        domain,
        service: service.to_owned(),
        entity_id,
        data,
    })
}

fn turn(word: &str) -> Option<&'static str> {
    match word {
        "ON" => Some("turn_on"),
        "OFF" => Some("turn_off"),
        _ => None,
    }
}

fn non_empty(word: &str) -> Option<&str> {
    (!word.is_empty()).then_some(word)
}

/// A whole percentage, 0 to 100 (`66` or `66.0`).
fn percent(word: &str) -> Option<u8> {
    let value: f64 = word.parse().ok()?;
    (value.is_finite() && (0.0..=100.0).contains(&value)).then(|| value.round() as u8)
}

/// A JSON-schema light command (or a bare `ON` / `OFF`).
fn light(word: &str, data: &mut Map<String, Value>) -> Option<&'static str> {
    let Ok(Value::Object(message)) = serde_json::from_str::<Value>(word) else {
        return turn(word);
    };
    match message.get("state").and_then(Value::as_str)? {
        "OFF" => return Some("turn_off"),
        "ON" => {}
        _ => return None,
    }
    if let Some(b) = message
        .get("brightness")
        .and_then(Value::as_f64)
        .filter(|b| (0.0..=255.0).contains(b))
    {
        data.insert("brightness".into(), json!(b.round() as u64));
    }
    if let Some(color) = message.get("color") {
        let h = color.get("h").and_then(Value::as_f64);
        let s = color.get("s").and_then(Value::as_f64);
        if let (Some(h), Some(s)) = (h, s) {
            data.insert("hs_color".into(), json!([h, s]));
        }
    }
    if let Some(m) = message
        .get("color_temp")
        .and_then(Value::as_f64)
        .filter(|m| *m > 0.0)
    {
        data.insert(
            "color_temp_kelvin".into(),
            json!((1_000_000.0 / m).floor() as u64),
        );
    }
    if let Some(effect) = message.get("effect").and_then(Value::as_str) {
        data.insert("effect".into(), json!(effect));
    }
    Some("turn_on")
}
