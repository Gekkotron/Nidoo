//! Groups: commands fanned out to members, group state and the one-off migrations.

use std::collections::BTreeSet;
use std::sync::MutexGuard;
use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::groups::{self, GroupStore};
use nidoo_api::{
    CommandResponse, EntityView, GroupMemberView, GroupSpec, GroupView, area_views, entity_views,
};
use nidoo_core::command::{Publish, map_command};
use nidoo_core::model::Command;
use tokio::sync::broadcast;

use crate::climate::ClimateHub;

use super::commands::{Sent, no_echo_expected};
use super::ingest::node_entity;
use super::{Hub, HubError, MigrationOutcome, ShutterMarkOutcome};

/// A message on a group's command topic that is a command: a JSON object with a `type`.
pub(super) fn parse_group_command(payload: &[u8]) -> Option<Command> {
    let value: serde_json::Value = serde_json::from_slice(payload).ok()?;
    value.get("type")?;
    serde_json::from_value(value).ok()
}

impl Hub {
    /// The present members of `spec`, as views.
    fn group_member_views(&self, spec: &GroupSpec) -> Vec<EntityView> {
        let reg = self.read();
        spec.members
            .iter()
            .filter_map(|member| {
                let entity = reg.entity(member)?;
                let state = reg.state(member).cloned().unwrap_or_default();
                Some(EntityView::from(entity, &state))
            })
            .collect()
    }

    /// Fans `cmd` out to the reachable members of group `id` and waits up to two seconds for
    /// each of them to report. The group's own state is not published here: it follows the
    /// members' echoes ([`Self::on_member_state_change`]). A member that never reports fails
    /// the command, and the clients are told.
    pub async fn on_group_command(&self, id: &str, cmd: Command) -> CommandResponse {
        match self.group_command_once(id, cmd, &mut BTreeSet::new()).await {
            Sent::Answered(response) => *response,
            Sent::NoEcho(reason) => self.no_echo(&groups::topics::unique_id(id), reason),
        }
    }

    /// One send of [`Self::on_group_command`]. Members that never report are a
    /// [`Sent::NoEcho`], which a caller may send again, and nobody is told yet.
    ///
    /// `confirmed` holds the members that reported on an earlier send of the same command:
    /// they are skipped, since a member already switched may stay silent the second time, and
    /// the members that report now are added. A send that finds every reachable member
    /// already confirmed is accepted.
    pub(super) async fn group_command_once(
        &self,
        id: &str,
        cmd: Command,
        confirmed: &mut BTreeSet<String>,
    ) -> Sent {
        let reject = |reason: String| {
            Sent::Answered(Box::new(CommandResponse {
                accepted: false,
                reason: Some(reason),
                state: None,
            }))
        };
        if !self.groups_enabled {
            return reject("groups disabled".to_owned());
        }
        let Some(spec) = self.group_store().get(id).cloned() else {
            return reject("unknown group".to_owned());
        };
        // Subscribed before publishing, so a fast echo cannot slip between the two.
        let mut seen = self.state_seen.subscribe();
        let members = self.group_member_views(&spec);
        let mut targeted = BTreeSet::new();
        // Targeted members that will never report this command (see [`no_echo_expected`]):
        // confirmed once published.
        let mut quiet = BTreeSet::new();
        let mut publishes = Vec::new();
        {
            let reg = self.read();
            for target in groups::fanout::targets(&spec, &members) {
                if confirmed.contains(&target) {
                    continue;
                }
                let Some(member) = members.iter().find(|m| m.id == target) else {
                    continue;
                };
                let Some(member_cmd) = groups::fanout::translate(&spec, &cmd, member) else {
                    continue;
                };
                let (Some(entity), Some(state)) = (reg.entity(&target), reg.state(&target)) else {
                    continue;
                };
                match map_command(entity, state, &member_cmd, reg.templates()) {
                    Ok(mapped) => {
                        publishes.extend(mapped);
                        if no_echo_expected(entity, &member_cmd) {
                            quiet.insert(target.clone());
                        }
                        targeted.insert(target);
                    }
                    Err(err) => {
                        tracing::warn!(group = %id, member = %target, %err, "group member skipped")
                    }
                }
            }
        }
        let mut waiting: Vec<String> = spec
            .members
            .iter()
            .filter(|m| targeted.contains(*m) && !quiet.contains(*m))
            .cloned()
            .collect();
        let accepted = || {
            Sent::Answered(Box::new(CommandResponse {
                accepted: true,
                reason: None,
                state: None,
            }))
        };
        if targeted.is_empty() {
            if confirmed.is_empty() {
                return reject("no reachable member".to_owned());
            }
            return accepted();
        }
        for publish in publishes {
            if let Err(err) = self.publish(publish) {
                return reject(err.to_string());
            }
            self.commands_sent.fetch_add(1, Ordering::Relaxed);
        }
        let window = Duration::from_millis(2000);
        let _ = tokio::time::timeout(window, async {
            while !waiting.is_empty() {
                match seen.recv().await {
                    Ok(report) => {
                        waiting.retain(|m| *m != report.id);
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        })
        .await;
        confirmed.extend(targeted.into_iter().filter(|m| !waiting.contains(m)));
        if waiting.is_empty() {
            return accepted();
        }
        Sent::NoEcho(format!("{}: no echo", waiting.join(", ")))
    }

    /// Recomputes and republishes every group that lists `member_id`: the combined state when
    /// it changed, and the availability (online while any targeted member is reachable). A
    /// group is never a member of a group, so group ids are ignored, which also keeps the
    /// group's own state echoes from looping back here.
    pub fn on_member_state_change(&self, member_id: &str) {
        if member_id.starts_with("group_") {
            return;
        }
        let affected: Vec<(String, GroupSpec)> = self
            .group_store()
            .all()
            .iter()
            .filter(|(_, spec)| spec.members.iter().any(|m| m == member_id))
            .map(|(id, spec)| (id.clone(), spec.clone()))
            .collect();
        let prefix = &self.discovery_prefix;
        for (group_id, spec) in affected {
            let Some(group) = self.entity_view(&groups::topics::unique_id(&group_id)) else {
                continue;
            };
            let members = self.group_member_views(&spec);
            let reachable = !groups::fanout::targets(&spec, &members).is_empty();
            let matching: Vec<EntityView> = members
                .into_iter()
                .filter(|m| m.kind == spec.kind)
                .collect();

            if let Some(state) = groups::state::combine(spec.kind, &matching) {
                let topic = groups::topics::state_topic(prefix, &group_id);
                let payload = groups::state::encode(&state);
                self.ingest(&topic, payload.as_bytes());
                let changed = self
                    .entity_view(&group.id)
                    .is_some_and(|now| now.state.value != group.state.value);
                if changed {
                    self.republish(topic, payload);
                }
            }

            let topic = groups::topics::availability_topic(prefix, &group_id);
            let payload = if reachable { "online" } else { "offline" };
            self.ingest(&topic, payload.as_bytes());
            let flipped = self
                .entity_view(&group.id)
                .is_some_and(|now| now.state.availability != group.state.availability);
            if flipped {
                self.republish(topic, payload.to_owned());
            }
        }
    }

    /// Publishes a group topic retained; a refused publish is logged, the local copy stays.
    fn republish(&self, topic: String, payload: String) {
        if let Err(err) = self.publish(Publish {
            topic: topic.clone(),
            payload,
            retain: true,
            qos: 1,
        }) {
            tracing::warn!(%topic, %err, "group publish refused");
        }
    }

    /// Fails with a `Publish` error (503 over HTTP) while `[groups] enabled` is false.
    fn require_groups(&self) -> Result<(), HubError> {
        if self.groups_enabled {
            Ok(())
        } else {
            Err(HubError::Publish("groups disabled".to_owned()))
        }
    }

    /// Fails with a `Publish` error (503 over HTTP) while `[climate] enabled` is false.
    pub(crate) fn require_climate(&self) -> Result<&ClimateHub, HubError> {
        self.climate
            .as_ref()
            .ok_or_else(|| HubError::Publish("climate disabled".to_owned()))
    }

    /// Creates or replaces group `id`: validates everything first, then publishes the
    /// discovery config, availability and definition retained, and the combined state only
    /// when the group is new. A changed component clears the old config topic.
    pub async fn set_group(&self, id: &str, spec: GroupSpec) -> Result<GroupView, HubError> {
        self.require_groups()?;
        groups::topics::validate_id(id).map_err(HubError::Rejected)?;
        groups::topics::component_for(spec.kind).map_err(HubError::Rejected)?;
        if let Some(nested) = spec.members.iter().find(|m| m.starts_with("group_")) {
            return Err(HubError::Rejected(format!(
                "members cannot be groups: {nested}"
            )));
        }
        let previous = self.group_store().get(id).cloned();
        let mut members = Vec::new();
        for member in &spec.members {
            let Some(view) = self.entity_view(member) else {
                continue;
            };
            if view.kind == spec.kind {
                members.push(view);
            } else if !previous
                .as_ref()
                .is_some_and(|p| p.members.contains(member))
            {
                return Err(HubError::Rejected(format!(
                    "member kind does not match: {member}"
                )));
            }
        }

        let prefix = &self.discovery_prefix;
        let config_topic = groups::topics::config_topic(prefix, spec.kind, id);
        let config = groups::discovery::build_config(prefix, id, &spec, &members).to_string();
        let definition = serde_json::to_string(&spec)
            .map_err(|err| HubError::Rejected(format!("cannot encode the group: {err}")))?;
        self.publish(Publish {
            topic: config_topic.clone(),
            payload: config.clone(),
            retain: true,
            qos: 1,
        })?;
        self.publish(Publish {
            topic: groups::topics::availability_topic(prefix, id),
            payload: "online".to_owned(),
            retain: true,
            qos: 1,
        })?;
        let definition_topic = groups::topics::definition_topic(prefix, id);
        self.publish(Publish {
            topic: definition_topic.clone(),
            payload: definition.clone(),
            retain: true,
            qos: 1,
        })?;
        match &previous {
            None => {
                let payload = groups::state::combine(spec.kind, &members)
                    .map(|state| groups::state::encode(&state))
                    .unwrap_or_default();
                self.publish(Publish {
                    topic: groups::topics::state_topic(prefix, id),
                    payload,
                    retain: true,
                    qos: 1,
                })?;
            }
            Some(old) if old.kind != spec.kind => {
                self.publish(Publish {
                    topic: groups::topics::config_topic(prefix, old.kind, id),
                    payload: String::new(),
                    retain: true,
                    qos: 1,
                })?;
            }
            Some(_) => {}
        }
        self.ingest(&definition_topic, definition.as_bytes());
        self.ingest(&config_topic, config.as_bytes());
        self.group_view(id, &spec)
    }

    /// Removes group `id`: empty retained payloads on its definition, config, state and
    /// availability topics. The UI override is left in place.
    pub async fn delete_group(&self, id: &str) -> Result<(), HubError> {
        self.require_groups()?;
        let spec = self
            .group_store()
            .get(id)
            .cloned()
            .ok_or_else(|| HubError::UnknownEntity(groups::topics::unique_id(id)))?;
        let prefix = &self.discovery_prefix;
        let config_topic = groups::topics::config_topic(prefix, spec.kind, id);
        let definition_topic = groups::topics::definition_topic(prefix, id);
        for topic in [
            definition_topic.clone(),
            config_topic.clone(),
            groups::topics::state_topic(prefix, id),
            groups::topics::availability_topic(prefix, id),
        ] {
            self.publish(Publish {
                topic,
                payload: String::new(),
                retain: true,
                qos: 1,
            })?;
        }
        self.ingest(&definition_topic, b"");
        self.ingest(&config_topic, b"");
        Ok(())
    }

    /// Turns the derived room groups into hand-made groups once: refused while the switch is
    /// off, once the retained marker is set, or while the house is still empty (the retained
    /// sync has not settled, and a marker published now would lock the migration out).
    /// A group that fails to be created is logged and skipped.
    pub async fn run_group_migration_once(&self) -> MigrationOutcome {
        let skipped = |reason| MigrationOutcome {
            created: Vec::new(),
            skipped_reason: Some(reason),
        };
        if !self.groups_enabled {
            return skipped("groups disabled");
        }
        if self.group_store().migrated() {
            return skipped("already migrated");
        }
        let (entities, areas) = {
            let reg = self.read();
            if reg.entities().next().is_none() {
                return skipped("house empty, retained sync not settled");
            }
            let entities: std::collections::BTreeMap<String, EntityView> = entity_views(&reg)
                .into_iter()
                .map(|view| (view.id.clone(), view))
                .collect();
            (entities, area_views(&reg))
        };
        let mut created = Vec::new();
        for (id, spec) in groups::migrate::plan(&entities, &areas) {
            match self.set_group(&id, spec).await {
                Ok(_) => created.push(id),
                Err(err) => tracing::warn!(group = %id, %err, "group migration skipped a group"),
            }
        }
        let marker = Publish {
            topic: groups::topics::migration_marker_topic(&self.discovery_prefix),
            payload: "1".to_owned(),
            retain: true,
            qos: 1,
        };
        if let Err(err) = self.publish(marker) {
            tracing::warn!(%err, "group migration marker not published; it will run again");
            return MigrationOutcome {
                created,
                skipped_reason: None,
            };
        }
        self.group_store().mark_migrated();
        MigrationOutcome {
            created,
            skipped_reason: None,
        }
    }

    /// Marks the unclassed covers that exist as shutters, once: refused once the retained
    /// marker is set, or while the house is still empty (the retained sync has not settled).
    /// With `settled` true an empty house still gets the marker, and nothing is marked.
    /// A cover whose override cannot be written is logged and skipped.
    pub async fn run_shutter_mark_once(&self, settled: bool) -> ShutterMarkOutcome {
        if self.shutters_marked.load(Ordering::SeqCst) {
            return ShutterMarkOutcome {
                marked: Vec::new(),
                skipped_reason: Some("already marked"),
            };
        }
        let views = {
            let reg = self.read();
            entity_views(&reg)
        };
        if views.is_empty() && !settled {
            return ShutterMarkOutcome {
                marked: Vec::new(),
                skipped_reason: Some("house empty, retained sync not settled"),
            };
        }
        let mut marked = Vec::new();
        for id in crate::shutter_mark::plan(&views) {
            let mut patch = serde_json::Map::new();
            patch.insert(
                "showAs".to_owned(),
                serde_json::Value::from(nidoo_core::model::SHUTTER_MARK),
            );
            match self.set_override(&id, &patch).await {
                Ok(_) => marked.push(id),
                Err(err) => tracing::warn!(cover = %id, %err, "shutter mark skipped a cover"),
            }
        }
        let marker = Publish {
            topic: crate::shutter_mark::marker_topic(&self.ui_prefix),
            payload: "1".to_owned(),
            retain: true,
            qos: 1,
        };
        if let Err(err) = self.publish(marker) {
            tracing::warn!(%err, "shutter mark marker not published; it will run again");
            return ShutterMarkOutcome {
                marked,
                skipped_reason: None,
            };
        }
        self.shutters_marked.store(true, Ordering::SeqCst);
        ShutterMarkOutcome {
            marked,
            skipped_reason: None,
        }
    }

    /// Every stored group that has its entity, with its members and the flows that use it,
    /// sorted by id.
    pub fn list_groups(&self) -> Result<Vec<GroupView>, HubError> {
        self.require_groups()?;
        let stored: Vec<(String, GroupSpec)> = self
            .group_store()
            .all()
            .iter()
            .map(|(id, spec)| (id.clone(), spec.clone()))
            .collect();
        // A definition without its discovery entity (not loaded yet, or lost) is skipped
        // rather than failing the whole listing.
        Ok(stored
            .iter()
            .filter_map(|(id, spec)| self.group_view(id, spec).ok())
            .collect())
    }

    fn group_view(&self, id: &str, spec: &GroupSpec) -> Result<GroupView, HubError> {
        let unique_id = groups::topics::unique_id(id);
        let entity = self
            .entity_view(&unique_id)
            .ok_or_else(|| HubError::UnknownEntity(unique_id.clone()))?;
        let members = spec
            .members
            .iter()
            .map(|member| match self.entity_view(member) {
                Some(view) => GroupMemberView {
                    id: member.clone(),
                    name: view.name,
                    present: true,
                    mismatch: view.kind != spec.kind,
                },
                None => GroupMemberView {
                    id: member.clone(),
                    name: member.clone(),
                    present: false,
                    mismatch: false,
                },
            })
            .collect();
        let used_by_flows = self
            .flow_store()
            .flows()
            .iter()
            .filter(|flow| {
                flow.nodes
                    .iter()
                    .any(|node| node_entity(&node.kind) == Some(unique_id.as_str()))
            })
            .map(|flow| flow.name.clone())
            .collect();
        Ok(GroupView {
            id: id.to_owned(),
            name: spec.name.clone(),
            kind: spec.kind,
            members,
            hide_members: spec.hide_members,
            entity,
            used_by_flows,
        })
    }

    /// The group store, taken as it is when a thread panicked while holding it.
    pub(crate) fn group_store(&self) -> MutexGuard<'_, GroupStore> {
        self.group_store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Read access to the group store, for tests and diagnostics.
    pub fn read_group_store(&self) -> MutexGuard<'_, GroupStore> {
        self.group_store()
    }
}
