use nidoo_ha::command::ServiceCall;
use nidoo_ha::protocol::{self, HaState, Incoming, Request};
use serde_json::{Map, Value, json};

fn parsed(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn auth_message_carries_the_token() {
    assert_eq!(
        parsed(&protocol::auth("secret-token")),
        json!({"type": "auth", "access_token": "secret-token"})
    );
}

#[test]
fn requests_carry_their_id_and_type() {
    assert_eq!(
        parsed(&protocol::request(
            1,
            &Request::SubscribeEvents("state_changed")
        )),
        json!({"id": 1, "type": "subscribe_events", "event_type": "state_changed"})
    );
    assert_eq!(
        parsed(&protocol::request(2, &Request::GetStates)),
        json!({"id": 2, "type": "get_states"})
    );
    assert_eq!(
        parsed(&protocol::request(3, &Request::EntityRegistry)),
        json!({"id": 3, "type": "config/entity_registry/list"})
    );
    assert_eq!(
        parsed(&protocol::request(4, &Request::DeviceRegistry)),
        json!({"id": 4, "type": "config/device_registry/list"})
    );
    assert_eq!(
        parsed(&protocol::request(5, &Request::AreaRegistry)),
        json!({"id": 5, "type": "config/area_registry/list"})
    );
    assert_eq!(
        parsed(&protocol::request(6, &Request::Ping)),
        json!({"id": 6, "type": "ping"})
    );
}

#[test]
fn call_service_targets_the_entity() {
    let mut data = Map::new();
    data.insert("brightness".into(), json!(120));
    let call = ServiceCall {
        domain: "light".into(),
        service: "turn_on".into(),
        entity_id: "light.k".into(),
        data,
    };
    assert_eq!(
        parsed(&protocol::request(7, &Request::CallService(call))),
        json!({
            "id": 7,
            "type": "call_service",
            "domain": "light",
            "service": "turn_on",
            "service_data": {"brightness": 120},
            "target": {"entity_id": "light.k"}
        })
    );
}

#[test]
fn parses_the_messages_home_assistant_sends() {
    assert_eq!(
        protocol::parse(r#"{"type":"auth_required","ha_version":"2026.11.1"}"#),
        Some(Incoming::AuthRequired)
    );
    assert_eq!(
        protocol::parse(r#"{"type":"auth_ok","ha_version":"2026.11.1"}"#),
        Some(Incoming::AuthOk {
            version: Some("2026.11.1".into())
        })
    );
    assert_eq!(
        protocol::parse(r#"{"type":"auth_invalid","message":"Invalid access token"}"#),
        Some(Incoming::AuthInvalid)
    );
    assert_eq!(
        protocol::parse(r#"{"id":3,"type":"result","success":true,"result":[1]}"#),
        Some(Incoming::Result {
            id: 3,
            success: true,
            result: json!([1])
        })
    );
    assert_eq!(
        protocol::parse(r#"{"id":9,"type":"result","success":false,"error":{"code":"x"}}"#),
        Some(Incoming::Result {
            id: 9,
            success: false,
            result: Value::Null
        })
    );
    assert_eq!(
        protocol::parse(
            r#"{"id":1,"type":"event","event":{"event_type":"state_changed","data":{"entity_id":"light.k"}}}"#
        ),
        Some(Incoming::Event {
            event_type: "state_changed".into(),
            data: json!({"entity_id": "light.k"})
        })
    );
    assert_eq!(
        protocol::parse(r#"{"id":6,"type":"pong"}"#),
        Some(Incoming::Pong { id: 6 })
    );
    assert_eq!(protocol::parse("not json"), None);
    assert_eq!(protocol::parse(r#"{"type":"something_new"}"#), None);
}

#[test]
fn a_state_object_reads_its_id_state_and_attributes() {
    let state = HaState::from_value(&json!({
        "entity_id": "light.k",
        "state": "on",
        "attributes": {"brightness": 120},
        "last_changed": "2026-12-06T10:00:00+00:00"
    }))
    .unwrap();
    assert_eq!(state.entity_id, "light.k");
    assert_eq!(state.state, "on");
    assert_eq!(state.attributes["brightness"], json!(120));
    assert_eq!(state.domain(), "light");
    assert!(HaState::from_value(&json!({"state": "on"})).is_none());
    assert!(HaState::from_value(&json!({"entity_id": "nodot", "state": "on"})).is_none());
}
