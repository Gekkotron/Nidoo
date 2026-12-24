//! The Home Assistant bridge against a fake HA WebSocket server, with every publish echoed
//! back into the hub as the broker would.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use nidoo::config::Config;
use nidoo::homeassistant::{Timing, spawn_with};
use nidoo::hub::Hub;
use nidoo_api::ConnectionStatus;
use nidoo_core::command::Publish;
use nidoo_core::model::{Availability, Command, Kind, StateValue, VacuumState};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

pub(crate) const TOKEN: &str = "ha-secret-token";

/// What the fake HA knows.
#[derive(Default)]
pub(crate) struct World {
    entities: Value,
    devices: Value,
    areas: Value,
    states: Value,
}

/// A command from the test to the fake HA's current connection.
enum Push {
    Text(String),
    Close,
}

pub(crate) struct FakeHa {
    pub(crate) url: String,
    world: Arc<Mutex<World>>,
    /// Every request frame the bridge sent (auth included).
    frames: mpsc::UnboundedReceiver<Value>,
    push: Arc<Mutex<Option<mpsc::UnboundedSender<Push>>>>,
    connections: Arc<Mutex<usize>>,
}

impl FakeHa {
    pub(crate) async fn start(world: World) -> FakeHa {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let world = Arc::new(Mutex::new(world));
        let (frames_tx, frames) = mpsc::unbounded_channel();
        let push: Arc<Mutex<Option<mpsc::UnboundedSender<Push>>>> = Arc::default();
        let connections: Arc<Mutex<usize>> = Arc::default();
        let (w, p, c) = (
            Arc::clone(&world),
            Arc::clone(&push),
            Arc::clone(&connections),
        );
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                *c.lock().unwrap() += 1;
                let (tx, rx) = mpsc::unbounded_channel();
                *p.lock().unwrap() = Some(tx);
                tokio::spawn(serve(stream, Arc::clone(&w), frames_tx.clone(), rx));
            }
        });
        FakeHa {
            url,
            world,
            frames,
            push,
            connections,
        }
    }

    fn send(&self, push: Push) {
        let guard = self.push.lock().unwrap();
        guard.as_ref().unwrap().send(push).ok().unwrap();
    }

    fn event(&self, event_type: &str, data: Value) {
        self.send(Push::Text(
            json!({"id": 1, "type": "event", "event": {"event_type": event_type, "data": data}})
                .to_string(),
        ));
    }

    /// The next frame the bridge sent of `kind`.
    async fn frame(&mut self, kind: &str) -> Value {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let frame = self.frames.recv().await.unwrap();
                if frame["type"] == kind {
                    return frame;
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("no {kind} frame"))
    }
}

async fn serve(
    stream: tokio::net::TcpStream,
    world: Arc<Mutex<World>>,
    frames: mpsc::UnboundedSender<Value>,
    mut push: mpsc::UnboundedReceiver<Push>,
) {
    let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
    let text = |v: Value| Message::Text(v.to_string().into());
    ws.send(text(
        json!({"type": "auth_required", "ha_version": "2026.11.1"}),
    ))
    .await
    .unwrap();
    loop {
        tokio::select! {
            message = ws.next() => {
                let Some(Ok(Message::Text(t))) = message else { return };
                let frame: Value = serde_json::from_str(&t).unwrap();
                let _ = frames.send(frame.clone());
                let id = frame["id"].clone();
                let reply = match frame["type"].as_str().unwrap() {
                    "auth" => {
                        if frame["access_token"] == TOKEN {
                            json!({"type": "auth_ok", "ha_version": "2026.11.1"})
                        } else {
                            ws.send(text(json!({"type": "auth_invalid", "message": "Invalid access token"}))).await.ok();
                            return;
                        }
                    }
                    "ping" => json!({"id": id, "type": "pong"}),
                    kind => {
                        let w = world.lock().unwrap();
                        let result = match kind {
                            "config/entity_registry/list" => w.entities.clone(),
                            "config/device_registry/list" => w.devices.clone(),
                            "config/area_registry/list" => w.areas.clone(),
                            "get_states" => w.states.clone(),
                            _ => Value::Null,
                        };
                        json!({"id": id, "type": "result", "success": true, "result": result})
                    }
                };
                if ws.send(text(reply)).await.is_err() {
                    return;
                }
            }
            push = push.recv() => match push {
                Some(Push::Text(t)) => { let _ = ws.send(Message::Text(t.into())).await; }
                Some(Push::Close) | None => { let _ = ws.close(None).await; return; }
            }
        }
    }
}

fn light(state: &str, brightness: Option<u64>) -> Value {
    json!({"entity_id": "light.k", "state": state, "attributes": {
        "friendly_name": "Kitchen lamp", "supported_color_modes": ["brightness"],
        "color_mode": "brightness", "brightness": brightness}})
}

pub(crate) fn world() -> World {
    World {
        entities: json!([
            {"entity_id": "light.k", "device_id": "d1", "platform": "hue"},
            {"entity_id": "switch.z2m", "platform": "mqtt"},
            {"entity_id": "sensor.t", "platform": "shelly", "area_id": "hall"}
        ]),
        devices: json!([{"id": "d1", "name": "Kitchen lamp", "area_id": "kitchen"}]),
        areas: json!([{"area_id": "kitchen", "name": "Kitchen"}, {"area_id": "hall", "name": "Hall"}]),
        states: json!([
            light("off", None),
            {"entity_id": "switch.z2m", "state": "on", "attributes": {}},
            {"entity_id": "sensor.t", "state": "21.5", "attributes": {
                "friendly_name": "Hall temperature", "unit_of_measurement": "°C",
                "device_class": "temperature"}},
            {"entity_id": "vacuum.robot", "state": "docked", "attributes": {
                "friendly_name": "Robot", "supported_features": 8192 | 4 | 16 | 32,
                "battery_level": 88, "fan_speed": "quiet",
                "fan_speed_list": ["quiet", "turbo"]}},
            {"entity_id": "water_heater.tank", "state": "eco", "attributes": {}}
        ]),
    }
}

fn timing() -> Timing {
    Timing {
        connect: Duration::from_secs(3),
        ping: Duration::from_millis(200),
        pong: Duration::from_secs(2),
        backoff_max: Duration::from_secs(1),
        refused_wait: Duration::from_secs(600),
        settle: Duration::ZERO,
        retry: Duration::from_millis(50),
        load: Duration::from_secs(3),
    }
}

fn config(url: &str, token: &str) -> Config {
    let mut cfg = Config::default();
    cfg.topics.discovery_prefixes = vec!["nidoo".to_owned()];
    cfg.commands.confirm_timeout_ms = 3000;
    cfg.homeassistant.enabled = true;
    cfg.homeassistant.url = Some(url.to_owned());
    cfg.homeassistant.token = Some(token.to_owned());
    cfg
}

/// Every publish the hub made, echoed back into it as the broker would.
type Seen = Arc<Mutex<Vec<Publish>>>;

fn hub_with(cfg: &Config) -> (Arc<Hub>, Seen) {
    let (hub, seen, _) = hub_gated(cfg);
    (hub, seen)
}

/// [`hub_with`], with a switch that stalls the broker: while it is on, nothing leaves the
/// hub's publish queue.
fn hub_gated(cfg: &Config) -> (Arc<Hub>, Seen, Arc<AtomicBool>) {
    let (tx, mut rx) = mpsc::channel::<Publish>(64);
    let hub = Hub::new(cfg, tx);
    hub.set_connection(ConnectionStatus::Online);
    hub.on_suback();
    let seen: Seen = Arc::default();
    let stalled = Arc::new(AtomicBool::new(false));
    let (h, s, st) = (Arc::clone(&hub), Arc::clone(&seen), Arc::clone(&stalled));
    tokio::spawn(async move {
        loop {
            while st.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            let Some(p) = rx.recv().await else { return };
            s.lock().unwrap().push(p.clone());
            h.ingest_message(&p.topic, p.payload.as_bytes(), p.retain);
        }
    });
    (hub, seen, stalled)
}

/// Waits until a publish of `topic` with `payload` was seen.
async fn seen(seen: &Seen, topic: &str, payload: &str) {
    let found = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if seen
                .lock()
                .unwrap()
                .iter()
                .any(|p| p.topic == topic && p.payload == payload)
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(
        found.is_ok(),
        "never saw {topic} = {payload:?}; saw {:#?}",
        seen.lock()
            .unwrap()
            .iter()
            .map(|p| (&p.topic, &p.payload))
            .collect::<Vec<_>>()
    );
}

fn count(seen: &Seen, topic: &str, payload: &str) -> usize {
    seen.lock()
        .unwrap()
        .iter()
        .filter(|p| p.topic == topic && p.payload == payload)
        .count()
}

const BRIDGE: &str = "nidoo/ha/bridge/availability";

#[tokio::test]
async fn publishes_entities_that_the_hub_reads() {
    let mut ha = FakeHa::start(world()).await;
    let (hub, seen_) = hub_with(&config(&ha.url, TOKEN));
    let task = spawn_with(&hub, timing());
    seen(&seen_, BRIDGE, "online").await;
    assert_eq!(ha.frame("auth").await["access_token"], TOKEN);

    let light = hub
        .entity_view("ha_light_k")
        .expect("the light is an entity");
    assert_eq!(light.name, "Kitchen lamp");
    // The room is HA's area name.
    assert_eq!(light.area, "Kitchen");
    let sensor = hub
        .entity_view("ha_sensor_t")
        .expect("the sensor is an entity");
    assert_eq!(sensor.area, "Hall");
    assert_eq!(sensor.state.value, StateValue::Number(21.5));
    assert_eq!(sensor.state.availability, Availability::Online);
    let vacuum = hub
        .entity_view("ha_vacuum_robot")
        .expect("the vacuum is an entity");
    assert_eq!(vacuum.kind, Kind::Vacuum);
    assert_eq!(
        vacuum.capabilities.vacuum_actions,
        ["start", "pause", "return_to_base"]
    );
    assert_eq!(vacuum.capabilities.fan_speeds, ["quiet", "turbo"]);
    assert_eq!(
        vacuum.state.value,
        StateValue::Vacuum(VacuumState {
            state: Some("docked".to_owned()),
            battery: Some(88),
            fan_speed: Some("quiet".to_owned()),
        })
    );
    // HA's MQTT entities and other domains stay out.
    assert!(hub.entity_view("ha_switch_z2m").is_none());
    assert!(hub.entity_view("ha_water_heater_tank").is_none());
    // The token is in no publish.
    assert!(
        seen_
            .lock()
            .unwrap()
            .iter()
            .all(|p| !p.payload.contains(TOKEN))
    );
    task.abort();
}

#[tokio::test]
async fn a_command_round_trips_through_home_assistant() {
    let mut ha = FakeHa::start(world()).await;
    let (hub, seen_) = hub_with(&config(&ha.url, TOKEN));
    let task = spawn_with(&hub, timing());
    seen(&seen_, BRIDGE, "online").await;

    let command = {
        let hub = Arc::clone(&hub);
        tokio::spawn(async move {
            hub.send_command(
                "ha_light_k",
                Command::TurnOn {
                    brightness: Some(100),
                    color: None,
                    effect: None,
                    color_temp: None,
                },
            )
            .await
        })
    };
    let call = ha.frame("call_service").await;
    assert_eq!(call["domain"], "light");
    assert_eq!(call["service"], "turn_on");
    assert_eq!(call["target"], json!({"entity_id": "light.k"}));
    assert_eq!(call["service_data"], json!({"brightness": 100}));
    // HA reports the new state; the hub sees it and confirms the command.
    ha.event(
        "state_changed",
        json!({"entity_id": "light.k", "new_state": light("on", Some(100))}),
    );
    let response = command.await.unwrap().expect("the command is accepted");
    assert!(response.accepted, "{response:?}");
    task.abort();
}

#[tokio::test]
async fn a_vacuum_command_round_trips_through_home_assistant() {
    let mut ha = FakeHa::start(world()).await;
    let (hub, seen_) = hub_with(&config(&ha.url, TOKEN));
    let task = spawn_with(&hub, timing());
    seen(&seen_, BRIDGE, "online").await;

    let command = {
        let hub = Arc::clone(&hub);
        tokio::spawn(async move {
            hub.send_command(
                "ha_vacuum_robot",
                Command::VacuumAction {
                    action: "start".to_owned(),
                },
            )
            .await
        })
    };
    let call = ha.frame("call_service").await;
    assert_eq!(call["domain"], "vacuum");
    assert_eq!(call["service"], "start");
    assert_eq!(call["target"], json!({"entity_id": "vacuum.robot"}));
    ha.event(
        "state_changed",
        json!({"entity_id": "vacuum.robot",
               "new_state": {"entity_id": "vacuum.robot", "state": "cleaning", "attributes": {}}}),
    );
    let response = command.await.unwrap().expect("the command is accepted");
    assert!(response.accepted, "{response:?}");
    task.abort();
}

#[tokio::test]
async fn removal_and_registry_updates_follow_home_assistant() {
    let ha = FakeHa::start(world()).await;
    let (hub, seen_) = hub_with(&config(&ha.url, TOKEN));
    let task = spawn_with(&hub, timing());
    seen(&seen_, BRIDGE, "online").await;

    // Renamed in HA's registry.
    ha.world.lock().unwrap().entities[2]["name"] = json!("Hall thermometer");
    ha.event("entity_registry_updated", json!({"action": "update"}));
    tokio::time::timeout(Duration::from_secs(5), async {
        while hub.entity_view("ha_sensor_t").map(|e| e.name) != Some("Hall thermometer".into()) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the rename reaches the hub");

    // Removed from HA.
    ha.event(
        "state_changed",
        json!({"entity_id": "sensor.t", "new_state": null}),
    );
    seen(&seen_, "nidoo/sensor/ha/ha_sensor_t/config", "").await;
    assert!(hub.entity_view("ha_sensor_t").is_none());
    task.abort();
}

#[tokio::test]
async fn a_dropped_link_goes_offline_and_comes_back() {
    let ha = FakeHa::start(world()).await;
    let (hub, seen_) = hub_with(&config(&ha.url, TOKEN));
    let task = spawn_with(&hub, timing());
    seen(&seen_, BRIDGE, "online").await;
    ha.send(Push::Close);
    seen(&seen_, BRIDGE, "offline").await;
    assert_eq!(
        hub.entity_view("ha_light_k").unwrap().state.availability,
        Availability::Offline
    );
    tokio::time::timeout(Duration::from_secs(5), async {
        while count(&seen_, BRIDGE, "online") < 2 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the bridge reconnects");
    assert_eq!(
        hub.entity_view("ha_light_k").unwrap().state.availability,
        Availability::Online
    );
    assert_eq!(*ha.connections.lock().unwrap(), 2);
    task.abort();
}

#[tokio::test]
async fn publishes_lost_while_the_broker_is_away_go_out_when_it_is_back() {
    let mut ha = FakeHa::start(world()).await;
    let (hub, seen_) = hub_with(&config(&ha.url, TOKEN));
    let task = spawn_with(&hub, timing());
    seen(&seen_, BRIDGE, "online").await;

    // The broker goes away; the link to HA stays up and keeps reporting.
    hub.set_connection(ConnectionStatus::Offline {
        reason: "test".to_owned(),
    });
    ha.event(
        "state_changed",
        json!({"entity_id": "light.k", "new_state": light("on", Some(100))}),
    );
    ha.event(
        "state_changed",
        json!({"entity_id": "sensor.t", "new_state": null}),
    );
    // Two pings later the bridge has read both events.
    while ha.frames.try_recv().is_ok() {}
    ha.frame("ping").await;
    ha.frame("ping").await;
    let on = r#"{"brightness":100,"state":"ON"}"#;
    assert_eq!(count(&seen_, "nidoo/ha/ha_light_k/state", on), 0);
    assert_eq!(count(&seen_, "nidoo/sensor/ha/ha_sensor_t/config", ""), 0);

    hub.set_connection(ConnectionStatus::Online);
    seen(&seen_, "nidoo/ha/ha_light_k/state", on).await;
    seen(&seen_, "nidoo/sensor/ha/ha_sensor_t/config", "").await;
    assert_eq!(*ha.connections.lock().unwrap(), 1);
    task.abort();
}

#[tokio::test]
async fn a_refused_token_is_not_retried_at_once() {
    let ha = FakeHa::start(world()).await;
    let (hub, seen_) = hub_with(&config(&ha.url, "wrong-token"));
    let task = spawn_with(&hub, timing());
    seen(&seen_, BRIDGE, "offline").await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(*ha.connections.lock().unwrap(), 1);
    assert!(hub.entity_view("ha_light_k").is_none());
    task.abort();
}

#[tokio::test]
async fn an_entity_left_from_an_earlier_run_is_cleared() {
    let ha = FakeHa::start(world()).await;
    let (hub, seen_) = hub_with(&config(&ha.url, TOKEN));
    // A retained config from an earlier run, for an entity HA no longer has.
    let gone = nidoo_ha::protocol::HaState::from_value(
        &json!({"entity_id": "light.gone", "state": "on", "attributes": {}}),
    )
    .unwrap();
    let d = nidoo_ha::translate::discovery("nidoo", &gone, &Default::default()).unwrap();
    let topic = nidoo_ha::translate::config_topic("nidoo", d.component, &d.object_id);
    hub.ingest_message(&topic, d.config.to_string().as_bytes(), true);
    assert!(hub.entity_view("ha_light_gone").is_some());

    let task = spawn_with(&hub, timing());
    seen(&seen_, BRIDGE, "online").await;
    seen(&seen_, &topic, "").await;
    assert!(hub.entity_view("ha_light_gone").is_none());
    task.abort();
}

#[tokio::test]
async fn with_the_bridge_off_its_retained_topics_are_cleared() {
    let (hub, seen_) = hub_with(&Config::default());
    assert!(hub.start_homeassistant().is_none());
    let config = json!({"unique_id": "ha_light_k", "state_topic": "nidoo/ha/ha_light_k/state",
                        "command_topic": "nidoo/ha/ha_light_k/set"})
    .to_string();
    hub.ingest_message("nidoo/light/ha/ha_light_k/config", config.as_bytes(), true);
    hub.ingest_message("nidoo/ha/ha_light_k/state", b"ON", true);
    hub.ingest_message("nidoo/ha/bridge/availability", b"online", true);
    // Another bridge's node and an empty (already cleared) payload are left alone.
    let other = json!({"unique_id": "other_x", "state_topic": "other/x/state",
                       "command_topic": "other/x/set"})
    .to_string();
    hub.ingest_message("nidoo/light/other/x/config", other.as_bytes(), true);
    hub.ingest_message("nidoo/light/ha/ha_light_z/config", b"", true);
    seen(&seen_, "nidoo/light/ha/ha_light_k/config", "").await;
    seen(&seen_, "nidoo/ha/ha_light_k/state", "").await;
    seen(&seen_, "nidoo/ha/bridge/availability", "").await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let cleared: Vec<String> = seen_
        .lock()
        .unwrap()
        .iter()
        .filter(|p| p.payload.is_empty())
        .map(|p| p.topic.clone())
        .collect();
    assert!(!cleared.contains(&"nidoo/light/other/x/config".to_owned()));
    assert!(hub.entity_view("ha_light_k").is_none());
    assert!(hub.entity_view("other_x").is_some());
}

#[tokio::test]
async fn the_socket_is_read_while_the_broker_is_slow() {
    let mut ha = FakeHa::start(world()).await;
    let (hub, seen_, stalled) = hub_gated(&config(&ha.url, TOKEN));
    let task = spawn_with(&hub, timing());
    seen(&seen_, BRIDGE, "online").await;

    // The broker stops taking publishes while HA sends a burst: far more than half the
    // hub's queue, so each publish past that waits.
    stalled.store(true, Ordering::SeqCst);
    for i in 0..60 {
        let word = if i % 2 == 1 { "on" } else { "off" };
        ha.event(
            "state_changed",
            json!({"entity_id": "light.k", "new_state": light(word, Some(i + 1))}),
        );
    }
    while ha.frames.try_recv().is_ok() {}
    // Pings keep going out and their pongs are read: the link stays up past the pong timeout.
    tokio::time::timeout(Duration::from_secs(2), async {
        for _ in 0..4 {
            ha.frame("ping").await;
        }
    })
    .await
    .expect("the bridge keeps pinging while the publishes wait");
    tokio::time::sleep(timing().pong + Duration::from_millis(500)).await;
    assert_eq!(*ha.connections.lock().unwrap(), 1);

    // The broker is back: the last state goes out.
    stalled.store(false, Ordering::SeqCst);
    seen(
        &seen_,
        "nidoo/ha/ha_light_k/state",
        r#"{"brightness":60,"state":"ON"}"#,
    )
    .await;
    assert_eq!(count(&seen_, BRIDGE, "offline"), 0);
    assert_eq!(*ha.connections.lock().unwrap(), 1);
    task.abort();
}

#[tokio::test]
async fn a_just_created_mqtt_entity_is_never_bridged() {
    let ha = FakeHa::start(world()).await;
    let (hub, seen_) = hub_with(&config(&ha.url, TOKEN));
    let task = spawn_with(&hub, timing());
    seen(&seen_, BRIDGE, "online").await;

    // HA creates two entities: one read from MQTT, one not. Each registry row comes before
    // its first state, as in HA; the bridge re-fetches the registries meanwhile.
    {
        let mut w = ha.world.lock().unwrap();
        let list = w.entities.as_array_mut().unwrap();
        list.push(json!({"entity_id": "switch.new_z2m", "platform": "mqtt"}));
        list.push(json!({"entity_id": "switch.new_plug", "platform": "shelly"}));
    }
    ha.event(
        "entity_registry_updated",
        json!({"action": "create", "entity_id": "switch.new_z2m"}),
    );
    ha.event(
        "entity_registry_updated",
        json!({"action": "create", "entity_id": "switch.new_plug"}),
    );
    for id in ["switch.new_z2m", "switch.new_plug"] {
        ha.event(
            "state_changed",
            json!({"entity_id": id, "new_state": {"entity_id": id, "state": "on", "attributes": {}}}),
        );
    }
    tokio::time::timeout(Duration::from_secs(5), async {
        while hub.entity_view("ha_switch_new_plug").map(|e| e.state.value)
            != Some(StateValue::OnOff(true))
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the new plug comes in with its state");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        seen_
            .lock()
            .unwrap()
            .iter()
            .all(|p| !p.topic.contains("ha_switch_new_z2m")),
        "HA's MQTT entity was bridged"
    );
    assert!(hub.entity_view("ha_switch_new_z2m").is_none());
    task.abort();
}

#[tokio::test]
async fn the_bridge_refuses_home_assistants_own_discovery_prefix() {
    let mut cfg = config("http://127.0.0.1:9", TOKEN);
    cfg.topics.discovery_prefixes = vec!["homeassistant".to_owned(), "nidoo".to_owned()];
    let (hub, seen_) = hub_with(&cfg);
    // HA's MQTT integration would copy every bridged entity back into HA.
    assert!(hub.start_homeassistant().is_none());
    // What an earlier run left there is cleared, as with the bridge off.
    let config =
        json!({"unique_id": "ha_light_k", "state_topic": "homeassistant/ha/ha_light_k/state",
                        "command_topic": "homeassistant/ha/ha_light_k/set"})
        .to_string();
    hub.ingest_message(
        "homeassistant/light/ha/ha_light_k/config",
        config.as_bytes(),
        true,
    );
    seen(&seen_, "homeassistant/light/ha/ha_light_k/config", "").await;
    assert!(hub.entity_view("ha_light_k").is_none());
}
