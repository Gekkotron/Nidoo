//! What the bridge has published, and what to publish next: a pure state machine the link
//! task feeds with HA's states and registries.

use std::collections::{BTreeMap, HashMap, HashSet};

use nidoo_core::command::Publish;
use nidoo_ha::filter::Filter;
use nidoo_ha::protocol::HaState;
use nidoo_ha::registry::Registries;
use nidoo_ha::translate::{self, Discovery};
use serde_json::{Map, Value};

/// Every state suffix a translation may publish, cleared with the config.
const SUFFIXES: [&str; 9] = [
    "state",
    "position",
    "mode",
    "temperature",
    "current_temperature",
    "action",
    "percentage",
    "preset",
    "availability",
];

/// The attributes a discovery config is built from. Some come and go with the state
/// (`hvac_action`, a media player's `supported_features`, nearly all of them while the entity
/// is unavailable), so the mirror keeps the last value of each: a plain state change then
/// never republishes the config, and controls do not appear and disappear. Features add up.
const CAPABILITIES: [&str; 15] = [
    "supported_features",
    "supported_color_modes",
    "min_color_temp_kelvin",
    "max_color_temp_kelvin",
    "effect_list",
    "hvac_modes",
    "hvac_action",
    "min_temp",
    "max_temp",
    "target_temp_step",
    "preset_modes",
    "fan_speed_list",
    "device_class",
    "unit_of_measurement",
    "state_class",
];

/// A bridged entity: its HA id and its Nidoo component.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Bridged {
    entity_id: String,
    component: &'static str,
}

/// The bridge's memory for one hub run.
pub struct Mirror {
    prefix: String,
    filter: Filter,
    registries: Registries,
    /// Every HA state seen, bridged or not, by entity id.
    states: HashMap<String, HaState>,
    /// The last value of each of the [`CAPABILITIES`] seen, by entity id.
    capabilities: HashMap<String, Map<String, Value>>,
    /// The configs published on this run, by config topic: an unchanged one is not sent again.
    configs: HashMap<String, String>,
    /// The entities bridged now, by object id.
    objects: BTreeMap<String, Bridged>,
    /// The publishes the broker did not take, by topic, each with its place in the order:
    /// only the latest per topic is kept, and sent again once the broker takes publishes.
    unsent: HashMap<String, (u64, Publish)>,
    /// The place of the next unsent publish.
    next_unsent: u64,
}

fn retained(topic: String, payload: String) -> Publish {
    Publish {
        topic,
        payload,
        retain: true,
        qos: 1,
    }
}

impl Mirror {
    pub fn new(prefix: &str, filter: Filter) -> Mirror {
        Mirror {
            prefix: prefix.to_owned(),
            filter,
            registries: Registries::default(),
            states: HashMap::new(),
            capabilities: HashMap::new(),
            configs: HashMap::new(),
            objects: BTreeMap::new(),
            unsent: HashMap::new(),
            next_unsent: 0,
        }
    }

    /// The bridge is up.
    pub fn online(&self) -> Publish {
        retained(
            translate::bridge_availability_topic(&self.prefix),
            "online".to_owned(),
        )
    }

    /// The link is down: every HA entity goes offline with it.
    pub fn offline(&self) -> Publish {
        retained(
            translate::bridge_availability_topic(&self.prefix),
            "offline".to_owned(),
        )
    }

    /// Whether HA's entity registry, as last read, has a row for `entity_id`.
    pub fn has_registry_row(&self, entity_id: &str) -> bool {
        self.registries.entities.contains_key(entity_id)
    }

    /// The HA entity id published as `object_id`, while it is bridged.
    pub fn entity_of(&self, object_id: &str) -> Option<String> {
        self.objects.get(object_id).map(|b| b.entity_id.clone())
    }

    /// A publish of `topic` went out: an older one still waiting is out of date.
    pub fn sent(&mut self, topic: &str) {
        self.unsent.remove(topic);
    }

    /// `publish` did not go out (the broker is away or its queue is full): it is kept, in
    /// place of an older one on its topic, for [`Mirror::retry`].
    pub fn failed(&mut self, publish: Publish) {
        self.next_unsent += 1;
        self.unsent
            .insert(publish.topic.clone(), (self.next_unsent, publish));
    }

    /// Whether a publish is waiting to be sent again.
    pub fn has_unsent(&self) -> bool {
        !self.unsent.is_empty()
    }

    /// The publishes that did not go out, in their order, to send again; the caller reports
    /// each one back with [`Mirror::sent`] or [`Mirror::failed`]. An entity whose config is
    /// among them gets its state again after it, as a state may have gone out ahead of it.
    pub fn retry(&mut self) -> Vec<Publish> {
        let mut waiting: Vec<(u64, Publish)> = self.unsent.drain().map(|(_, v)| v).collect();
        waiting.sort_by_key(|(place, _)| *place);
        let mut out: Vec<Publish> = waiting.into_iter().map(|(_, p)| p).collect();
        let configs: HashSet<&str> = out
            .iter()
            .filter(|p| !p.payload.is_empty())
            .map(|p| p.topic.as_str())
            .collect();
        let late: Vec<String> = self
            .objects
            .iter()
            .filter(|(object_id, b)| {
                let topic = translate::config_topic(&self.prefix, b.component, object_id);
                configs.contains(topic.as_str())
            })
            .map(|(_, b)| b.entity_id.clone())
            .collect();
        for id in late {
            self.state_of(&id, &mut out);
        }
        out
    }

    /// The discovery of `entity_id` when it is bridged now, from its state with the
    /// capabilities it has shown.
    fn wanted(&self, entity_id: &str) -> Option<Discovery> {
        let state = self.states.get(entity_id)?;
        if !self
            .filter
            .bridged(entity_id, self.registries.entities.get(entity_id))
        {
            return None;
        }
        translate::discovery(&self.prefix, &self.shown(state), &self.registries)
    }

    /// `state` with the [`CAPABILITIES`] its entity has shown: what discovery is built from.
    fn shown(&self, state: &HaState) -> HaState {
        let mut state = state.clone();
        if let Some(capabilities) = self.capabilities.get(&state.entity_id) {
            for (key, value) in capabilities {
                state.attributes.insert(key.clone(), value.clone());
            }
        }
        state
    }

    /// Stores `state`, and keeps the [`CAPABILITIES`] it shows.
    fn store(&mut self, state: HaState) {
        let kept = self
            .capabilities
            .entry(state.entity_id.clone())
            .or_default();
        for key in CAPABILITIES {
            let Some(value) = state.attributes.get(key).filter(|v| !v.is_null()) else {
                continue;
            };
            let value = match (key, kept.get(key).and_then(Value::as_u64), value.as_u64()) {
                ("supported_features", Some(old), Some(new)) => Value::from(old | new),
                _ => value.clone(),
            };
            kept.insert(key.to_owned(), value);
        }
        self.states.insert(state.entity_id.clone(), state);
    }

    /// Brings one entity's config in line: published when new or changed, cleared when it is
    /// no longer bridged.
    fn sync_one(&mut self, entity_id: &str, out: &mut Vec<Publish>) {
        let object_id = translate::object_id(entity_id);
        match self.wanted(entity_id) {
            Some(d) => {
                let topic = translate::config_topic(&self.prefix, d.component, &d.object_id);
                let json = d.config.to_string();
                if self.configs.get(&topic) != Some(&json) {
                    self.configs.insert(topic.clone(), json.clone());
                    out.push(retained(topic, json));
                }
                self.objects.insert(
                    object_id,
                    Bridged {
                        entity_id: entity_id.to_owned(),
                        component: d.component,
                    },
                );
            }
            None => {
                if let Some(gone) = self.objects.remove(&object_id) {
                    self.clear(gone.component, &object_id, out);
                }
            }
        }
    }

    /// Removes an entity from Nidoo: an empty retained config, then its retained states.
    fn clear(&mut self, component: &str, object_id: &str, out: &mut Vec<Publish>) {
        let topic = translate::config_topic(&self.prefix, component, object_id);
        self.configs.remove(&topic);
        out.push(retained(topic, String::new()));
        for suffix in SUFFIXES {
            out.push(retained(
                translate::state_topic(&self.prefix, object_id, suffix),
                String::new(),
            ));
        }
    }

    /// The state and availability publishes of a bridged entity.
    fn state_of(&self, entity_id: &str, out: &mut Vec<Publish>) {
        let object_id = translate::object_id(entity_id);
        let (Some(state), true) = (
            self.states.get(entity_id),
            self.objects.contains_key(&object_id),
        ) else {
            return;
        };
        for (suffix, payload) in translate::states_with(state, &self.shown(state)) {
            out.push(retained(
                translate::state_topic(&self.prefix, &object_id, suffix),
                payload,
            ));
        }
        let word = if translate::available(state) {
            "online"
        } else {
            "offline"
        };
        out.push(retained(
            translate::availability_topic(&self.prefix, &object_id),
            word.to_owned(),
        ));
    }

    /// The full picture after a (re)connect. `existing` lists the HA entities the hub holds
    /// (component, object id), from this run or an earlier one: those no longer bridged are
    /// cleared. Ends with the bridge `online`.
    pub fn load(
        &mut self,
        registries: Registries,
        states: Vec<HaState>,
        existing: &[(String, String)],
    ) -> Vec<Publish> {
        self.registries = registries;
        self.states.clear();
        for state in states {
            self.store(state);
        }
        // Capabilities outlive a reconnect, but not the entity.
        let states = &self.states;
        self.capabilities.retain(|id, _| states.contains_key(id));
        let mut out = Vec::new();
        self.sync_all(&mut out);
        let ids: Vec<String> = self.objects.values().map(|b| b.entity_id.clone()).collect();
        for id in &ids {
            self.state_of(id, &mut out);
        }
        for (component, object_id) in existing {
            if !self.objects.contains_key(object_id) {
                self.clear(component, object_id, &mut out);
            }
        }
        out.push(self.online());
        out
    }

    fn sync_all(&mut self, out: &mut Vec<Publish>) {
        let mut ids: Vec<String> = self.states.keys().cloned().collect();
        ids.extend(self.objects.values().map(|b| b.entity_id.clone()));
        ids.sort();
        ids.dedup();
        for id in ids {
            self.sync_one(&id, out);
        }
    }

    /// A `state_changed` event's `data`.
    pub fn on_state(&mut self, data: &Value) -> Vec<Publish> {
        let mut out = Vec::new();
        let Some(entity_id) = data.get("entity_id").and_then(Value::as_str) else {
            return out;
        };
        match data.get("new_state").and_then(HaState::from_value) {
            Some(state) => self.store(state),
            None => {
                self.states.remove(entity_id);
                self.capabilities.remove(entity_id);
            }
        }
        self.sync_one(entity_id, &mut out);
        self.state_of(entity_id, &mut out);
        out
    }

    /// New registries: names, rooms and the disabled, hidden or MQTT marks may have changed.
    pub fn on_registries(&mut self, registries: Registries) -> Vec<Publish> {
        self.registries = registries;
        let before: Vec<String> = self.objects.keys().cloned().collect();
        let mut out = Vec::new();
        self.sync_all(&mut out);
        // An entity that just became bridged needs its state too.
        let fresh: Vec<String> = self
            .objects
            .iter()
            .filter(|(o, _)| !before.contains(o))
            .map(|(_, b)| b.entity_id.clone())
            .collect();
        for id in fresh {
            self.state_of(&id, &mut out);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state(id: &str, word: &str) -> HaState {
        HaState::from_value(&json!({"entity_id": id, "state": word, "attributes": {}})).unwrap()
    }

    fn topics(out: &[Publish]) -> Vec<(&str, &str)> {
        out.iter()
            .map(|p| (p.topic.as_str(), p.payload.as_str()))
            .collect()
    }

    fn mirror() -> Mirror {
        Mirror::new("nidoo", Filter::default())
    }

    #[test]
    fn load_publishes_config_then_state_then_online() {
        let mut m = mirror();
        let out = m.load(
            Registries::default(),
            vec![
                state("switch.plug", "on"),
                state("water_heater.tank", "eco"),
            ],
            &[],
        );
        let t = topics(&out);
        assert_eq!(t[0].0, "nidoo/switch/ha/ha_switch_plug/config");
        assert_eq!(
            &t[1..],
            [
                ("nidoo/ha/ha_switch_plug/state", "ON"),
                ("nidoo/ha/ha_switch_plug/availability", "online"),
                ("nidoo/ha/bridge/availability", "online"),
            ]
        );
        assert!(out.iter().all(|p| p.retain));
        assert_eq!(
            m.entity_of("ha_switch_plug").as_deref(),
            Some("switch.plug")
        );
        assert_eq!(m.entity_of("ha_water_heater_tank"), None);
    }

    /// A climate that drops preset support while off: HA omits `preset_modes` and
    /// `preset_mode`, the config keeps its preset topic, so the retained preset is cleared.
    #[test]
    fn a_climate_that_drops_preset_support_clears_its_preset() {
        let mut m = mirror();
        let climate = |word: &str, attributes: Value| {
            HaState::from_value(&json!({"entity_id": "climate.living", "state": word,
                                        "attributes": attributes}))
            .unwrap()
        };
        let out = m.load(
            Registries::default(),
            vec![climate(
                "heat",
                json!({"supported_features": 17, "preset_modes": ["away", "eco"],
                       "preset_mode": "eco"}),
            )],
            &[],
        );
        assert!(topics(&out).contains(&("nidoo/ha/ha_climate_living/preset", "eco")));
        let out = m.on_state(&json!({
            "entity_id": "climate.living",
            "new_state": {"entity_id": "climate.living", "state": "off",
                          "attributes": {"supported_features": 1}}
        }));
        let t = topics(&out);
        assert!(t.contains(&("nidoo/ha/ha_climate_living/preset", "None")));
        assert!(!t.iter().any(|(topic, _)| topic.ends_with("/config")));
    }

    #[test]
    fn a_second_load_skips_unchanged_configs() {
        let mut m = mirror();
        m.load(Registries::default(), vec![state("switch.plug", "on")], &[]);
        let out = m.load(
            Registries::default(),
            vec![state("switch.plug", "off")],
            &[],
        );
        assert_eq!(
            topics(&out),
            [
                ("nidoo/ha/ha_switch_plug/state", "OFF"),
                ("nidoo/ha/ha_switch_plug/availability", "online"),
                ("nidoo/ha/bridge/availability", "online"),
            ]
        );
    }

    #[test]
    fn unsent_publishes_are_retried_in_order_latest_per_topic() {
        let mut m = mirror();
        // The broker is away for the whole load: config, state, availability, bridge online.
        for p in m.load(Registries::default(), vec![state("switch.plug", "on")], &[]) {
            m.failed(p);
        }
        // A change during the outage replaces the waiting state.
        for p in m.on_state(&json!({
            "entity_id": "switch.plug",
            "new_state": {"entity_id": "switch.plug", "state": "off", "attributes": {}}
        })) {
            m.failed(p);
        }
        assert!(m.has_unsent());
        let out = m.retry();
        assert!(!m.has_unsent());
        let t = topics(&out);
        assert_eq!(t[0].0, "nidoo/switch/ha/ha_switch_plug/config");
        assert_eq!(
            &t[1..4],
            [
                ("nidoo/ha/bridge/availability", "online"),
                ("nidoo/ha/ha_switch_plug/state", "OFF"),
                ("nidoo/ha/ha_switch_plug/availability", "online"),
            ]
        );
        assert!(!t.contains(&("nidoo/ha/ha_switch_plug/state", "ON")));
    }

    #[test]
    fn a_later_publish_that_went_out_drops_the_waiting_one() {
        let mut m = mirror();
        m.load(Registries::default(), vec![state("switch.plug", "on")], &[]);
        for p in m.on_state(&json!({"entity_id": "switch.plug", "new_state": null})) {
            m.failed(p);
        }
        // The lost clear is still owed after the entity left the mirror.
        assert_eq!(m.entity_of("ha_switch_plug"), None);
        let out = m.retry();
        assert_eq!(
            topics(&out)[0],
            ("nidoo/switch/ha/ha_switch_plug/config", "")
        );
        assert_eq!(out.len(), 1 + SUFFIXES.len());
        for p in out {
            m.failed(p);
        }
        // The entity comes back and its publishes go out: only the other clears still wait.
        for p in m.on_state(&json!({
            "entity_id": "switch.plug",
            "new_state": {"entity_id": "switch.plug", "state": "on", "attributes": {}}
        })) {
            m.sent(&p.topic);
        }
        let t: Vec<String> = m.retry().into_iter().map(|p| p.topic).collect();
        assert_eq!(t.len(), SUFFIXES.len() - 2);
        assert!(!t.contains(&"nidoo/switch/ha/ha_switch_plug/config".to_owned()));
        assert!(!t.contains(&"nidoo/ha/ha_switch_plug/state".to_owned()));
    }

    #[test]
    fn stale_entities_from_an_earlier_run_are_cleared() {
        let mut m = mirror();
        let existing = vec![
            ("switch".to_owned(), "ha_switch_plug".to_owned()),
            ("light".to_owned(), "ha_light_gone".to_owned()),
        ];
        let out = m.load(
            Registries::default(),
            vec![state("switch.plug", "on")],
            &existing,
        );
        let t = topics(&out);
        assert!(t.contains(&("nidoo/light/ha/ha_light_gone/config", "")));
        assert!(t.contains(&("nidoo/ha/ha_light_gone/state", "")));
        assert!(t.contains(&("nidoo/ha/ha_light_gone/availability", "")));
        assert!(!t.contains(&("nidoo/switch/ha/ha_switch_plug/config", "")));
    }

    #[test]
    fn a_state_change_republishes_state_and_availability() {
        let mut m = mirror();
        m.load(Registries::default(), vec![state("switch.plug", "on")], &[]);
        let out = m.on_state(&json!({
            "entity_id": "switch.plug",
            "new_state": {"entity_id": "switch.plug", "state": "unavailable", "attributes": {}}
        }));
        assert_eq!(
            topics(&out),
            [("nidoo/ha/ha_switch_plug/availability", "offline")]
        );
        let out = m.on_state(&json!({
            "entity_id": "switch.plug",
            "new_state": {"entity_id": "switch.plug", "state": "off", "attributes": {}}
        }));
        assert_eq!(
            topics(&out),
            [
                ("nidoo/ha/ha_switch_plug/state", "OFF"),
                ("nidoo/ha/ha_switch_plug/availability", "online"),
            ]
        );
    }

    #[test]
    fn a_new_entity_publishes_its_config_first() {
        let mut m = mirror();
        m.load(Registries::default(), vec![], &[]);
        let out = m.on_state(&json!({
            "entity_id": "light.k",
            "new_state": {"entity_id": "light.k", "state": "off", "attributes": {}}
        }));
        assert_eq!(out[0].topic, "nidoo/light/ha/ha_light_k/config");
        assert_eq!(out[1].topic, "nidoo/ha/ha_light_k/state");
    }

    #[test]
    fn a_removed_entity_is_cleared() {
        let mut m = mirror();
        m.load(Registries::default(), vec![state("switch.plug", "on")], &[]);
        let out = m.on_state(&json!({"entity_id": "switch.plug", "new_state": null}));
        let t = topics(&out);
        assert_eq!(t[0], ("nidoo/switch/ha/ha_switch_plug/config", ""));
        assert_eq!(t.len(), 1 + SUFFIXES.len());
        assert_eq!(m.entity_of("ha_switch_plug"), None);
    }

    #[test]
    fn filtered_entities_publish_nothing() {
        let mut m = Mirror::new(
            "nidoo",
            Filter {
                include: vec![],
                exclude: vec!["switch.*".into()],
            },
        );
        m.load(Registries::default(), vec![], &[]);
        let out = m.on_state(&json!({
            "entity_id": "switch.plug",
            "new_state": {"entity_id": "switch.plug", "state": "on", "attributes": {}}
        }));
        assert!(out.is_empty());
    }

    #[test]
    fn registries_rename_and_disable() {
        let mut m = mirror();
        m.load(Registries::default(), vec![state("switch.plug", "on")], &[]);
        let renamed = Registries::from_lists(
            &json!([{"entity_id": "switch.plug", "name": "Coffee"}]),
            &json!([]),
            &json!([]),
        );
        let out = m.on_registries(renamed);
        assert_eq!(out.len(), 1);
        assert!(out[0].payload.contains("Coffee"));
        let disabled = Registries::from_lists(
            &json!([{"entity_id": "switch.plug", "disabled_by": "user"}]),
            &json!([]),
            &json!([]),
        );
        let out = m.on_registries(disabled);
        assert_eq!(out[0].topic, "nidoo/switch/ha/ha_switch_plug/config");
        assert_eq!(out[0].payload, "");
        // Enabled again: its config and its state come back.
        let out = m.on_registries(Registries::default());
        let t = topics(&out);
        assert_eq!(t[0].0, "nidoo/switch/ha/ha_switch_plug/config");
        assert!(t.contains(&("nidoo/ha/ha_switch_plug/state", "ON")));
    }

    fn configs(out: &[Publish]) -> Vec<&Publish> {
        out.iter()
            .filter(|p| p.topic.ends_with("/config"))
            .collect()
    }

    #[test]
    fn a_plain_state_change_keeps_the_config() {
        let mut m = mirror();
        m.load(Registries::default(), vec![], &[]);
        let climate = |word: &str, action: Value| {
            json!({"entity_id": "climate.h", "new_state": {"entity_id": "climate.h",
                   "state": word, "attributes": {"hvac_modes": ["off", "heat"],
                                                 "hvac_action": action}}})
        };
        let out = m.on_state(&climate("heat", json!("heating")));
        assert_eq!(configs(&out).len(), 1);
        assert!(configs(&out)[0].payload.contains("action_topic"));
        // HA drops `hvac_action` when the heating is off: the action topic stays.
        let out = m.on_state(&climate("off", Value::Null));
        assert!(configs(&out).is_empty(), "{:?}", topics(&out));

        let player = |word: &str, attributes: Value| {
            json!({"entity_id": "media_player.tv", "new_state": {"entity_id": "media_player.tv",
                   "state": word, "attributes": attributes}})
        };
        let out = m.on_state(&player("playing", json!({"supported_features": 16384 | 1})));
        assert!(configs(&out)[0].payload.contains(r#"["play","pause"]"#));
        // Fewer features while off, none while unavailable: the controls stay.
        for (word, attributes) in [
            ("off", json!({"supported_features": 0})),
            ("unavailable", json!({})),
            ("playing", json!({"supported_features": 16384 | 1})),
        ] {
            let out = m.on_state(&player(word, attributes));
            assert!(configs(&out).is_empty(), "{word}: {:?}", topics(&out));
        }
        // A feature that shows up is added.
        let out = m.on_state(&player("playing", json!({"supported_features": 32})));
        assert!(
            configs(&out)[0]
                .payload
                .contains(r#"["play","pause","next"]"#)
        );
        // Gone from HA, then back with less: it starts over.
        m.on_state(&json!({"entity_id": "media_player.tv", "new_state": null}));
        let out = m.on_state(&player("playing", json!({"supported_features": 1})));
        assert!(configs(&out)[0].payload.contains(r#"["pause"]"#));
    }

    #[test]
    fn a_vacuum_keeps_its_fan_speed_control_while_unavailable() {
        let mut m = mirror();
        let vacuum = |word: &str, attributes: Value| {
            json!({"entity_id": "vacuum.robot",
                   "new_state": {"entity_id": "vacuum.robot", "state": word,
                                 "attributes": attributes}})
        };
        m.on_state(&vacuum(
            "docked",
            json!({"supported_features": 8192 | 32, "fan_speed_list": ["quiet"]}),
        ));
        let out = m.on_state(&vacuum("unavailable", json!({})));
        assert!(configs(&out).is_empty(), "{:?}", topics(&out));
    }
}
