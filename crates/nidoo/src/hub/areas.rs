//! Overrides, areas and virtual entities.

use crate::virtual_entities as virtuals;
use nidoo_api::{AreaView, EntityView, OverridePatch, VirtualKind, VirtualSpec, area_views};
use nidoo_core::command::Publish;
use nidoo_core::model::{AreasDocument, PatchError, StateValue, UNASSIGNED_AREA, UiOverride};

use super::{Hub, HubError};

impl Hub {
    /// Patches the entity's override, publishes it retained and applies it locally so the
    /// returned view already reflects it (the broker's echo is then a no-op). The `area` is
    /// stored canonically: a declared name becomes its id, a blank string clears the field.
    pub async fn set_override(
        &self,
        id: &str,
        patch: &OverridePatch,
    ) -> Result<EntityView, HubError> {
        let (current, announced) = {
            let reg = self.read();
            let Some(entity) = reg.entity(id) else {
                return Err(HubError::UnknownEntity(id.to_owned()));
            };
            let announced = entity
                .capabilities
                .generic
                .as_ref()
                .map(|g| g.controls.clone())
                .unwrap_or_default();
            (reg.raw_override(id).cloned().unwrap_or_default(), announced)
        };
        let mut next = current.apply_patch(patch)?;
        if let Some(main) = next.main_control.as_deref()
            && main != "none"
            && !announced.iter().any(|c| c == main)
        {
            return Err(HubError::Patch(PatchError::InvalidValue {
                field: "mainControl".to_owned(),
                expected: "one of the entity's announced controls or \"none\"".to_owned(),
            }));
        }
        next.area = next
            .area
            .as_deref()
            .map(str::trim)
            .filter(|area| !area.is_empty())
            .map(|area| self.read().resolve_area(area));
        self.write_override(id, &next)
    }

    /// Removes the entity's override (an empty retained payload).
    pub async fn clear_override(&self, id: &str) -> Result<EntityView, HubError> {
        if self.read().entity(id).is_none() {
            return Err(HubError::UnknownEntity(id.to_owned()));
        }
        self.write_override(id, &UiOverride::default())
    }

    /// The declared areas document as last retained.
    pub fn areas_document(&self) -> AreasDocument {
        self.read().areas_document().clone()
    }

    /// Replaces the declared areas: publishes the document retained and applies it locally.
    pub async fn set_areas(&self, doc: AreasDocument) -> Result<Vec<AreaView>, HubError> {
        let topic = format!("{}/_areas", self.ui_prefix);
        let payload = doc.encode();
        self.publish(Publish {
            topic: topic.clone(),
            payload: payload.clone(),
            retain: true,
        })?;
        self.ingest(&topic, payload.as_bytes());
        Ok(area_views(&self.read()))
    }

    /// Publishes the entity type table retained on `<ui_prefix>/_types`, for the app.
    pub async fn publish_types(&self) -> Result<(), HubError> {
        self.publish(Publish {
            topic: format!("{}/_types", self.ui_prefix),
            payload: nidoo_core::types::table_json().to_owned(),
            retain: true,
        })
    }

    /// Renames area `id` in the declared document, the app's other fields kept; an implicit
    /// area (carried only by entities) becomes declared. `Unassigned` cannot be renamed.
    pub async fn rename_area(&self, id: &str, name: &str) -> Result<Vec<AreaView>, HubError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(HubError::Rejected(
                "an area name cannot be blank".to_owned(),
            ));
        }
        if id == UNASSIGNED_AREA {
            return Err(HubError::Rejected(
                "`Unassigned` cannot be renamed".to_owned(),
            ));
        }
        let mut doc = {
            let reg = self.read();
            if !reg.effective_areas().iter().any(|area| area.id == id) {
                return Err(HubError::UnknownArea(id.to_owned()));
            }
            reg.areas_document().clone()
        };
        doc.rename(id, name);
        self.set_areas(doc).await
    }

    /// Creates or replaces virtual entity `id`: publishes its discovery config retained and
    /// applies it locally. The initial state (`OFF`, the number's `min`, or `initial`) is
    /// published retained only when the entity did not exist, so redefining one keeps its
    /// state (a select whose state left its options goes back to its first option); a button
    /// has none. A changed kind clears the old config topic.
    pub async fn set_virtual(&self, id: &str, spec: VirtualSpec) -> Result<EntityView, HubError> {
        virtuals::validate_id(id).map_err(HubError::Rejected)?;
        let initial = virtuals::initial_state(&spec).map_err(HubError::Rejected)?;
        let unique_id = virtuals::unique_id(id);
        let previous = self
            .read()
            .entity(&unique_id)
            .map(|entity| entity.discovery_topic.clone());

        let config_topic = virtuals::config_topic(&self.discovery_prefix, spec.kind, id);
        let config = virtuals::build_config(&self.discovery_prefix, id, &spec).to_string();
        self.publish(Publish {
            topic: config_topic.clone(),
            payload: config.clone(),
            retain: true,
        })?;
        if let Some(old) = previous.as_deref().filter(|old| {
            *old != config_topic && virtuals::is_config_topic(&self.discovery_prefix, id, old)
        }) {
            self.publish(Publish {
                topic: old.to_owned(),
                payload: String::new(),
                retain: true,
            })?;
        }
        self.ingest(&config_topic, config.as_bytes());

        // A new entity gets its initial state; a redefined select whose current value fell
        // outside the new options goes back to the first option.
        let reset = match (&previous, &spec.options) {
            (None, _) => true,
            (Some(_), Some(options)) if spec.kind == VirtualKind::Select => !matches!(
                self.entity_view(&unique_id).map(|view| view.state.value),
                Some(StateValue::Text(current)) if options.contains(&current)
            ),
            _ => false,
        };
        let state = match (&previous, &spec.options) {
            (Some(_), Some(options)) if spec.kind == VirtualKind::Select => {
                options.first().cloned()
            }
            _ => initial,
        };
        if let (true, Some(state)) = (reset, state) {
            let topic = virtuals::state_topic(&self.discovery_prefix, id);
            self.publish(Publish {
                topic: topic.clone(),
                payload: state.clone(),
                retain: true,
            })?;
            self.ingest(&topic, state.as_bytes());
        }
        self.entity_view(&unique_id)
            .ok_or(HubError::UnknownEntity(unique_id))
    }

    /// Removes virtual entity `id`: an empty retained payload on its config topic and on its
    /// state topic, so the broker forgets both. Anything that is not a virtual entity is unknown.
    pub async fn delete_virtual(&self, id: &str) -> Result<(), HubError> {
        let unique_id = virtuals::unique_id(id);
        let config_topic = self
            .read()
            .entity(&unique_id)
            .map(|entity| entity.discovery_topic.clone())
            .filter(|topic| virtuals::is_config_topic(&self.discovery_prefix, id, topic))
            .ok_or(HubError::UnknownEntity(unique_id))?;
        self.publish(Publish {
            topic: config_topic.clone(),
            payload: String::new(),
            retain: true,
        })?;
        self.publish(Publish {
            topic: virtuals::state_topic(&self.discovery_prefix, id),
            payload: String::new(),
            retain: true,
        })?;
        self.ingest(&config_topic, b"");
        Ok(())
    }

    fn write_override(&self, id: &str, next: &UiOverride) -> Result<EntityView, HubError> {
        let topic = format!("{}/{id}", self.ui_prefix);
        let payload = if next.is_default() {
            String::new()
        } else {
            next.encode()
        };
        self.publish(Publish {
            topic: topic.clone(),
            payload: payload.clone(),
            retain: true,
        })?;
        self.ingest(&topic, payload.as_bytes());
        self.entity_view(id)
            .ok_or_else(|| HubError::UnknownEntity(id.to_owned()))
    }
}
