//! The rows of HA's entity, device and area registries the bridge reads: names, rooms and
//! whether an entity is disabled, hidden or comes from MQTT.

use std::collections::HashMap;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// One row of `config/entity_registry/list`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct EntityRow {
    pub entity_id: String,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default)]
    pub area_id: Option<String>,
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub disabled_by: Option<String>,
    #[serde(default)]
    pub hidden_by: Option<String>,
    /// The name the user gave the entity.
    #[serde(default)]
    pub name: Option<String>,
    /// The name the integration gave it.
    #[serde(default)]
    pub original_name: Option<String>,
    #[serde(default)]
    pub entity_category: Option<String>,
}

/// One row of `config/device_registry/list`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct DeviceRow {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub name_by_user: Option<String>,
    #[serde(default)]
    pub area_id: Option<String>,
    #[serde(default)]
    pub manufacturer: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub sw_version: Option<String>,
}

impl DeviceRow {
    /// The name the user gave it, else the integration's; `None` when both are empty.
    pub fn display_name(&self) -> Option<&str> {
        [&self.name_by_user, &self.name]
            .into_iter()
            .flatten()
            .map(|n| n.trim())
            .find(|n| !n.is_empty())
    }
}

/// One row of `config/area_registry/list`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct AreaRow {
    pub area_id: String,
    pub name: String,
}

/// The three registries, keyed by entity id, device id and area id.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Registries {
    pub entities: HashMap<String, EntityRow>,
    pub devices: HashMap<String, DeviceRow>,
    pub areas: HashMap<String, AreaRow>,
}

fn rows<T: DeserializeOwned>(list: &Value) -> Vec<T> {
    list.as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| serde_json::from_value(item.clone()).ok())
                .collect()
        })
        .unwrap_or_default()
}

impl Registries {
    /// Builds the maps from the three list results; a row that does not read is skipped.
    pub fn from_lists(entities: &Value, devices: &Value, areas: &Value) -> Registries {
        Registries {
            entities: rows::<EntityRow>(entities)
                .into_iter()
                .map(|r| (r.entity_id.clone(), r))
                .collect(),
            devices: rows::<DeviceRow>(devices)
                .into_iter()
                .map(|r| (r.id.clone(), r))
                .collect(),
            areas: rows::<AreaRow>(areas)
                .into_iter()
                .map(|r| (r.area_id.clone(), r))
                .collect(),
        }
    }

    /// The entity's device, when it has one the registry knows.
    pub fn device_of(&self, entity_id: &str) -> Option<&DeviceRow> {
        let id = self.entities.get(entity_id)?.device_id.as_ref()?;
        self.devices.get(id)
    }

    /// The room's name: the entity's own area, else its device's.
    pub fn area_name(&self, entity_id: &str) -> Option<&str> {
        let row = self.entities.get(entity_id)?;
        let area = row
            .area_id
            .as_ref()
            .or_else(|| self.device_of(entity_id)?.area_id.as_ref())?;
        self.areas.get(area).map(|a| a.name.as_str())
    }
}
