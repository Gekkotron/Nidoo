//! Overrides, areas and virtual entities.

use crate::virtual_entities as virtuals;
use std::collections::BTreeSet;

use nidoo_api::search::fold;
use nidoo_api::{AreaView, EntityView, OverridePatch, VirtualKind, VirtualSpec, area_views};
use nidoo_core::command::Publish;
use nidoo_core::model::{Area, AreasDocument, PatchError, StateValue, UNASSIGNED_AREA, UiOverride};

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
            qos: 1,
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
            qos: 1,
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

    /// Declares a new room named `name` (trimmed) with an id made from it, every other room
    /// kept, and returns its view. Refused when the name is blank, is `Unassigned`, or is
    /// already the name of a room (ignoring case and accents).
    pub async fn create_area(&self, name: &str) -> Result<AreaView, HubError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(HubError::Rejected("a room name cannot be blank".to_owned()));
        }
        let (mut doc, taken) = {
            let reg = self.read();
            let known = reg.effective_areas();
            let wanted = fold(name);
            if wanted == fold(UNASSIGNED_AREA)
                || known.iter().any(|area| fold(&area.name) == wanted)
            {
                return Err(HubError::Rejected(format!(
                    "a room named `{name}` already exists"
                )));
            }
            let taken: BTreeSet<String> = known.into_iter().map(|area| area.id).collect();
            (reg.areas_document().clone(), taken)
        };
        let id = area_id(name, &taken);
        doc.areas.push(Area {
            id: id.clone(),
            name: name.to_owned(),
            ..Area::default()
        });
        self.set_areas(doc)
            .await?
            .into_iter()
            .find(|area| area.id == id)
            .ok_or(HubError::UnknownArea(id))
    }

    /// Removes room `id` from the declared document, every other room kept. Refused for
    /// `Unassigned`, for an unknown room, and for a room that still holds an entity: those
    /// would fall back into a room nobody declared.
    pub async fn delete_area(&self, id: &str) -> Result<Vec<AreaView>, HubError> {
        if id == UNASSIGNED_AREA {
            return Err(HubError::Rejected(
                "`Unassigned` cannot be deleted".to_owned(),
            ));
        }
        let mut doc = {
            let reg = self.read();
            if !reg.effective_areas().iter().any(|area| area.id == id) {
                return Err(HubError::UnknownArea(id.to_owned()));
            }
            if reg.entities().any(|entity| entity.area == id) {
                return Err(HubError::Rejected(format!(
                    "room `{id}` still holds devices: move them out first"
                )));
            }
            reg.areas_document().clone()
        };
        doc.areas.retain(|area| area.id != id);
        self.set_areas(doc).await
    }

    /// Gives the rooms in `ids` the places 1, 2, 3… in that order; the declared rooms left out
    /// follow in their current order. A listed room only its entities carry becomes declared.
    /// Refused for
    /// an unknown room, `Unassigned` or an id listed twice.
    pub async fn reorder_areas(&self, ids: &[String]) -> Result<Vec<AreaView>, HubError> {
        let doc = {
            let reg = self.read();
            let known: Vec<Area> = reg
                .effective_areas()
                .into_iter()
                .filter(|area| area.id != UNASSIGNED_AREA)
                .collect();
            let mut seen = BTreeSet::new();
            for id in ids {
                if !known.iter().any(|area| &area.id == id) {
                    return Err(HubError::Rejected(format!("unknown room `{id}`")));
                }
                if !seen.insert(id.as_str()) {
                    return Err(HubError::Rejected(format!("room `{id}` is listed twice")));
                }
            }
            let mut doc = reg.areas_document().clone();
            let declared: BTreeSet<&str> = doc.areas.iter().map(|area| area.id.as_str()).collect();
            let rest: Vec<String> = known
                .iter()
                .filter(|area| {
                    !seen.contains(area.id.as_str()) && declared.contains(area.id.as_str())
                })
                .map(|area| area.id.clone())
                .collect();
            let ranked = ids
                .iter()
                .map(String::as_str)
                .chain(rest.iter().map(String::as_str));
            for (place, id) in ranked.enumerate() {
                let order = i32::try_from(place + 1).unwrap_or(i32::MAX);
                match doc.areas.iter_mut().find(|area| area.id == id) {
                    Some(area) => area.order = Some(order),
                    None => doc.areas.push(Area {
                        id: id.to_owned(),
                        name: id.to_owned(),
                        order: Some(order),
                        ..Area::default()
                    }),
                }
            }
            doc
        };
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
            qos: 1,
        })?;
        if let Some(old) = previous.as_deref().filter(|old| {
            *old != config_topic && virtuals::is_config_topic(&self.discovery_prefix, id, old)
        }) {
            self.publish(Publish {
                topic: old.to_owned(),
                payload: String::new(),
                retain: true,
                qos: 1,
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
                qos: 1,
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
            qos: 1,
        })?;
        self.publish(Publish {
            topic: virtuals::state_topic(&self.discovery_prefix, id),
            payload: String::new(),
            retain: true,
            qos: 1,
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
            qos: 1,
        })?;
        self.ingest(&topic, payload.as_bytes());
        self.entity_view(id)
            .ok_or_else(|| HubError::UnknownEntity(id.to_owned()))
    }
}

/// The longest id [`area_id`] makes.
const AREA_ID_MAX: usize = 48;

/// A room id from its name: lowercase, accents folded, whitespace, `-`, `.` and `'` as `_`
/// (never two in a row, none at either end), anything else outside `[a-z0-9_]` dropped, at most
/// 48 characters, `room` when nothing is left, then `_2`, `_3`, … on collision with `taken`.
pub(crate) fn area_id(name: &str, taken: &BTreeSet<String>) -> String {
    let mut slug = String::new();
    for c in fold(name).chars() {
        let c = match c {
            c if c.is_ascii_lowercase() || c.is_ascii_digit() => c,
            c if c == '_' || c == '-' || c == '.' || c == '\'' || c.is_whitespace() => '_',
            _ => continue,
        };
        if c == '_' && (slug.is_empty() || slug.ends_with('_')) {
            continue;
        }
        slug.push(c);
    }
    slug.truncate(AREA_ID_MAX);
    let slug = slug.trim_end_matches('_');
    let slug = if slug.is_empty() { "room" } else { slug };
    if !taken.contains(slug) {
        return slug.to_owned();
    }
    (2..)
        .map(|n| {
            let suffix = format!("_{n}");
            let mut base = slug.to_owned();
            base.truncate(AREA_ID_MAX - suffix.len());
            format!("{}{suffix}", base.trim_end_matches('_'))
        })
        .find(|candidate| !taken.contains(candidate))
        .unwrap_or_else(|| slug.to_owned())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::area_id;

    fn taken(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn area_id_folds_accents_and_joins_words() {
        let none = taken(&[]);
        assert_eq!(area_id("Salle de bain", &none), "salle_de_bain");
        assert_eq!(area_id("Chambre d'Élise", &none), "chambre_d_elise");
        assert_eq!(area_id("  Rez--de-chaussée. ", &none), "rez_de_chaussee");
        assert_eq!(area_id("Bureau 2", &none), "bureau_2");
    }

    #[test]
    fn area_id_falls_back_to_room() {
        assert_eq!(area_id("!!!", &taken(&[])), "room");
        assert_eq!(area_id("客厅", &taken(&["room"])), "room_2");
    }

    #[test]
    fn area_id_suffixes_on_collision_within_the_limit() {
        assert_eq!(
            area_id("Garage", &taken(&["garage", "garage_2"])),
            "garage_3"
        );
        let long = "a".repeat(60);
        assert_eq!(area_id(&long, &taken(&[])).len(), 48);
        let first = "a".repeat(48);
        let next = area_id(&long, &taken(&[first.as_str()]));
        assert_eq!(next.len(), 48);
        assert!(next.ends_with("_2"));
    }
}
