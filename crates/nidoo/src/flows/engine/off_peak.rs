//! The off-peak trigger: following the meter's tariff and firing on its edges.

use nidoo_api::TriggerInfo;
use nidoo_core::flow::{Flow, NodeKind, OffPeakEdge};
use serde_json::Value;

use super::{Engine, OFF_PEAK_SETTLE};
use crate::flows::schedule::now_in;
use crate::home::OffPeakNow;
use nidoo_api::ConnectionStatus;

impl Engine {
    /// The off-peak device's entity id, when one is set.
    pub(super) fn off_peak_device(&self) -> Option<String> {
        self.hub
            .home_settings()
            .off_peak_device
            .map(|device| device.entity)
    }

    pub(super) fn online(&self) -> bool {
        *self.hub.connection().borrow() == ConnectionStatus::Online
    }

    /// Resolves off-peak now and re-arms the boundary timer.
    fn off_peak_resolve(&mut self) -> OffPeakNow {
        let now = self.hub.off_peak_now(now_in(&self.now, self.zone));
        self.off_peak_timer = now.next_boundary;
        now
    }

    /// Events were missed: values seen before may be stale. A device's answer is forgotten and
    /// seeded again by its next report, or a minute later.
    pub(super) fn events_lagged(&mut self) {
        self.hub.note_engine_lag(crate::clock::now());
        // The `Online` event may be among the missed ones.
        self.restart_silents();
        self.known.clear();
        self.confirmed_unknown.clear();
        if self.off_peak_device().is_some() {
            self.off_peak_base = None;
        }
        if self.online() {
            self.off_peak_settle = Some(now_in(&self.now, self.zone) + OFF_PEAK_SETTLE);
        }
    }

    /// The link dropped: the device's next reading may be a replay, so its answer is forgotten.
    /// The windows' answer is kept (nothing replays a clock), so an edge during the outage is
    /// recorded as skipped.
    pub(super) fn off_peak_lost(&mut self) {
        if self.off_peak_device().is_some() {
            self.off_peak_base = None;
        }
        self.off_peak_settle = None;
    }

    /// The answer to start from without firing, `None` to wait. Only while online. With a
    /// device, only from a usable reading seen since the last seed: before its report the
    /// windows (or a pre-drop registry value) may disagree with it, and its first report would
    /// look like a change.
    fn off_peak_seed_value(&self, now: &OffPeakNow) -> Option<bool> {
        if !self.online() {
            return None;
        }
        match self.off_peak_device() {
            None => Some(now.off_peak),
            Some(_) if self.off_peak_base.is_some() && now.device.is_some() => Some(now.off_peak),
            Some(_) => None,
        }
    }

    /// A settings change: takes the new answer as the starting point, never fires.
    pub(super) fn off_peak_reseed(&mut self) {
        let now = self.off_peak_resolve();
        self.off_peak_base = self.off_peak_seed_value(&now);
    }

    /// A flow save: re-arms the boundary timer and seeds an unseeded base; a seeded one is
    /// kept, so an edge being processed is not swallowed.
    pub(super) fn off_peak_reload(&mut self) {
        let now = self.off_peak_resolve();
        if self.off_peak_base.is_none() {
            self.off_peak_base = self.off_peak_seed_value(&now);
        }
    }

    /// Re-reads the answer. Unseeded, it seeds when `seed` (a fresh device report); seeded, a
    /// different answer fires the matching `trigger.off_peak` nodes.
    pub(super) fn off_peak_check(&mut self, seed: bool) {
        let now = self.off_peak_resolve();
        match self.off_peak_base {
            None if seed => self.off_peak_base = Some(now.off_peak),
            Some(previous) if previous != now.off_peak => {
                self.off_peak_base = Some(now.off_peak);
                self.fire_off_peak(&now);
            }
            _ => {}
        }
    }

    /// Fires every enabled flow's `trigger.off_peak` on the edge `now` crossed, once per flow;
    /// recorded as skipped while the broker link is not online, like a schedule tick.
    fn fire_off_peak(&mut self, now: &OffPeakNow) {
        let edge = if now.off_peak {
            OffPeakEdge::Start
        } else {
            OffPeakEdge::End
        };
        let other = if now.off_peak { "end" } else { "start" };
        let fires: Vec<(Flow, String)> = self
            .flows
            .iter()
            .filter_map(|flow| {
                let node = flow.triggers().into_iter().find(
                    |node| matches!(&node.kind, NodeKind::TriggerOffPeak(p) if p.edge == edge),
                )?;
                Some((flow.clone(), node.id.clone()))
            })
            .collect();
        let online = self.online();
        for (flow, node) in fires {
            if online {
                let trigger = TriggerInfo {
                    entity: now.device.clone(),
                    field: None,
                    value: Value::String(edge.wire_name().to_owned()),
                    previous: Value::String(other.to_owned()),
                    data: Default::default(),
                };
                self.fire(flow, node, Some(trigger));
            } else {
                self.hub
                    .add_skipped_run_because(&flow.id, &node, "the broker link is offline");
            }
        }
    }

    /// Runs the off-peak timers that are due: the settle timer seeds a base no device report
    /// set, the boundary timer re-reads the answer (seeding it when no device is set).
    pub(super) fn tick_off_peak(&mut self) {
        let now = now_in(&self.now, self.zone);
        if self.off_peak_settle.is_some_and(|at| at <= now) {
            self.off_peak_settle = None;
            if self.off_peak_base.is_none() && self.online() {
                self.off_peak_check(true);
            }
        }
        if self.off_peak_timer.is_some_and(|at| at <= now) {
            let seed = self.online() && self.off_peak_device().is_none();
            self.off_peak_check(seed);
        }
    }
}
