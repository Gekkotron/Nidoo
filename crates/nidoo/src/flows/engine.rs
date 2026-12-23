//! The flow engine: turns state changes and manual requests into runs.
//!
//! Boot and reconnect safety is the point of the `known` map. The broker replays every retained
//! state when the hub (re)connects, and those replays must never start a run: a light switching
//! because the hub restarted is worse than a light that misses one trigger. So a trigger only
//! fires on a change between two values the engine itself has seen, and the map is emptied
//! whenever the link drops or the engine falls behind the event stream. Every report of a
//! watched entity (changed or not) missing from the map seeds it silently again, so an
//! identical retained replay arms the entity without firing.
//!
//! Values are tracked per (entity, field): a trigger on a vacuum's battery and one on its state
//! fire independently, each on a change of its own value.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use nidoo_api::{RunStatus, StepOutcome, StepView, TriggerInfo, WsEvent};
use nidoo_core::flow::{
    BACKUP_OK_PORT, BACKUP_PARTIAL_PORT, Flow, FlowMode, Node, NodeKind, Scalar,
    TriggerStateParams, field_scalar, headline_scalar,
};
use nidoo_core::model::StateValue;
use serde_json::Value;
use tokio::sync::{broadcast, mpsc};
use tokio::task::{AbortHandle, JoinSet};

use super::EngineRequest;
use super::schedule::{Armed, Now, now_in, rearm, timer_clock};
use super::sun::ArmedSun;
use super::wake_up_timer::ArmedWakeUp;
use crate::clock;
use crate::health_watch::HealthEntry;
use crate::hub::{Hub, StateTouched};
use nidoo_api::ConnectionStatus;

mod actions;
mod climate;
mod events;
mod logic;
mod nodes;
mod off_peak;
mod timers;
mod triggers;

use nodes::{averaged_windows, run_node};

/// How long after the link comes back the off-peak base is seeded when no device report did.
const OFF_PEAK_SETTLE: chrono::Duration = chrono::Duration::seconds(60);

/// How long after the hub starts, or the link comes back, the catch-up check waits: the broker
/// replays the retained flows and markers first, so a fire already recorded is never repeated.
const CATCH_UP_SETTLE: chrono::Duration = chrono::Duration::seconds(10);

/// The port a `limit` node reports when it holds the run back; `execute` follows no edge then.
const LIMITED: &str = "limited";

/// What a finished run task reports: the flow, the run and how it ended.
type Finished = (String, String, RunStatus);

/// A run in progress; at most one per flow.
struct Active {
    run_id: String,
    /// The definition the run started with; a changed definition cancels the run.
    flow: Flow,
    abort: AbortHandle,
    /// The task's id, to find the run again when the task panics.
    task: tokio::task::Id,
}

/// Runs the engine until `requests` closes. Subscribes to the hub's events itself; the hub
/// starts it through `Hub::start_engine`, which subscribes earlier so no event is missed.
pub async fn run(hub: Arc<Hub>, requests: mpsc::UnboundedReceiver<EngineRequest>) {
    let events = hub.subscribe();
    let seen = hub.subscribe_state_touched();
    let health = hub.subscribe_health_entries();
    run_with(hub, events, seen, health, requests).await;
}

/// [`run`] with the event subscription already taken.
pub(super) async fn run_with(
    hub: Arc<Hub>,
    mut events: broadcast::Receiver<WsEvent>,
    mut seen: broadcast::Receiver<StateTouched>,
    mut health: broadcast::Receiver<HealthEntry>,
    mut requests: mpsc::UnboundedReceiver<EngineRequest>,
) {
    let mut engine = Engine {
        hub: Arc::clone(&hub),
        flows: Vec::new(),
        known: BTreeMap::new(),
        watched: BTreeSet::new(),
        confirmed_unknown: BTreeSet::new(),
        active: BTreeMap::new(),
        keep: BTreeSet::new(),
        tasks: JoinSet::new(),
        zone: hub.zone(),
        now: timer_clock(),
        schedules: BTreeMap::new(),
        silents: BTreeMap::new(),
        silent_epoch: hub.link_epoch(),
        holds: BTreeMap::new(),
        health_queue: Vec::new(),
        sun_timers: BTreeMap::new(),
        wake_timers: BTreeMap::new(),
        off_peak_base: None,
        off_peak_timer: None,
        off_peak_settle: None,
        catch_up_settle: None,
    };
    if engine.online() {
        engine.catch_up_settle = Some(now_in(&engine.now, engine.zone) + CATCH_UP_SETTLE);
    }
    engine.reload();
    loop {
        // Here rather than where a run ends: a reload or the link coming back also frees entries.
        engine.fire_health_queue();
        let deadline = engine.next_deadline();
        // Requests first: a flow saved before the state it watches changes must be armed
        // before that change is looked at. Finished runs before events: a run that is over must
        // not count as active for a trigger in the same iteration.
        tokio::select! {
            biased;
            request = requests.recv() => {
                let Some(request) = request else { return };
                let mut pending = vec![request];
                // Coalesce a burst of edits into one reload.
                while let Ok(next) = requests.try_recv() {
                    if next != EngineRequest::Reload
                        || pending.last() != Some(&EngineRequest::Reload)
                    {
                        pending.push(next);
                    }
                }
                for request in pending {
                    engine.handle_request(request);
                }
            }
            Some(joined) = engine.tasks.join_next_with_id(), if !engine.tasks.is_empty() => {
                engine.run_finished(joined);
            }
            // Before the events: a tick that is due is not held back by a busy event stream.
            () = sleep_until_deadline(deadline), if deadline.is_some() => {
                // One reading for every timer, so a tick and the catch-up check cannot disagree
                // about which side of `now` an instant falls on.
                let now = now_in(&engine.now, engine.zone);
                engine.tick(now);
                engine.tick_silents();
                engine.tick_holds();
                engine.tick_suns(now);
                engine.tick_wake_ups(now);
                engine.tick_off_peak();
                engine.tick_catch_up(now);
            }
            event = events.recv() => match event {
                Ok(event) => engine.handle_event(event),
                Err(broadcast::error::RecvError::Lagged(missed)) => {
                    tracing::warn!(missed, "flow engine lagged behind the events, forgetting values");
                    engine.events_lagged();
                }
                Err(broadcast::error::RecvError::Closed) => return,
            },
            // After the events, so a change is stored by `StateChanged` first. Every message on
            // an entity's state topic, read or not: it re-seeds an unseeded value, restarts that
            // entity's silent clocks and confirms a value that is still unknown.
            seen = seen.recv() => match seen {
                Ok(seen) => engine.state_touched(&seen),
                // Reports may have been missed: no entity can be called silent from here.
                Err(broadcast::error::RecvError::Lagged(_)) => engine.seen_lagged(),
                Err(broadcast::error::RecvError::Closed) => return,
            },
            entry = health.recv() => match entry {
                Ok(entry) => engine.health_entered(&entry),
                Err(broadcast::error::RecvError::Lagged(missed)) => {
                    tracing::warn!(missed, "device health entries were lost");
                }
                Err(broadcast::error::RecvError::Closed) => return,
            },
        }
    }
}

/// Sleeps until `deadline`; never completes without one (the select branch is disabled then).
async fn sleep_until_deadline(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

/// A `trigger.silent` node's clock: it runs from `since`, which every report of the entity
/// restarts, and fires once when it reaches `period`.
struct Silent {
    node: String,
    entity: String,
    /// The node's `for` text, to tell an edited node from an unchanged one.
    for_: String,
    period: chrono::Duration,
    since: chrono::DateTime<chrono::Utc>,
    /// Set when the clock fired; cleared by the next report. A due clock whose flow is busy in
    /// `single` mode does not fire (and stays unset) until that run ends.
    fired: bool,
}

/// A `trigger.state` edge waiting out its `for`: it fires at `at` if the value still holds.
struct Hold {
    flow: String,
    node: String,
    /// The node's kind when armed, to tell an edited node from an unchanged one.
    kind: NodeKind,
    params: TriggerStateParams,
    /// The value the edge brought, which a trigger with no `to`, `above` or `below` must keep.
    edge: Scalar,
    info: TriggerInfo,
    at: chrono::DateTime<chrono::Utc>,
}

/// A device health entry waiting for its flow to be free: each entry gets a run of its own.
struct HealthFire {
    flow: String,
    node: String,
    /// The node's kind when queued, to tell an edited node from an unchanged one.
    kind: NodeKind,
    info: TriggerInfo,
}

struct Engine {
    hub: Arc<Hub>,
    /// The house time zone schedules run in.
    zone: chrono_tz::Tz,
    now: Now,
    /// Armed schedule nodes, keyed `"{flow}/{node}"`.
    schedules: BTreeMap<String, Armed>,
    /// Armed silent nodes, keyed `"{flow}/{node}"`.
    silents: BTreeMap<String, Silent>,
    /// The hub's [`Hub::link_epoch`] the silent clocks were last restarted in. A different one
    /// while online means the link bounced and the clocks are from before it.
    silent_epoch: u64,
    /// `trigger.state` holds in progress, keyed `"{flow}/{node}"`.
    holds: BTreeMap<String, Hold>,
    /// `trigger.device_health` entries not fired yet, oldest first.
    health_queue: Vec<HealthFire>,
    /// Armed sun nodes, keyed `"{flow}/{node}"`.
    sun_timers: BTreeMap<String, ArmedSun>,
    /// Armed wake-up nodes, keyed `"{flow}/{node}"`.
    wake_timers: BTreeMap<String, ArmedWakeUp>,
    /// The off-peak answer `trigger.off_peak` compares against; `None` until seeded. Seeding
    /// never fires: boot, a reconnect replay, a flow save or a settings change only set it.
    off_peak_base: Option<bool>,
    /// The next off-peak window start or end, when the answer may change by the clock.
    off_peak_timer: Option<chrono::DateTime<chrono_tz::Tz>>,
    /// A minute after the link comes back: seeds the base if no device report did by then.
    off_peak_settle: Option<chrono::DateTime<chrono_tz::Tz>>,
    /// When the next catch-up check runs: a few seconds after the hub starts or the link comes
    /// back online, never after an edit.
    catch_up_settle: Option<chrono::DateTime<chrono_tz::Tz>>,
    /// Valid and enabled flows.
    flows: Vec<Flow>,
    /// The last value seen for every (entity, field) a trigger watches; `None` inside means
    /// the value was absent when last seen. Absent means never seen since the last reset.
    known: BTreeMap<Watched, Option<Scalar>>,
    /// The values watched as of the last reload. Kept apart from `known` because a
    /// disconnect empties `known` while the watched set stays: those values must stay
    /// unseeded until the broker's replay shows them, not be re-seeded from stale values.
    watched: BTreeSet<Watched>,
    /// Watched values that a report of their entity showed to be unknown, as opposed to unknown
    /// because nothing was seen yet. A value appearing out of this state is a real first value
    /// and fires a `trigger.state` with a `to`. Cleared with `known`.
    confirmed_unknown: BTreeSet<Watched>,
    active: BTreeMap<String, Active>,
    /// `(flow, run)` pairs whose run disabled its own flow with a `flow.enable` node: that run
    /// survives the reload the disable causes. Forgotten when the run ends.
    keep: BTreeSet<(String, String)>,
    tasks: JoinSet<Finished>,
}

/// A value a trigger watches: an entity and a field of its state (`None` for its headline value).
type Watched = (String, Option<String>);

/// The value `field` names in `value` of an entity of discovery `component`: its headline value
/// when `None`.
fn watched_value(component: &str, value: &StateValue, field: Option<&str>) -> Option<Scalar> {
    match field {
        None => headline_scalar(component, value),
        Some(field) => field_scalar(value, field),
    }
}

/// Whether two definitions of a flow do the same thing: they may differ only in how the UI
/// presents the flow (`name`, `description`, `area`, `labels`), so renaming it, moving it to
/// another room or relabelling it never cancels its run.
fn same_behaviour(a: &Flow, b: &Flow) -> bool {
    let behaviour = |flow: &Flow| Flow {
        name: String::new(),
        description: None,
        area: None,
        labels: Vec::new(),
        ..flow.clone()
    };
    behaviour(a) == behaviour(b)
}

impl Engine {
    fn handle_request(&mut self, request: EngineRequest) {
        match request {
            EngineRequest::Reload => self.reload(),
            EngineRequest::Run {
                flow_id,
                run_id,
                node,
            } => self.run_manual(&flow_id, run_id, node),
            EngineRequest::KeepRun { flow_id, run_id } => {
                self.keep.insert((flow_id, run_id));
            }
        }
    }

    /// Re-reads the definitions, seeds the values of newly watched entities from the hub (so a
    /// flow written while the entity already has a value fires on its very next change) and
    /// cancels runs whose flow was removed, disabled or changed in what it does.
    fn reload(&mut self) {
        let definitions = self.hub.flow_definitions();
        self.flows = definitions
            .iter()
            .filter(|flow| flow.enabled)
            .cloned()
            .collect();
        let watched = self.watched_values();
        self.known.retain(|key, _| watched.contains(key));
        self.confirmed_unknown.retain(|key| watched.contains(key));
        // Seed only what became watched now, and only while the link is up: otherwise the
        // registry may hold pre-drop values and the broker's replay would look like a change.
        let online = *self.hub.connection().borrow() == ConnectionStatus::Online;
        if online {
            for key in watched.difference(&self.watched) {
                let scalar = self.hub.entity_value(&key.0, key.1.as_deref());
                self.known.insert(key.clone(), scalar);
            }
        }
        self.watched = watched;
        self.hub.set_averaged(averaged_windows(&self.flows));
        let stale: Vec<String> = self
            .active
            .iter()
            .filter(|(id, active)| {
                let unchanged = self
                    .flows
                    .iter()
                    .any(|f| f.id == **id && same_behaviour(f, &active.flow));
                !(unchanged || self.survives_self_disable(id, active, &definitions))
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in stale {
            self.cancel(&id);
        }
        self.arm_schedules();
        self.arm_silents();
        self.keep_holds();
        self.keep_health_queue();
        self.arm_suns();
        self.arm_wake_ups();
        self.off_peak_reload();
        // Disabled flows keep their counts: only a removed or edited node forgets them.
        let mut limits = BTreeMap::new();
        for flow in &definitions {
            for node in &flow.nodes {
                if let NodeKind::Limit(params) = &node.kind {
                    limits.insert(
                        (flow.id.clone(), node.id.clone()),
                        (params.max, params.per.clone()),
                    );
                }
            }
        }
        self.hub.limit_retain(&limits);
    }

    /// Whether `active` is a run that disabled its own flow (announced by `KeepRun`) and whose
    /// flow behaves like the definition it started with but for `enabled`.
    fn survives_self_disable(&self, id: &str, active: &Active, definitions: &[Flow]) -> bool {
        if !self.keep.contains(&(id.to_owned(), active.run_id.clone())) {
            return false;
        }
        let enabled = |flow: &Flow| Flow {
            enabled: true,
            ..flow.clone()
        };
        definitions
            .iter()
            .any(|f| f.id == id && same_behaviour(&enabled(f), &enabled(&active.flow)))
    }

    /// When the timer branch should wake: the earliest armed tick, sun event or silent clock, as
    /// a tokio instant.
    fn next_deadline(&self) -> Option<tokio::time::Instant> {
        let silent = if !self.online() {
            None
        } else if self.silent_epoch != self.hub.link_epoch() {
            // The next tick restarts the clocks.
            Some((self.now)())
        } else {
            self.silents
                .iter()
                .filter(|(key, armed)| {
                    let due = armed.since + armed.period;
                    // A due clock behind a busy `single` flow wakes up when the run ends.
                    !armed.fired && !(due <= (self.now)() && self.silent_blocked(key))
                })
                .map(|(_, armed)| armed.since + armed.period)
                .min()
        };
        let at = self
            .schedules
            .values()
            .map(|armed| armed.at.to_utc())
            .chain(self.sun_timers.values().map(|armed| armed.at.to_utc()))
            .chain(self.wake_timers.values().map(|armed| armed.at.to_utc()))
            .chain(self.off_peak_timer.map(|at| at.to_utc()))
            .chain(self.off_peak_settle.map(|at| at.to_utc()))
            .chain(self.catch_up_settle.map(|at| at.to_utc()))
            .chain(silent)
            .chain(self.holds.values().map(|hold| hold.at))
            .min()?;
        let wait = (at - (self.now)())
            .to_std()
            .unwrap_or(std::time::Duration::ZERO);
        Some(tokio::time::Instant::now() + wait)
    }

    /// Fires every schedule whose tick is due and re-arms it for the next one. A tick while the
    /// broker link is not online is recorded as skipped instead: commands could not go out.
    fn tick(&mut self, now: chrono::DateTime<chrono_tz::Tz>) {
        let due: Vec<String> = self
            .schedules
            .iter()
            .filter(|(_, armed)| armed.at <= now)
            .map(|(key, _)| key.clone())
            .collect();
        let online = *self.hub.connection().borrow() == ConnectionStatus::Online;
        for key in due {
            let Some(armed) = self.schedules.get_mut(&key) else {
                continue;
            };
            let node = armed.node.clone();
            let due_at = armed.at;
            let next = rearm(&armed.schedule, armed.at, now);
            match next {
                Some(at) => armed.at = at,
                None => {
                    self.schedules.remove(&key);
                }
            }
            let flow_id = key.split('/').next().unwrap_or_default();
            let Some(flow) = self.flows.iter().find(|f| f.id == flow_id).cloned() else {
                continue;
            };
            self.fire_due(flow, node, due_at, online);
        }
    }

    /// Starts a run for a satisfied trigger, honouring the flow's mode when one is active.
    fn fire(&mut self, flow: Flow, node_id: String, trigger: Option<TriggerInfo>) {
        self.fire_labelled(flow, node_id, trigger, None);
    }

    /// [`Self::fire`], with `label` as the trigger step's detail when set (a catch-up run).
    fn fire_labelled(
        &mut self,
        flow: Flow,
        node_id: String,
        trigger: Option<TriggerInfo>,
        label: Option<String>,
    ) {
        if self.active.contains_key(&flow.id) {
            match flow.mode {
                nidoo_core::flow::FlowMode::Single => {
                    self.hub.add_skipped_run(&flow.id, &node_id, trigger);
                    return;
                }
                nidoo_core::flow::FlowMode::Restart => self.cancel(&flow.id),
            }
        }
        let run = match self.hub.begin_run(&flow.id, trigger.clone()) {
            Ok(run) => run,
            Err(err) => {
                tracing::warn!(flow = %flow.id, error = %err, "could not begin a run");
                return;
            }
        };
        self.spawn(flow, run.id, node_id, trigger, label);
    }

    /// Executes a run the hub created for a manual request, from the Manual card `node` or the
    /// flow's first trigger. A card press on a `restart` flow replaces the active run.
    fn run_manual(&mut self, flow_id: &str, run_id: String, node: Option<String>) {
        let flow = self.flows.iter().find(|f| f.id == flow_id).cloned();
        let start = node
            .clone()
            .or_else(|| flow.as_ref()?.triggers().first().map(|n| n.id.clone()));
        match (flow, start) {
            (Some(flow), Some(start)) => {
                if self.active.contains_key(flow_id) {
                    if node.is_none() || flow.mode != FlowMode::Restart {
                        self.hub.end_run(flow_id, &run_id, RunStatus::Cancelled);
                        return;
                    }
                    self.cancel(flow_id);
                }
                let trigger = manual_trigger(&flow, &start);
                self.spawn(flow, run_id, start, trigger, None);
            }
            _ => {
                tracing::warn!(
                    flow = flow_id,
                    "manual run of a flow the engine does not have"
                );
                self.hub.end_run(flow_id, &run_id, RunStatus::Cancelled);
            }
        }
    }

    fn spawn(
        &mut self,
        flow: Flow,
        run_id: String,
        start: String,
        trigger: Option<TriggerInfo>,
        label: Option<String>,
    ) {
        let hub = Arc::clone(&self.hub);
        let now = Arc::clone(&self.now);
        let (flow_id, task_flow, task_run) = (flow.id.clone(), flow.clone(), run_id.clone());
        let abort = self.tasks.spawn(async move {
            let status =
                execute(hub, now, task_flow, task_run.clone(), start, trigger, label).await;
            (flow_id, task_run, status)
        });
        self.active.insert(
            flow.id.clone(),
            Active {
                run_id,
                flow,
                task: abort.id(),
                abort,
            },
        );
    }

    /// Aborts a flow's active run and ends it `Cancelled`.
    fn cancel(&mut self, flow_id: &str) {
        if let Some(active) = self.active.remove(flow_id) {
            self.keep.retain(|(flow, _)| flow != flow_id);
            active.abort.abort();
            self.hub
                .end_run(flow_id, &active.run_id, RunStatus::Cancelled);
        }
    }

    /// A run task ended. A cancelled one was already ended by whoever cancelled it, and a run
    /// that finished at the very moment it was cancelled no longer matches `active`.
    fn run_finished(
        &mut self,
        joined: Result<(tokio::task::Id, Finished), tokio::task::JoinError>,
    ) {
        match joined {
            Ok((_, (flow_id, run_id, status))) => {
                if self
                    .active
                    .get(&flow_id)
                    .is_some_and(|active| active.run_id == run_id)
                {
                    self.active.remove(&flow_id);
                    self.keep.retain(|(flow, _)| *flow != flow_id);
                    self.hub.end_run(&flow_id, &run_id, status);
                }
            }
            Err(err) if err.is_cancelled() => {}
            Err(err) => {
                tracing::error!(error = %err, "a flow run panicked");
                // Without this the flow would stay active forever and never run again.
                let flow_id = self
                    .active
                    .iter()
                    .find(|(_, active)| active.task == err.id())
                    .map(|(id, _)| id.clone());
                if let Some(flow_id) = flow_id
                    && let Some(active) = self.active.remove(&flow_id)
                {
                    self.keep.retain(|(flow, _)| *flow != flow_id);
                    let failure = step(
                        "engine",
                        StepOutcome::Failed,
                        "run panicked".to_owned(),
                        None,
                    );
                    self.hub.record_step(&flow_id, &active.run_id, failure);
                    self.hub
                        .end_run(&flow_id, &active.run_id, RunStatus::Failed);
                }
            }
        }
    }
}

/// What a press of the Manual card `node` carries: its value, with no entity behind it. `None`
/// when `node` is not a Manual card or has no value.
pub(crate) fn manual_trigger(flow: &Flow, node: &str) -> Option<TriggerInfo> {
    let node = flow.nodes.iter().find(|n| n.id == node)?;
    let NodeKind::TriggerManual(params) = &node.kind else {
        return None;
    };
    Some(TriggerInfo {
        entity: None,
        field: None,
        value: params.value.as_ref()?.to_json(),
        previous: Value::Null,
        data: Default::default(),
    })
}

/// Walks the flow depth-first from `start`, recording a step per node before following its
/// successors in edge order. A failed step ends its own branch (its successors never run) but
/// not its siblings: the branches still waiting on the stack go on, and the run then ends
/// `Failed`. Fan-out branches are independent, so one device that does not answer must not
/// leave the others untouched (a TV in standby inside a light group kept three other lights on).
///
/// A cancelled run must not act: `abort()` only lands at the task's next `.await`, so a run can
/// wake from its delay after the flow was deleted, disabled or the run ended. `record_step`
/// reports whether the run is still the flow's active one; the run stops (as `Cancelled`) as
/// soon as it is not, and every delay is followed by a step, so a command never follows a
/// wake-up that was not checked. The window between that check and the publish inside
/// `send_command` (no `.await` in between) is accepted.
pub(super) async fn execute(
    hub: Arc<Hub>,
    now: Now,
    flow: Flow,
    run_id: String,
    start: String,
    trigger: Option<TriggerInfo>,
    mut start_label: Option<String>,
) -> RunStatus {
    let mut stack = vec![start];
    let mut failed = false;
    // The results of the run's math cards, by name; every branch reads and writes this one map.
    let mut results: BTreeMap<String, f64> = BTreeMap::new();
    while let Some(id) = stack.pop() {
        let Some(node) = flow.node(&id) else {
            let step = step(&id, StepOutcome::Failed, "unknown node".to_owned(), None);
            if !hub.record_step(&flow.id, &run_id, step) {
                return RunStatus::Cancelled;
            }
            failed = true;
            continue;
        };
        let (outcome, mut detail, mut ports) = run_node(
            &hub,
            &now,
            &flow.id,
            &run_id,
            node,
            trigger.as_ref(),
            &mut results,
        )
        .await;
        // The start node is popped first: a catch-up run's trigger step says so.
        if let Some(label) = start_label.take() {
            detail = label;
        }
        let branching = matches!(
            node.kind,
            NodeKind::If(_)
                | NodeKind::Switch(_)
                | NodeKind::TimeBetween(_)
                | NodeKind::Ask(_)
                | NodeKind::BackupRun(_)
        );
        if matches!(node.kind, NodeKind::BackupRun(_)) {
            ports = backup_ports(&flow, &node.id, ports);
        }
        let shown = (branching && outcome == StepOutcome::Ok).then(|| ports.clone());
        if !hub.record_step(&flow.id, &run_id, step(&node.id, outcome, detail, shown)) {
            return RunStatus::Cancelled;
        }
        if outcome == StepOutcome::Failed {
            failed = true;
            continue;
        }
        // A limit that held the run back ends it here, successfully.
        if matches!(node.kind, NodeKind::Limit(_)) && ports == [LIMITED] {
            continue;
        }
        // A node with no port to follow continues on its port-less edges; a branching node
        // that fired nothing follows nothing (its edges all carry a port).
        let next: Vec<&Node> = if branching {
            ports
                .iter()
                .flat_map(|port| flow.successors(&node.id, Some(port.as_str())))
                .collect()
        } else {
            flow.successors(&node.id, None)
        };
        stack.extend(next.into_iter().rev().map(|next| next.id.clone()));
    }
    if failed {
        RunStatus::Failed
    } else {
        RunStatus::Done
    }
}

/// The ports a `backup.run` step follows: `partial` falls back to `ok` when nothing is wired to
/// it, so a flow written before the port existed goes on as it did.
fn backup_ports(flow: &Flow, node_id: &str, ports: Vec<String>) -> Vec<String> {
    let unwired = ports == [BACKUP_PARTIAL_PORT]
        && flow
            .successors(node_id, Some(BACKUP_PARTIAL_PORT))
            .is_empty();
    if unwired {
        vec![BACKUP_OK_PORT.to_owned()]
    } else {
        ports
    }
}

fn step(node: &str, outcome: StepOutcome, detail: String, ports: Option<Vec<String>>) -> StepView {
    StepView {
        node: node.to_owned(),
        at: clock::now(),
        outcome,
        detail,
        ports,
    }
}

#[cfg(test)]
mod tests;
