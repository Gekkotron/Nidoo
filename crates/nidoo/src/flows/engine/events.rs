//! Events from the hub: state changes, button presses and signals, and the catch-up after a gap.

use std::collections::BTreeSet;

use nidoo_api::{TriggerInfo, WsEvent};
use nidoo_core::flow::wake_up;
use nidoo_core::flow::{Flow, NodeKind, Scalar, Schedule, TriggerStateParams, hold};
use nidoo_core::model::StateValue;
use serde_json::Value;

use super::{CATCH_UP_SETTLE, Engine, HealthFire, Hold, OFF_PEAK_SETTLE, Watched, watched_value};
use crate::flows::schedule::now_in;
use crate::flows::sun::latest_sun_fire_in;
use crate::health_watch::HealthEntry;
use crate::hub::StateTouched;
use nidoo_api::ConnectionStatus;

impl Engine {
    /// The (entity, field) values some enabled flow triggers on.
    pub(super) fn watched_values(&self) -> BTreeSet<Watched> {
        self.flows
            .iter()
            .flat_map(|flow| flow.triggers())
            .filter_map(|node| match &node.kind {
                NodeKind::TriggerState(params) => {
                    Some((params.entity.clone(), params.field.clone()))
                }
                NodeKind::TriggerAlarm(_) => Some((crate::alarm::ALARM_ENTITY_ID.to_owned(), None)),
                _ => None,
            })
            .collect()
    }

    pub(super) fn handle_event(&mut self, event: WsEvent) {
        match event {
            WsEvent::StateChanged { id, state } => {
                self.state_changed(&id, &state.value);
                if self.off_peak_device().as_deref() == Some(id.as_str()) {
                    self.off_peak_check(true);
                }
            }
            WsEvent::HomeSettingsChanged { .. } => self.off_peak_reseed(),
            WsEvent::ConnectionChanged(ConnectionStatus::Online) => {
                self.restart_silents();
                self.off_peak_settle = Some(now_in(&self.now, self.zone) + OFF_PEAK_SETTLE);
                self.catch_up_settle = Some(now_in(&self.now, self.zone) + CATCH_UP_SETTLE);
            }
            WsEvent::ButtonPressed { id } => self.button_pressed(&id),
            WsEvent::SignalReceived { id, signal } => self.signal_received(&id, &signal),
            // The broker is about to replay retained states: forget what we knew so the replay
            // is only recorded, never acted on.
            WsEvent::ConnectionChanged(status) if status != ConnectionStatus::Online => {
                self.known.clear();
                self.confirmed_unknown.clear();
                self.off_peak_lost();
                self.catch_up_settle = None;
            }
            _ => {}
        }
    }

    /// Fires every trigger on button `id`. A press is an event that is never replayed (the hub
    /// ignores retained messages on a button topic), so the `known` map is bypassed. A button
    /// has no value, so the trigger carries the press itself.
    fn button_pressed(&mut self, id: &str) {
        let mut fires = Vec::new();
        for flow in &self.flows {
            for node in flow.triggers() {
                if matches!(&node.kind, NodeKind::TriggerState(params) if params.entity == id)
                    && !fires.iter().any(|(f, _): &(Flow, String)| f.id == flow.id)
                {
                    fires.push((flow.clone(), node.id.clone()));
                }
            }
        }
        let trigger = TriggerInfo {
            entity: Some(id.to_owned()),
            field: None,
            value: Value::String("PRESS".to_owned()),
            previous: Value::Null,
            data: Default::default(),
        };
        for (flow, node) in fires {
            self.fire(flow, node, Some(trigger.clone()));
        }
    }

    /// Fires every `trigger.signal` on `id` that wants this signal. Like a press, a signal is an
    /// event the hub never replays from retained messages, so the `known` map is bypassed. The
    /// trigger value is the signal name.
    fn signal_received(&mut self, id: &str, signal: &str) {
        let mut fires = Vec::new();
        for flow in &self.flows {
            for node in flow.triggers() {
                if matches!(&node.kind, NodeKind::TriggerSignal(params)
                        if params.entity == id
                            && params.signal.as_deref().is_none_or(|s| s == signal))
                    && !fires.iter().any(|(f, _): &(Flow, String)| f.id == flow.id)
                {
                    fires.push((flow.clone(), node.id.clone()));
                }
            }
        }
        let trigger = TriggerInfo {
            entity: Some(id.to_owned()),
            field: None,
            value: Value::String(signal.to_owned()),
            previous: Value::Null,
            data: Default::default(),
        };
        for (flow, node) in fires {
            self.fire(flow, node, Some(trigger.clone()));
        }
    }

    /// Queues this entry for every flow with a `trigger.device_health` that wants it;
    /// [`Self::fire_health_queue`] starts the runs. An entry is an event of the health watch,
    /// which already compares with what it saw before, so nothing is replayed. It never comes
    /// twice, and one look can bring many: firing them at once would lose all but one per flow.
    /// The trigger value is the reason; the device travels in the trigger's `data`.
    pub(super) fn health_entered(&mut self, entry: &HealthEntry) {
        let rooms: BTreeSet<String> = self
            .hub
            .read()
            .entities()
            .filter(|e| e.device_id.as_deref() == Some(entry.device_id.as_str()))
            .map(|e| e.area.clone())
            .collect();
        let mut fires = Vec::new();
        for flow in &self.flows {
            let wanted = flow.triggers().into_iter().find(|node| {
                matches!(&node.kind, NodeKind::TriggerDeviceHealth(p)
                    if p.reasons.contains(&entry.reason)
                        && p.device.as_ref().is_none_or(|id| *id == entry.device_id)
                        && p.area.as_ref().is_none_or(|area| rooms.contains(area)))
            });
            if let Some(node) = wanted {
                fires.push((flow.id.clone(), node.id.clone(), node.kind.clone()));
            }
        }
        let reason = entry.reason.as_str();
        let trigger = TriggerInfo {
            entity: None,
            field: None,
            value: Value::String(reason.to_owned()),
            previous: Value::Null,
            data: [
                ("device_id", entry.device_id.as_str()),
                ("name", entry.name.as_str()),
                ("reason", reason),
            ]
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .into(),
        };
        for (flow, node, kind) in fires {
            // A device that recovered and failed again while waiting is told once.
            if self
                .health_queue
                .iter()
                .any(|q| q.flow == flow && q.node == node && q.info == trigger)
            {
                continue;
            }
            self.health_queue.push(HealthFire {
                flow,
                node,
                kind,
                info: trigger.clone(),
            });
        }
    }

    /// Starts a run for the oldest queued entry of every flow that has none in progress, in
    /// either mode. The rest wait for that run to end, and all wait while the broker link is
    /// not online.
    pub(super) fn fire_health_queue(&mut self) {
        if !self.online() {
            return;
        }
        for queued in std::mem::take(&mut self.health_queue) {
            if self.active.contains_key(&queued.flow) {
                self.health_queue.push(queued);
                continue;
            }
            if let Some(flow) = self.flows.iter().find(|f| f.id == queued.flow).cloned() {
                self.fire(flow, queued.node, Some(queued.info));
            }
        }
    }

    /// Drops the queued entries whose flow is gone, disabled or whose node was edited.
    pub(super) fn keep_health_queue(&mut self) {
        let flows = &self.flows;
        self.health_queue.retain(|queued| {
            flows.iter().any(|flow| {
                flow.id == queued.flow
                    && flow
                        .triggers()
                        .iter()
                        .any(|node| node.id == queued.node && node.kind == queued.kind)
            })
        });
    }

    /// A message arrived on a state topic of `id`, whatever the entity read from it. A watched
    /// entity missing from the map is seeded silently from the registry: after a reconnect the
    /// retained replay is usually identical to the last state, so the registry emits no
    /// `StateChanged` for it. A message that left the value unknown (`read` false) seeds only
    /// keys the registry also has unknown, and still confirms an unknown value.
    ///
    /// A report from before the latest link drop is stale (the engine may only get to it after
    /// the clear) and is ignored: its registry value is exactly the pre-drop one.
    pub(super) fn state_touched(&mut self, seen: &StateTouched) {
        let id = seen.id.as_str();
        if seen.epoch == self.hub.link_epoch() {
            let now = (self.now)();
            for armed in self.silents.values_mut().filter(|a| a.entity == id) {
                armed.since = now;
                armed.fired = false;
            }
            let unseeded: Vec<Watched> = self
                .watched
                .iter()
                .filter(|key| key.0 == id && !self.known.contains_key(*key))
                .cloned()
                .collect();
            for key in unseeded {
                let scalar = self.hub.entity_value(id, key.1.as_deref());
                if seen.read || scalar.is_none() {
                    self.known.insert(key, scalar);
                }
            }
            // The entity reported while this value was unknown: a value that shows up in a
            // later report is a first value, not a replay.
            let unknown: Vec<Watched> = self
                .watched
                .iter()
                .filter(|key| key.0 == id && self.known.get(*key) == Some(&None))
                .cloned()
                .collect();
            self.confirmed_unknown.extend(unknown);
        }
        if seen.read
            && seen.epoch == self.hub.link_epoch()
            && self.off_peak_base.is_none()
            && self.off_peak_device().as_deref() == Some(id)
        {
            self.off_peak_check(true);
        }
    }

    /// Fires the triggers an entity's change satisfies, value by watched value. A change between
    /// two present, different values counts, and so does a value appearing after a report
    /// showed it unknown (only for a trigger with a `to` and no `from`). A first sighting, an
    /// availability-only report (same value), a restore and a value vanishing are recorded
    /// silently.
    fn state_changed(&mut self, id: &str, state: &StateValue) {
        let keys: Vec<Watched> = self
            .watched
            .iter()
            .filter(|key| key.0 == id)
            .cloned()
            .collect();
        if keys.is_empty() {
            return;
        }
        let component = self
            .hub
            .read()
            .entity(id)
            .map(|e| e.component.clone())
            .unwrap_or_default();
        let mut fires: Vec<(Flow, String, TriggerInfo)> = Vec::new();
        let mut arms: Vec<(String, Hold)> = Vec::new();
        for key in keys {
            let next = watched_value(&component, state, key.1.as_deref());
            if let Some(value) = &next {
                self.release_holds(id, &key, value);
            }
            // Never seen since the last reset: recorded, not acted on.
            let Some(previous) = self.known.insert(key.clone(), next.clone()) else {
                continue;
            };
            let confirmed = next.is_some() && self.confirmed_unknown.remove(&key);
            let (previous, next) = match (previous, next) {
                (Some(previous), Some(next)) => (Some(previous), next),
                (None, Some(next)) if confirmed => (None, next),
                _ => continue,
            };
            if previous.as_ref() == Some(&next) {
                continue;
            }
            let trigger = TriggerInfo {
                entity: Some(id.to_owned()),
                field: key.1.clone(),
                value: next.to_json(),
                previous: previous.as_ref().map_or(Value::Null, Scalar::to_json),
                data: Default::default(),
            };
            for flow in &self.flows {
                for node in flow.triggers() {
                    if fires.iter().any(|(f, _, _)| f.id == flow.id) {
                        continue;
                    }
                    let satisfied = match &node.kind {
                        NodeKind::TriggerState(params) => {
                            params.entity == id
                                && params.field == key.1
                                && if params.above.is_some() || params.below.is_some() {
                                    params.in_bounds(&next) == Some(true)
                                        && previous
                                            .as_ref()
                                            .is_none_or(|p| params.in_bounds(p) != Some(true))
                                } else {
                                    filter_matches(params.to.as_ref(), &next)
                                        && match &previous {
                                            Some(previous) => {
                                                filter_matches(params.from.as_ref(), previous)
                                            }
                                            None => params.from.is_none() && params.to.is_some(),
                                        }
                                }
                        }
                        NodeKind::TriggerAlarm(params) => {
                            let Scalar::Text(next) = &next else {
                                continue;
                            };
                            id == crate::alarm::ALARM_ENTITY_ID
                                && key.1.is_none()
                                && params.to.is_none_or(|to| to.matches(next))
                                && match &previous {
                                    Some(Scalar::Text(previous)) => {
                                        params.from.is_none_or(|from| from.matches(previous))
                                    }
                                    Some(_) => false,
                                    None => params.from.is_none() && params.to.is_some(),
                                }
                        }
                        _ => false,
                    };
                    if !satisfied {
                        continue;
                    }
                    let wait = match &node.kind {
                        NodeKind::TriggerState(params) => params.for_.as_deref().map(|text| {
                            // The definition was validated when the flow was stored.
                            (
                                params,
                                hold(text)
                                    .ok()
                                    .and_then(|d| chrono::Duration::from_std(d).ok()),
                            )
                        }),
                        _ => None,
                    };
                    match wait {
                        None => fires.push((flow.clone(), node.id.clone(), trigger.clone())),
                        Some((_, None)) => {}
                        Some((params, Some(period))) => arms.push((
                            format!("{}/{}", flow.id, node.id),
                            Hold {
                                flow: flow.id.clone(),
                                node: node.id.clone(),
                                kind: node.kind.clone(),
                                params: params.clone(),
                                edge: next.clone(),
                                info: trigger.clone(),
                                at: (self.now)() + period,
                            },
                        )),
                    }
                }
            }
        }
        self.holds.extend(arms);
        for (flow, node, trigger) in fires {
            self.fire(flow, node, Some(trigger));
        }
    }

    /// Fires a time trigger that came due at `due_at`, or records the run as skipped while the
    /// broker link is not online. A trigger with a catch-up window records the fire, so the
    /// next check does not repeat it.
    pub(super) fn fire_due(
        &mut self,
        flow: Flow,
        node: String,
        due_at: chrono::DateTime<chrono_tz::Tz>,
        online: bool,
    ) {
        if !online {
            self.hub
                .add_skipped_run_because(&flow.id, &node, "the broker link is offline");
            return;
        }
        if catch_up_window(&flow, &node) > 0 {
            self.hub.record_fired(&flow.id, &node, due_at.to_utc());
        }
        self.fire(flow, node, None);
    }

    /// Runs the catch-up check once its settle time is up, if the link is still online.
    pub(super) fn tick_catch_up(&mut self, now: chrono::DateTime<chrono_tz::Tz>) {
        if self.catch_up_settle.is_some_and(|at| at <= now) {
            self.catch_up_settle = None;
            if self.online() {
                self.catch_up(now);
            }
        }
    }

    /// For every time trigger with a catch-up window, fires its flow once when the trigger came
    /// due inside the window and no fire is recorded for that instant. Only the latest missed
    /// instant counts. A trigger with no marker yet is taken as caught up: the marker is seeded
    /// and nothing fires.
    fn catch_up(&mut self, now: chrono::DateTime<chrono_tz::Tz>) {
        let (lat, lon) = self.hub.house_point();
        let mut fires = Vec::new();
        for flow in &self.flows {
            for node in flow.triggers() {
                let minutes = node.kind.catch_up_minutes();
                if minutes == 0 {
                    continue;
                }
                let from = now - chrono::Duration::minutes(i64::from(minutes));
                let due = match &node.kind {
                    NodeKind::TriggerSchedule(p) => Schedule::parse(&p.cron)
                        .ok()
                        .and_then(|schedule| schedule.latest_in(&from, &now)),
                    NodeKind::TriggerSun(p) => {
                        latest_sun_fire_in(lat, lon, self.zone, p.which, p.offset(), from, now)
                    }
                    NodeKind::TriggerWakeUp(p) => {
                        let (schedules, _) = self.wake_up_inputs(p);
                        wake_up::latest_pre_ring_in(&schedules, p.before_minutes, &from, &now)
                    }
                    _ => None,
                };
                match (self.hub.fired_due(&flow.id, &node.id), due) {
                    (None, due) => {
                        self.hub
                            .record_fired(&flow.id, &node.id, due.unwrap_or(now).to_utc());
                    }
                    (Some(marker), Some(due)) if marker < due.timestamp() => {
                        self.hub.record_fired(&flow.id, &node.id, due.to_utc());
                        fires.push((flow.clone(), node.id.clone(), due));
                    }
                    _ => {}
                }
            }
        }
        for (flow, node, due) in fires {
            // No trigger value, like an on-time fire: the label only replaces the trigger
            // step's detail and never reaches the run's JSON or `{trigger}`.
            let label = format!("caught up: due {}", due.format("%H:%M"));
            self.fire_labelled(flow, node, None, Some(label));
        }
    }
}

/// The catch-up window of the time trigger `node` of `flow`, in minutes; 0 when it has none.
fn catch_up_window(flow: &Flow, node: &str) -> u32 {
    flow.nodes
        .iter()
        .find(|n| n.id == node)
        .map_or(0, |n| n.kind.catch_up_minutes())
}

/// Whether the reported `value` still satisfies a state trigger that waits on it: its `to`, its
/// bounds, or, with neither, the value the edge brought.
pub(super) fn still_holds(params: &TriggerStateParams, edge: &Scalar, value: &Scalar) -> bool {
    if params.to.is_some() {
        filter_matches(params.to.as_ref(), value)
    } else if let Some(inside) = params.in_bounds(value) {
        inside
    } else {
        value == edge
    }
}

fn filter_matches(filter: Option<&Value>, actual: &Scalar) -> bool {
    filter.is_none_or(|value| Scalar::from_json(value).as_ref() == Some(actual))
}
