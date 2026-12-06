//! What the bridge has published, and what to publish next: a pure state machine the link
//! task feeds with HA's states and registries.

use std::collections::{BTreeMap, HashMap};

use nidoo_core::command::Publish;
use nidoo_ha::filter::Filter;
use nidoo_ha::protocol::HaState;
use nidoo_ha::registry::Registries;
use nidoo_ha::translate::{self, Discovery};
use serde_json::Value;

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
    /// The configs published on this run, by config topic: an unchanged one is not sent again.
    configs: HashMap<String, String>,
    /// The entities bridged now, by object id.
    objects: BTreeMap<String, Bridged>,
}

fn retained(topic: String, payload: String) -> Publish {
    Publish {
        topic,
        payload,
        retain: true,
    }
}

impl Mirror {
    pub fn new(prefix: &str, filter: Filter) -> Mirror {
        Mirror {
            prefix: prefix.to_owned(),
            filter,
            registries: Registries::default(),
            states: HashMap::new(),
            configs: HashMap::new(),
            objects: BTreeMap::new(),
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

    /// The HA entity id published as `object_id`, while it is bridged.
    pub fn entity_of(&self, object_id: &str) -> Option<String> {
        self.objects.get(object_id).map(|b| b.entity_id.clone())
    }

    /// A publish of `topic` did not go out: a config is sent again next time.
    pub fn forget(&mut self, topic: &str) {
        self.configs.remove(topic);
    }

    /// The discovery of `entity_id` when it is bridged now.
    fn wanted(&self, entity_id: &str) -> Option<Discovery> {
        let state = self.states.get(entity_id)?;
        if !self
            .filter
            .bridged(entity_id, self.registries.entities.get(entity_id))
        {
            return None;
        }
        translate::discovery(&self.prefix, state, &self.registries)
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
        for (suffix, payload) in translate::states(state) {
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
        self.states = states
            .into_iter()
            .map(|s| (s.entity_id.clone(), s))
            .collect();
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
            Some(state) => {
                self.states.insert(entity_id.to_owned(), state);
            }
            None => {
                self.states.remove(entity_id);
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
            vec![state("switch.plug", "on"), state("vacuum.robot", "docked")],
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
        assert_eq!(m.entity_of("ha_vacuum_robot"), None);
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
        // A forgotten config goes out again.
        m.forget("nidoo/switch/ha/ha_switch_plug/config");
        let out = m.load(
            Registries::default(),
            vec![state("switch.plug", "off")],
            &[],
        );
        assert_eq!(out[0].topic, "nidoo/switch/ha/ha_switch_plug/config");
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
}
