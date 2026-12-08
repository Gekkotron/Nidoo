//! Home Assistant's WebSocket API (`/api/websocket`): the messages the bridge sends and the
//! ones it reads. Everything else HA sends is ignored.

use serde_json::{Map, Value, json};

use crate::command::ServiceCall;

/// A request the bridge sends after authenticating; each carries an id the result echoes.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    SubscribeEvents(&'static str),
    GetStates,
    EntityRegistry,
    DeviceRegistry,
    AreaRegistry,
    CallService(ServiceCall),
    Ping,
}

/// A message from Home Assistant the bridge acts on.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    AuthRequired,
    AuthOk {
        version: Option<String>,
    },
    AuthInvalid,
    /// The answer to a request: `result` is `null` when it failed.
    Result {
        id: u64,
        success: bool,
        result: Value,
    },
    Event {
        event_type: String,
        data: Value,
    },
    Pong {
        id: u64,
    },
}

/// The first message after `auth_required`.
pub fn auth(token: &str) -> String {
    json!({"type": "auth", "access_token": token}).to_string()
}

/// A request with its id, as text.
pub fn request(id: u64, request: &Request) -> String {
    let message = match request {
        Request::SubscribeEvents(event_type) => {
            json!({"id": id, "type": "subscribe_events", "event_type": event_type})
        }
        Request::GetStates => json!({"id": id, "type": "get_states"}),
        Request::EntityRegistry => json!({"id": id, "type": "config/entity_registry/list"}),
        Request::DeviceRegistry => json!({"id": id, "type": "config/device_registry/list"}),
        Request::AreaRegistry => json!({"id": id, "type": "config/area_registry/list"}),
        Request::CallService(call) => json!({
            "id": id,
            "type": "call_service",
            "domain": call.domain,
            "service": call.service,
            "service_data": Value::Object(call.data.clone()),
            "target": {"entity_id": call.entity_id},
        }),
        Request::Ping => json!({"id": id, "type": "ping"}),
    };
    message.to_string()
}

/// Reads one text frame; `None` for anything the bridge does not act on.
pub fn parse(text: &str) -> Option<Incoming> {
    let message: Value = serde_json::from_str(text).ok()?;
    let id = || message.get("id").and_then(Value::as_u64);
    match message.get("type")?.as_str()? {
        "auth_required" => Some(Incoming::AuthRequired),
        "auth_ok" => Some(Incoming::AuthOk {
            version: message
                .get("ha_version")
                .and_then(Value::as_str)
                .map(str::to_owned),
        }),
        "auth_invalid" => Some(Incoming::AuthInvalid),
        "result" => {
            let success = message
                .get("success")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Some(Incoming::Result {
                id: id()?,
                success,
                result: if success {
                    message.get("result").cloned().unwrap_or(Value::Null)
                } else {
                    Value::Null
                },
            })
        }
        "event" => {
            let event = message.get("event")?;
            Some(Incoming::Event {
                event_type: event.get("event_type")?.as_str()?.to_owned(),
                data: event.get("data").cloned().unwrap_or(Value::Null),
            })
        }
        "pong" => Some(Incoming::Pong { id: id()? }),
        _ => None,
    }
}

/// One entity's state, as `get_states` and `state_changed` carry it.
#[derive(Debug, Clone, PartialEq)]
pub struct HaState {
    pub entity_id: String,
    pub state: String,
    pub attributes: Map<String, Value>,
}

impl HaState {
    /// `None` without an `entity_id` of the form `domain.object`, or without a `state`.
    pub fn from_value(value: &Value) -> Option<HaState> {
        let entity_id = value.get("entity_id")?.as_str()?;
        let (domain, object) = entity_id.split_once('.')?;
        if domain.is_empty() || object.is_empty() {
            return None;
        }
        Some(HaState {
            entity_id: entity_id.to_owned(),
            state: value.get("state")?.as_str()?.to_owned(),
            attributes: value
                .get("attributes")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default(),
        })
    }

    /// The part of the entity id before the dot.
    pub fn domain(&self) -> &str {
        domain_of(&self.entity_id)
    }
}

/// The part of `entity_id` before the dot (all of it when there is none).
pub fn domain_of(entity_id: &str) -> &str {
    entity_id.split_once('.').map_or(entity_id, |(d, _)| d)
}
