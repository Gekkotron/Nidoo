//! The timed triggers: schedules, silences, holds, sun times and wake-up times.

use std::collections::BTreeMap;

use nidoo_api::TriggerInfo;
use nidoo_core::flow::wake_up;
use nidoo_core::flow::{FlowMode, NodeKind, Scalar, Schedule, window};
use serde_json::Value;

use super::events::still_holds;
use super::{Engine, Silent, Watched};
use crate::flows::schedule::{Armed, now_in};
use crate::flows::sun::{ArmedSun, next_sun_fire};
use crate::flows::wake_up_timer::ArmedWakeUp;
use nidoo_api::ConnectionStatus;

impl Engine {
    /// Arms every schedule node of an enabled flow that is not armed with the same expression
    /// yet, from now (never immediately), and disarms the rest: disabled, removed or edited.
    pub(super) fn arm_schedules(&mut self) {
        let now = now_in(&self.now, self.zone);
        let mut wanted = BTreeMap::new();
        for flow in &self.flows {
            for node in flow.triggers() {
                let NodeKind::TriggerSchedule(params) = &node.kind else {
                    continue;
                };
                wanted.insert(
                    format!("{}/{}", flow.id, node.id),
                    (node.id.clone(), params.cron.clone()),
                );
            }
        }
        self.schedules.retain(|key, armed| {
            wanted
                .get(key)
                .is_some_and(|(node, cron)| *node == armed.node && *cron == armed.cron)
        });
        for (key, (node, cron)) in wanted {
            if self.schedules.contains_key(&key) {
                continue;
            }
            // The definition was validated when the flow was stored.
            let Ok(schedule) = Schedule::parse(&cron) else {
                continue;
            };
            if let Some(at) = schedule.next_after(&now) {
                self.schedules.insert(
                    key,
                    Armed {
                        node,
                        at,
                        schedule,
                        cron,
                    },
                );
            }
        }
    }

    /// Arms every silent node of an enabled flow that is not armed with the same entity and
    /// duration yet, counting from now, and disarms the rest: disabled, removed or edited. A
    /// node armed with the same parameters keeps its clock, so renaming the flow does not
    /// restart it.
    pub(super) fn arm_silents(&mut self) {
        let now = (self.now)();
        let mut wanted = BTreeMap::new();
        for flow in &self.flows {
            for node in flow.triggers() {
                let NodeKind::TriggerSilent(params) = &node.kind else {
                    continue;
                };
                // The definition was validated when the flow was stored.
                let Ok(period) = window(&params.for_) else {
                    continue;
                };
                let Ok(period) = chrono::Duration::from_std(period) else {
                    continue;
                };
                wanted.insert(
                    format!("{}/{}", flow.id, node.id),
                    (
                        node.id.clone(),
                        params.entity.clone(),
                        params.for_.clone(),
                        period,
                    ),
                );
            }
        }
        self.silents.retain(|key, armed| {
            wanted.get(key).is_some_and(|(node, entity, for_, _)| {
                *node == armed.node && *entity == armed.entity && *for_ == armed.for_
            })
        });
        for (key, (node, entity, for_, period)) in wanted {
            self.silents.entry(key).or_insert(Silent {
                node,
                entity,
                for_,
                period,
                since: now,
                fired: false,
            });
        }
    }

    /// Fires every silent node whose entity stayed silent for its duration, once. Nothing fires
    /// while the broker link is not online: no report could arrive.
    ///
    /// A link that bounced since the clocks last restarted (the `Online` event may be handled
    /// late or lost) restarts them instead of firing: no report could arrive while it was down.
    /// A due clock whose flow is busy in `single` mode waits for that run to end.
    pub(super) fn tick_silents(&mut self) {
        if !self.online() {
            return;
        }
        if self.silent_epoch != self.hub.link_epoch() {
            self.restart_silents();
            return;
        }
        let now = (self.now)();
        let due: Vec<String> = self
            .silents
            .iter()
            .filter(|(key, armed)| {
                !armed.fired && armed.since + armed.period <= now && !self.silent_blocked(key)
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in due {
            let Some(armed) = self.silents.get_mut(&key) else {
                continue;
            };
            armed.fired = true;
            let node = armed.node.clone();
            let trigger = TriggerInfo {
                entity: Some(armed.entity.clone()),
                field: None,
                value: Value::String(armed.for_.clone()),
                previous: Value::Null,
                data: Default::default(),
            };
            let flow_id = key.split('/').next().unwrap_or_default();
            let Some(flow) = self.flows.iter().find(|f| f.id == flow_id).cloned() else {
                continue;
            };
            self.fire(flow, node, Some(trigger));
        }
    }

    /// Whether the flow of silent clock `key` is running in `single` mode, so a fire would only
    /// be recorded as skipped.
    pub(super) fn silent_blocked(&self, key: &str) -> bool {
        let flow_id = key.split('/').next().unwrap_or_default();
        self.active.contains_key(flow_id)
            && self
                .flows
                .iter()
                .any(|f| f.id == flow_id && f.mode == FlowMode::Single)
    }

    /// Restarts every silent clock from now: the link came back or reports may have been lost.
    pub(super) fn restart_silents(&mut self) {
        self.silent_epoch = self.hub.link_epoch();
        let now = (self.now)();
        for armed in self.silents.values_mut() {
            armed.since = now;
            armed.fired = false;
        }
    }

    /// Drops the holds whose flow is gone, disabled or whose node was edited.
    pub(super) fn keep_holds(&mut self) {
        let flows = &self.flows;
        self.holds.retain(|_, hold| {
            flows.iter().any(|flow| {
                flow.id == hold.flow
                    && flow
                        .triggers()
                        .iter()
                        .any(|node| node.id == hold.node && node.kind == hold.kind)
            })
        });
    }

    /// Drops the holds of `key` that the reported value `value` no longer satisfies.
    pub(super) fn release_holds(&mut self, id: &str, key: &Watched, value: &Scalar) {
        self.holds.retain(|_, hold| {
            hold.params.entity != id
                || hold.params.field != key.1
                || still_holds(&hold.params, &hold.edge, value)
        });
    }

    /// Fires every hold whose wait is over and whose value is still the one it waited on, and
    /// drops them all. Nothing fires while the broker link is not online.
    pub(super) fn tick_holds(&mut self) {
        let now = (self.now)();
        let due: Vec<String> = self
            .holds
            .iter()
            .filter(|(_, hold)| hold.at <= now)
            .map(|(key, _)| key.clone())
            .collect();
        for key in due {
            let Some(hold) = self.holds.remove(&key) else {
                continue;
            };
            if !self.online() {
                continue;
            }
            let current = self
                .hub
                .entity_value(&hold.params.entity, hold.params.field.as_deref());
            if !current.is_some_and(|v| still_holds(&hold.params, &hold.edge, &v)) {
                continue;
            }
            let Some(flow) = self.flows.iter().find(|f| f.id == hold.flow).cloned() else {
                continue;
            };
            self.fire(flow, hold.node, Some(hold.info));
        }
    }

    /// The `StateTouched` receiver lagged: reports of any entity may be missing.
    pub(super) fn seen_lagged(&mut self) {
        self.restart_silents();
    }

    /// Arms every sun node of an enabled flow that is not armed for the same event and offset
    /// yet, and disarms the rest: disabled, removed or edited. A node whose next event is more
    /// than seven days out (polar night, midnight sun) stays disarmed until the next reload.
    pub(super) fn arm_suns(&mut self) {
        let now = now_in(&self.now, self.zone);
        let (lat, lon) = self.hub.house_point();
        let mut wanted = BTreeMap::new();
        for flow in &self.flows {
            for node in flow.triggers() {
                let NodeKind::TriggerSun(params) = &node.kind else {
                    continue;
                };
                wanted.insert(
                    format!("{}/{}", flow.id, node.id),
                    (
                        flow.id.clone(),
                        node.id.clone(),
                        params.which,
                        params.offset(),
                    ),
                );
            }
        }
        self.sun_timers.retain(|key, armed| {
            wanted.get(key).is_some_and(|(_, node, which, offset)| {
                *node == armed.node && *which == armed.which && *offset == armed.offset_minutes
            })
        });
        for (key, (flow, node, which, offset)) in wanted {
            if self.sun_timers.contains_key(&key) {
                continue;
            }
            match next_sun_fire(lat, lon, self.zone, which, offset, now) {
                Some(at) => {
                    self.sun_timers.insert(
                        key,
                        ArmedSun {
                            node,
                            at,
                            which,
                            offset_minutes: offset,
                        },
                    );
                }
                None => tracing::warn!(
                    flow = %flow,
                    node = %node,
                    "sun flow disarmed: next event more than 7 days out or does not exist"
                ),
            }
        }
    }

    /// Fires every sun node whose event is due and re-arms it for the next one, skipping while
    /// the broker link is not online like `tick`. Events missed while the hub was busy are
    /// never replayed: the next one is searched from now.
    pub(super) fn tick_suns(&mut self, now: chrono::DateTime<chrono_tz::Tz>) {
        let (lat, lon) = self.hub.house_point();
        let due: Vec<String> = self
            .sun_timers
            .iter()
            .filter(|(_, armed)| armed.at <= now)
            .map(|(key, _)| key.clone())
            .collect();
        let online = *self.hub.connection().borrow() == ConnectionStatus::Online;
        for key in due {
            let Some(armed) = self.sun_timers.get_mut(&key) else {
                continue;
            };
            let node = armed.node.clone();
            let due_at = armed.at;
            let next = next_sun_fire(lat, lon, self.zone, armed.which, armed.offset_minutes, now);
            match next {
                Some(at) => armed.at = at,
                None => {
                    self.sun_timers.remove(&key);
                }
            }
            let flow_id = key.split('/').next().unwrap_or_default();
            let Some(flow) = self.flows.iter().find(|f| f.id == flow_id).cloned() else {
                continue;
            };
            self.fire_due(flow, node, due_at, online);
        }
    }

    /// The alarms a wake-up node follows and the fingerprint of what its pre-ring depends on.
    pub(super) fn wake_up_inputs(
        &self,
        params: &nidoo_core::flow::TriggerWakeUpParams,
    ) -> (Vec<nidoo_core::flow::Schedule>, String) {
        let found = wake_up::alarm_schedules(&self.flows, &params.alarms);
        let mut parts = vec![params.before_minutes.to_string(), params.alarms.join(",")];
        parts.extend(found.iter().map(|(id, cron, _)| format!("{id}={cron}")));
        let schedules = found.into_iter().map(|(_, _, schedule)| schedule).collect();
        (schedules, parts.join("|"))
    }

    /// Arms every wake-up node of an enabled flow for the next pre-ring of its alarms and
    /// disarms the rest. A node whose alarms and lead time are unchanged keeps its instant;
    /// otherwise it is re-armed from now. No alarm means no timer.
    pub(super) fn arm_wake_ups(&mut self) {
        let now = now_in(&self.now, self.zone);
        let mut wanted = BTreeMap::new();
        for flow in &self.flows {
            for node in flow.triggers() {
                let NodeKind::TriggerWakeUp(params) = &node.kind else {
                    continue;
                };
                let (schedules, fingerprint) = self.wake_up_inputs(params);
                wanted.insert(
                    format!("{}/{}", flow.id, node.id),
                    (
                        node.id.clone(),
                        params.before_minutes,
                        schedules,
                        fingerprint,
                    ),
                );
            }
        }
        // An existing entry whose inputs changed is re-armed; what it last fired is kept.
        let mut carried: BTreeMap<String, Option<chrono::DateTime<chrono_tz::Tz>>> =
            BTreeMap::new();
        self.wake_timers.retain(|key, armed| {
            let keep = wanted
                .get(key)
                .is_some_and(|(_, _, _, fingerprint)| *fingerprint == armed.fingerprint);
            if !keep && wanted.contains_key(key) {
                carried.insert(key.clone(), armed.last_fired);
            }
            keep
        });
        let mut fires = Vec::new();
        for (key, (node, before, schedules, fingerprint)) in wanted {
            if self.wake_timers.contains_key(&key) {
                continue;
            }
            let mut last_fired = None;
            if let Some(previous) = carried.get(&key) {
                last_fired = *previous;
                // The new pre-ring may already be behind us while the ring is still ahead:
                // fire now, unless the node already fired within its lead time.
                let lead = chrono::TimeDelta::minutes(i64::from(before));
                if wake_up::ring_within(&schedules, before, &now).is_some()
                    && last_fired.is_none_or(|at| at < now - lead)
                {
                    fires.push((key.clone(), node.clone()));
                    last_fired = Some(now);
                }
            }
            if let Some(at) = wake_up::next_pre_ring(&schedules, before, &now) {
                self.wake_timers.insert(
                    key,
                    ArmedWakeUp {
                        node,
                        at,
                        fingerprint,
                        last_fired,
                    },
                );
            }
        }
        if !fires.is_empty() {
            let online = self.online();
            for (key, node) in fires {
                if let Some(flow) = key
                    .split_once('/')
                    .and_then(|(id, _)| self.flows.iter().find(|f| f.id == id).cloned())
                {
                    self.fire_due(flow, node, now, online);
                }
            }
        }
    }

    /// Fires every wake-up node whose pre-ring is due and re-arms it for the next one,
    /// skipping while the broker link is not online like `tick`. A pre-ring missed while the
    /// hub was busy is never replayed: the next one is searched from the later of the missed
    /// instant and now.
    pub(super) fn tick_wake_ups(&mut self, now: chrono::DateTime<chrono_tz::Tz>) {
        let due: Vec<String> = self
            .wake_timers
            .iter()
            .filter(|(_, armed)| armed.at <= now)
            .map(|(key, _)| key.clone())
            .collect();
        let online = *self.hub.connection().borrow() == ConnectionStatus::Online;
        for key in due {
            let Some((flow_id, _)) = key.split_once('/') else {
                continue;
            };
            let Some(flow) = self.flows.iter().find(|f| f.id == flow_id).cloned() else {
                self.wake_timers.remove(&key);
                continue;
            };
            let Some(armed) = self.wake_timers.get(&key) else {
                continue;
            };
            let node = armed.node.clone();
            let due_at = armed.at;
            let from = armed.at.max(now);
            let params = flow.nodes.iter().find_map(|n| match &n.kind {
                NodeKind::TriggerWakeUp(p) if n.id == node => Some(p.clone()),
                _ => None,
            });
            let next = params.and_then(|p| {
                let (schedules, _) = self.wake_up_inputs(&p);
                wake_up::next_pre_ring(&schedules, p.before_minutes, &from)
            });
            match (next, self.wake_timers.get_mut(&key)) {
                (Some(at), Some(armed)) => {
                    armed.at = at;
                    if online {
                        armed.last_fired = Some(now);
                    }
                }
                _ => {
                    self.wake_timers.remove(&key);
                }
            }
            self.fire_due(flow, node, due_at, online);
        }
    }
}
