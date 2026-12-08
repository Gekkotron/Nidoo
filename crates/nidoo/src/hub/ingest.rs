//! Turning MQTT messages into registry changes, events and history.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::alerts::Applied;
use crate::groups::{self, ApplyOutcome};
use crate::pictures::{MAX_PICTURE_BYTES, Picture, Pictures};
use nidoo_api::{EntityView, WsEvent, area_views, device_views, mask_secret};
use nidoo_core::model::{Entity, StateValue, UiOverride};
use nidoo_core::registry::{Change, Ignored, Inbound, Registry};

use crate::clock;

use super::group_ops::parse_group_command;
use super::{Hub, StateSeen, StateTouched};

/// The number history plots for a state: the type table's mapping for a generic entity,
/// the kind's own for the others.
pub(crate) fn history_num_of(entity: &Entity, value: &StateValue) -> Option<f64> {
    match value {
        StateValue::Generic(gs) => nidoo_core::types::type_def(&entity.component)
            .and_then(|def| nidoo_core::types::history_num(def, gs)),
        other => nidoo_core::history::num_of(other),
    }
}

/// The WebSocket events for `changes`, built from the registry right after they were applied.
/// `IgnoredChanged` and `SubscriptionsChanged` are internal and produce none.
fn events_for(reg: &Registry, changes: &[Change]) -> Vec<WsEvent> {
    changes
        .iter()
        .filter_map(|change| match change {
            Change::EntityUpserted(id) => reg.entity(id).map(|entity| {
                let state = reg.state(id).cloned().unwrap_or_default();
                WsEvent::EntityUpserted(EntityView::from(entity, &state))
            }),
            Change::EntityRemoved(id) => Some(WsEvent::EntityRemoved { id: id.clone() }),
            Change::StateChanged(id) => reg.state(id).map(|state| {
                let mut state = state.clone();
                if let Some(entity) = reg.entity(id) {
                    mask_secret(entity, &mut state);
                }
                WsEvent::StateChanged {
                    id: id.clone(),
                    state,
                }
            }),
            Change::AreasChanged => Some(WsEvent::AreasChanged {
                areas: area_views(reg),
            }),
            Change::DevicesChanged => Some(WsEvent::DevicesChanged {
                devices: device_views(reg),
            }),
            Change::BridgeChanged => Some(WsEvent::BridgeChanged(reg.bridge().into())),
            // A report that changed nothing is not pushed to clients; it only confirms commands.
            Change::StateReported(_)
            | Change::StateTouched(_)
            | Change::IgnoredChanged
            | Change::SubscriptionsChanged => None,
        })
        .collect()
}

/// The entity id a flow node refers to, when its type carries one.
pub(super) fn node_entity(kind: &nidoo_core::flow::NodeKind) -> Option<&str> {
    use nidoo_core::flow::NodeKind;
    match kind {
        NodeKind::TriggerState(params) => Some(params.entity.as_str()),
        NodeKind::Command(params) => Some(params.entity.as_str()),
        NodeKind::If(params) => params.entity.as_deref(),
        NodeKind::Switch(params) => params.entity.as_deref(),
        _ => None,
    }
}

impl Hub {
    /// Records the numeric reading of each averaged entity in `seen`, repeats included.
    fn record_readings(&self, seen: &[String], at: i64) {
        let wanted: Vec<&String> = {
            let recent = self.recent_readings();
            seen.iter().filter(|id| recent.wants(id)).collect()
        };
        if wanted.is_empty() {
            return;
        }
        let nums: Vec<(&String, f64)> = {
            let reg = self.read();
            wanted
                .into_iter()
                .filter_map(|id| {
                    let num = history_num_of(reg.entity(id)?, &reg.state(id)?.value)?;
                    Some((id, num))
                })
                .collect()
        };
        let mut recent = self.recent_readings();
        for (id, num) in nums {
            recent.push(id, at, num);
        }
    }

    /// Routes and applies one broker message, broadcasts the resulting events and reports the
    /// changes (the MQTT task watches for [`Change::SubscriptionsChanged`]).
    pub fn ingest(&self, topic: &str, payload: &[u8]) -> Vec<Change> {
        if topic == self.push.history_topic() {
            self.ingest_history(topic, payload);
            return Vec::new();
        }
        if topic == crate::home::topic(&self.ui_prefix) {
            self.ingest_home(payload);
            return Vec::new();
        }
        if topic == Self::shortcuts_topic(&self.ui_prefix) {
            self.ingest_shortcuts(payload);
            return Vec::new();
        }
        if topic == crate::shutter_mark::marker_topic(&self.ui_prefix) {
            self.shutters_marked
                .store(!payload.is_empty(), Ordering::SeqCst);
            return Vec::new();
        }
        if topic == self.flow_labels_topic {
            self.ingest_flow_labels(payload);
            return Vec::new();
        }
        if let Some(id) = self.dashboard_id_of(topic) {
            // Dashboard structure is not pushed over the WebSocket, so there is nothing to
            // broadcast; the store is read on demand.
            self.ingest_dashboard(id, payload);
            return Vec::new();
        }
        if let Some(id) = self.ambiance_id_of(topic) {
            self.ingest_ambiance(id, payload);
            return Vec::new();
        }
        if let Some((flow, node)) = self.fired_of(topic) {
            self.ingest_fired(flow, node, payload);
            return Vec::new();
        }
        if let Some(id) = self.flow_id_of(topic) {
            // A flow may start or stop watching a button, so its command topic may change.
            return if self.ingest_flow(id, payload) {
                vec![Change::SubscriptionsChanged]
            } else {
                Vec::new()
            };
        }
        if self.ingest_group(topic, payload) {
            return Vec::new();
        }
        if self.ingest_network(topic, payload) {
            return Vec::new();
        }
        let at = clock::now();
        let at_micros = clock::now_micros();
        let history_feed_enabled = self.history.get().is_some();
        let (changes, events, failing, seen, touched_unread, ignored, history_feed) = {
            let mut reg = self.write();
            let inbound = reg.route(topic, payload.to_vec(), at);
            let is_state = matches!(inbound, Inbound::State { .. });
            let is_override = matches!(inbound, Inbound::Override { .. });
            let changes = reg.apply(inbound);
            let events = events_for(&reg, &changes);
            let ignored = changes
                .contains(&Change::IgnoredChanged)
                .then(|| reg.ignored().to_vec());
            // The registry drops an override it cannot decode without a trace; say so here.
            if is_override && !payload.is_empty() && UiOverride::decode(payload).is_none() {
                tracing::warn!(%topic, "invalid override payload ignored");
            }
            // A message on a topic that only carries an entity's availability says nothing
            // about its state, so it does not count as the entity speaking.
            let spoke = |id: &&String| {
                reg.entity(id)
                    .is_some_and(|entity| !entity.bindings.is_availability_only(topic))
            };
            let seen: Vec<String> = if is_state {
                changes
                    .iter()
                    .filter_map(|change| match change {
                        Change::StateChanged(id) | Change::StateReported(id) => Some(id),
                        _ => None,
                    })
                    .filter(spoke)
                    .cloned()
                    .collect()
            } else {
                Vec::new()
            };
            // The entities the message reached but read nothing from (`StateTouched`).
            let touched_unread: Vec<String> = if is_state {
                changes
                    .iter()
                    .filter_map(|change| match change {
                        Change::StateTouched(id) => Some(id),
                        _ => None,
                    })
                    .filter(spoke)
                    .cloned()
                    .collect()
            } else {
                Vec::new()
            };
            let history_feed: Vec<(String, nidoo_core::model::EntityState, Option<f64>)> =
                if history_feed_enabled {
                    changes
                        .iter()
                        .filter_map(|change| match change {
                            Change::StateChanged(id) => {
                                let entity = reg.entity(id)?;
                                // A secret is never offered to history.
                                if entity
                                    .capabilities
                                    .generic
                                    .as_ref()
                                    .is_some_and(|g| g.secret)
                                {
                                    return None;
                                }
                                let state = reg.state(id)?;
                                let num = history_num_of(entity, &state.value);
                                Some((id.clone(), state.clone(), num))
                            }
                            _ => None,
                        })
                        .collect()
                } else {
                    Vec::new()
                };
            (
                changes,
                events,
                reg.template_failures().clone(),
                seen,
                touched_unread,
                ignored,
                history_feed,
            )
        };
        if let Some(history) = self.history.get() {
            for (id, state, num) in history_feed {
                history.offer(nidoo_core::history::Incoming {
                    at: at_micros,
                    id,
                    state,
                    num,
                });
            }
        }
        self.log_new_template_failures(&failing);
        if let Some(ignored) = ignored {
            self.log_new_ignored(&ignored);
        }
        for event in events {
            self.broadcast(event);
        }
        // A member whose value or availability changed, or that reported, moves its groups.
        let mut touched: BTreeSet<String> = changes
            .iter()
            .filter_map(|change| match change {
                Change::StateChanged(id) => Some(id.clone()),
                _ => None,
            })
            .collect();
        self.record_readings(&seen, at_micros);
        for id in seen {
            touched.insert(id.clone());
            // An error only means no command is waiting right now.
            let epoch = self.link_epoch();
            let _ = self.state_touched.send(StateTouched {
                id: id.clone(),
                epoch,
                read: true,
            });
            let _ = self.state_seen.send(StateSeen { id, epoch });
        }
        for id in touched_unread {
            let epoch = self.link_epoch();
            let _ = self.state_touched.send(StateTouched {
                id,
                epoch,
                read: false,
            });
        }
        for id in &touched {
            self.on_member_state_change(id);
        }
        self.with_button_subscriptions(changes)
    }

    /// Puts recorded values back on the entities that have not reported since boot (see
    /// [`nidoo_core::registry::Registry::restore_state`]) and broadcasts them like an ingest.
    /// A restore is not a report: nothing goes to history (the row is already its latest), to
    /// the readings or to `state_seen`, and a secret entity is skipped. `values` carry the
    /// recorded time in microseconds. Returns how many entities were restored.
    pub fn restore_recorded_states(&self, values: Vec<(String, i64, StateValue)>) -> usize {
        let (changes, events) = {
            let mut reg = self.write();
            let mut changes = Vec::new();
            for (id, at_micros, value) in values {
                if reg
                    .entity(&id)
                    .and_then(|entity| entity.capabilities.generic.as_ref())
                    .is_some_and(|g| g.secret)
                {
                    continue;
                }
                let at_secs = u64::try_from(at_micros / 1_000_000).unwrap_or(0);
                changes.extend(reg.restore_state(&id, value, at_secs));
            }
            let events = events_for(&reg, &changes);
            (changes, events)
        };
        for event in events {
            self.broadcast(event);
        }
        for change in &changes {
            if let Change::StateChanged(id) = change {
                self.on_member_state_change(id);
            }
        }
        changes.len()
    }

    /// [`Self::ingest`] for a message that carries the broker's retain flag. A press is an
    /// event: a non-retained message on the command topic of a button some flow watches
    /// broadcasts [`WsEvent::ButtonPressed`]. A retained one is a replay, never a press.
    pub fn ingest_message(&self, topic: &str, payload: &[u8], retain: bool) -> Vec<Change> {
        // A climate hold command from an app, never a device.
        if self.ingest_climate_command(topic, payload, retain) {
            return Vec::new();
        }
        // A report for the voice service, never a device.
        if topic == crate::sound::SPOKEN_TOPIC {
            if let Some(spoken) = crate::sound::parse_spoken(payload) {
                let _ = self.spoken.send(spoken);
            }
            return Vec::new();
        }
        // The broker's own figure, not a device.
        if self.ingest_system_retained(topic, payload) {
            return Vec::new();
        }
        // The Home Assistant bridge's commands go to its link task; with the bridge off, its
        // leftover retained topics are cleared.
        if self.ingest_homeassistant(topic, payload, retain) {
            return Vec::new();
        }
        // A weather device left on the broker by an earlier run is cleared, not applied, and
        // the retained cache is the poller's data.
        if self.clear_disabled_weather(topic, payload, retain)
            || self.ingest_weather_cache(topic, payload)
        {
            return Vec::new();
        }
        // The same for a solar forecast device, and the retained cache is the poller's data.
        if self.clear_disabled_solar(topic, payload, retain)
            || self.ingest_solar_cache(topic, payload)
        {
            return Vec::new();
        }
        // Climate documents are the engine's own data, never devices.
        if self.ingest_climate(topic, payload) {
            return Vec::new();
        }
        // The same for the alarm's documents.
        if self.ingest_alarm(topic, payload, retain) {
            return Vec::new();
        }
        if !retain && topic == self.push.responses_topic() {
            // Replies to the alarm's alerts go to the alarm, the supervisor's to the
            // supervisor, the rest to the climate engine.
            let reply_id = serde_json::from_slice::<serde_json::Value>(payload)
                .ok()
                .and_then(|doc| doc.get("id").and_then(|id| id.as_str().map(str::to_owned)));
            if reply_id
                .as_deref()
                .is_some_and(|id| id.starts_with(crate::supervisor::ALERT_PREFIX))
            {
                if let Some(hub) = self.me.upgrade() {
                    hub.on_supervisor_reply(payload);
                }
                return Vec::new();
            }
            let alarm_reply =
                reply_id.is_some_and(|id| id.starts_with(crate::alarm::effects::ALERT_PREFIX));
            if alarm_reply || self.climate.is_some() {
                if let Some(hub) = self.me.upgrade() {
                    if alarm_reply {
                        hub.on_alarm_reply(payload);
                    } else {
                        hub.on_climate_reply(payload);
                    }
                }
                return Vec::new();
            }
        }
        if self.push.wants(topic) {
            // Then on: the history echo still feeds the alert store below.
            self.push.on_message(topic, payload, retain);
        }
        if let Some((events, _)) = &self.frigate
            && topic == events
            && !retain
        {
            self.on_frigate_event(payload);
        }
        // Health states are retained: a reconnect replays them, and an unchanged one is silent.
        if let Some(dog) = &self.gateway_watchdog {
            let alert = {
                let mut dog = dog.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                if dog.wants(topic) {
                    dog.on_message(topic, payload, clock::now())
                } else {
                    None
                }
            };
            self.raise_system(alert);
        }
        if !retain
            && let Some(acl) = &self.acl_watchdog
            && acl
                .topic
                .as_deref()
                .is_some_and(|filter| nidoo_watchdog::topic_matches(filter, topic))
        {
            self.on_acl_line(&String::from_utf8_lossy(payload));
        }
        if !retain
            && let Some(clients) = self.broker_clients.get()
            && nidoo_watchdog::topic_matches(super::BROKER_LOG_FILTER, topic)
        {
            clients.on_line(&String::from_utf8_lossy(payload));
        }
        self.capture_pictures(topic, payload);
        if !retain {
            let pressed = self.watched_button_topics().remove(topic);
            if let Some(ids) = pressed {
                for id in ids {
                    self.broadcast(WsEvent::ButtonPressed { id });
                }
                return Vec::new();
            }
            for (id, signal) in self.signals_of(topic, payload) {
                self.record_signal(&id, &signal);
                self.broadcast(WsEvent::SignalReceived { id, signal });
            }
            if let Some(group_id) = self.group_command_id(topic)
                && let Some(cmd) = parse_group_command(payload)
                && let Some(hub) = self.me.upgrade()
                && tokio::runtime::Handle::try_current().is_ok()
            {
                tokio::spawn(async move {
                    let _ = hub.on_group_command(&group_id, cmd).await;
                });
                return Vec::new();
            }
        }
        self.ingest(topic, payload)
    }

    /// The in-memory pictures the route serves.
    pub fn pictures(&self) -> &Arc<Pictures> {
        &self.pictures
    }

    /// Keeps what a message says about the picture of the camera and image entities reading
    /// `topic`: the bytes (decoded from base64 when `image_encoding` says so) or a URL.
    fn capture_pictures(&self, topic: &str, payload: &[u8]) {
        use base64::Engine as _;
        use nidoo_core::types::{Shape, type_def};
        let mut found = Vec::new();
        {
            let reg = self.read();
            for id in reg.entities_on_topic(topic) {
                let Some(entity) = reg.entity(id) else {
                    continue;
                };
                let Some(field) = type_def(&entity.component)
                    .filter(|def| def.primary.as_deref() == Some("picture"))
                    .and_then(|def| def.fields.get("picture"))
                    .filter(|field| field.shape == Shape::Picture)
                else {
                    continue;
                };
                let cfg = &entity.bindings.config;
                let is = |key: &str| cfg.get(key).and_then(|v| v.as_str()) == Some(topic);
                if is(&field.topic) {
                    let body = if cfg.get("image_encoding").and_then(|v| v.as_str()) == Some("b64")
                    {
                        let text = String::from_utf8_lossy(payload);
                        match base64::engine::general_purpose::STANDARD.decode(text.trim()) {
                            Ok(body) => body,
                            Err(err) => {
                                tracing::warn!(%id, %err, "picture is not valid base64");
                                continue;
                            }
                        }
                    } else {
                        payload.to_vec()
                    };
                    if body.len() > MAX_PICTURE_BYTES {
                        tracing::warn!(%id, size = body.len(), "picture over 5 MiB dropped");
                        continue;
                    }
                    let content_type = cfg
                        .get("content_type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("image/jpeg")
                        .to_owned();
                    found.push((
                        id.clone(),
                        Picture::Bytes {
                            content_type,
                            body: body.into(),
                        },
                    ));
                } else if is("url_topic") {
                    let text = String::from_utf8_lossy(payload);
                    let url = match cfg.get("url_template").and_then(|v| v.as_str()) {
                        Some(template) => match reg.templates().render(template, &text) {
                            Ok(url) => url,
                            Err(err) => {
                                tracing::warn!(%id, %err, "picture url template failed");
                                continue;
                            }
                        },
                        None => text.into_owned(),
                    };
                    let url = url.trim().to_owned();
                    if !url.is_empty() {
                        found.push((id.clone(), Picture::Url(url)));
                    }
                }
            }
        }
        for (id, picture) in found {
            self.pictures.put(&id, picture);
        }
    }

    /// Stores the signal as the entity's `last` and `at` (ms) and announces the state change,
    /// so the sheet shows it and a repeated signal still counts.
    fn record_signal(&self, id: &str, signal: &str) {
        let at_ms = clock::now_micros().max(0) as u64 / 1000;
        let events = {
            let mut reg = self.write();
            let changes = reg.record_signal(id, signal, at_ms);
            events_for(&reg, &changes)
        };
        for event in events {
            self.broadcast(event);
        }
    }

    /// The signals a message carries: one per signal-placed entity (remote, event, tag) it
    /// belongs to.
    fn signals_of(&self, topic: &str, payload: &[u8]) -> Vec<(String, String)> {
        use nidoo_core::types::{Placement, signals::signal_of, type_def};
        let reg = self.read();
        reg.entities_on_topic(topic)
            .iter()
            .filter_map(|id| reg.entity(id))
            .filter_map(|entity| {
                let def =
                    type_def(&entity.component).filter(|d| d.placement == Placement::Signal)?;
                let signal = signal_of(entity, def, topic, payload, reg.templates())?;
                Some((entity.unique_id.clone(), signal))
            })
            .collect()
    }

    /// The id of the group whose command topic `topic` is, when the definition is known.
    fn group_command_id(&self, topic: &str) -> Option<String> {
        let id = topic
            .strip_prefix(self.discovery_prefix.as_str())?
            .strip_prefix("/group/")?;
        if id.is_empty() || id.contains('/') {
            return None;
        }
        self.group_store().get(id).is_some().then(|| id.to_owned())
    }

    /// A button appearing or any entity vanishing may change the button topics to subscribe to.
    fn with_button_subscriptions(&self, mut changes: Vec<Change>) -> Vec<Change> {
        if changes.contains(&Change::SubscriptionsChanged) {
            return changes;
        }
        let reg = self.read();
        let touches_button = changes.iter().any(|change| match change {
            Change::EntityUpserted(id) => reg
                .entity(id)
                .is_some_and(|entity| entity.kind == nidoo_core::model::Kind::Button),
            Change::EntityRemoved(_) => true,
            _ => false,
        });
        drop(reg);
        if touches_button {
            changes.push(Change::SubscriptionsChanged);
        }
        changes
    }

    /// A history payload never touches the registry: it is decoded into the alert store and,
    /// when the list changed, broadcast. A payload that is not an array is logged once.
    fn ingest_history(&self, topic: &str, payload: &[u8]) {
        let applied = self
            .alerts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .apply(payload);
        match applied {
            Applied::Changed(alerts) => self.broadcast(WsEvent::AlertsChanged { alerts }),
            Applied::Unchanged => {}
            Applied::Invalid { first_time: true } => {
                tracing::warn!(%topic, "invalid history payload ignored");
            }
            Applied::Invalid { first_time: false } => {}
        }
    }

    /// Warns once per failing entity; an entity that recovers and fails again is warned again.
    fn log_new_template_failures(&self, failing: &BTreeSet<String>) {
        let mut logged = self
            .logged_failures
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        logged.retain(|id| failing.contains(id));
        for id in failing {
            if logged.insert(id.clone()) {
                tracing::warn!(entity = %id, "template failure");
            }
        }
    }

    /// Warns once per ignored discovery topic and reason, leaving out the components the hub
    /// ignores on purpose; a topic that recovers and breaks again is warned again.
    fn log_new_ignored(&self, ignored: &[Ignored]) {
        let mut logged = self
            .logged_ignored
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        logged.retain(|(topic, reason)| {
            ignored
                .iter()
                .any(|i| i.topic == *topic && i.reason == *reason)
        });
        for entry in ignored {
            if entry.reason.starts_with("ignored component") {
                continue;
            }
            if logged.insert((entry.topic.clone(), entry.reason.clone())) {
                tracing::warn!(topic = %entry.topic, reason = %entry.reason, "discovery payload ignored");
            }
        }
    }

    /// Feeds a group definition or the migration marker to the store; false when `topic` is
    /// neither, so state and availability topics fall through to the registry.
    fn ingest_group(&self, topic: &str, payload: &[u8]) -> bool {
        let id = if topic == groups::topics::migration_marker_topic(&self.discovery_prefix) {
            "_migrated"
        } else {
            let Some(id) = topic
                .strip_prefix(self.discovery_prefix.as_str())
                .and_then(|rest| rest.strip_prefix("/group/"))
                .and_then(|rest| rest.strip_suffix("/definition"))
            else {
                return false;
            };
            if id.is_empty() || id.contains('/') {
                return false;
            }
            id
        };
        let outcome = self.group_store().apply(id, payload);
        match &outcome {
            ApplyOutcome::Rejected(reason) => {
                tracing::warn!(%id, %reason, "group definition rejected");
            }
            ApplyOutcome::Created | ApplyOutcome::Replaced | ApplyOutcome::Deleted => {
                tracing::info!(%id, ?outcome, "group definition applied");
            }
            ApplyOutcome::Marker | ApplyOutcome::Unchanged => {}
        }
        true
    }

    /// Feeds a network watch definition to the store; false when `topic` is not one, so the
    /// config, state and availability topics fall through to the registry.
    fn ingest_network(&self, topic: &str, payload: &[u8]) -> bool {
        let Some(id) = topic
            .strip_prefix(self.discovery_prefix.as_str())
            .and_then(|rest| rest.strip_prefix("/network/"))
            .and_then(|rest| rest.strip_suffix("/definition"))
        else {
            return false;
        };
        if id.is_empty() || id.contains('/') {
            return false;
        }
        let outcome = self.network_store().apply(id, payload);
        match &outcome {
            ApplyOutcome::Rejected(reason) => {
                tracing::warn!(%id, %reason, "network definition rejected");
            }
            ApplyOutcome::Created | ApplyOutcome::Replaced | ApplyOutcome::Deleted => {
                tracing::info!(%id, ?outcome, "network definition applied");
                let rev = self.network_store().rev();
                self.network_rev.send_replace(rev);
            }
            ApplyOutcome::Marker | ApplyOutcome::Unchanged => {}
        }
        true
    }
}
