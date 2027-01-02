//! The flow side of the hub: ingesting retained definitions, the writers behind the REST and
//! MCP flow tools, and the run bookkeeping the engine reports through.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use tokio::task::JoinHandle;

use nidoo_api::{
    ConnectionStatus, FlowBundle, FlowImportIssue, FlowImportReport, FlowView, FlowWriteOutcome,
    RunStatus, RunView, StepView, TriggerInfo, WsEvent,
};
use nidoo_core::command::{Publish, map_command};
use nidoo_core::flow::template::parse;
use nidoo_core::flow::wake_up;
use nidoo_core::flow::{
    ClimateSetpoint, Flow, FlowMode, LabelAction, LabelError, NodeKind, Reading, Scalar,
    field_scalar, fields, headline_scalar, math_names, publish_topic_error, uses_sun_or_is_dark,
    validate,
};
use nidoo_core::model::{Command, Kind, UNASSIGNED_AREA};
use nidoo_core::types::{Placement, type_def};

use super::engine::manual_trigger;
use super::{EngineRequest, StoreApplied};
use crate::clock;
use crate::hub::{Hub, HubError};

/// The passes of each `limit` node, by (flow, node): its `max`, its window and the times of the
/// passes still inside it, oldest first.
pub(crate) type LimitCounts =
    BTreeMap<(String, String), (u32, Duration, VecDeque<chrono::DateTime<chrono::Utc>>)>;

/// The warning attached to a sun flow written while the house point is the Paris fallback.
const PARIS_FALLBACK_WARNING: &str = "Running sun flows against the Paris fallback. Set the house location in the settings to use your house's point.";

impl Hub {
    /// Applies a retained flow payload. A change (or removal) is broadcast and tells the engine
    /// to reload; an identical payload or the removal of an unknown flow does nothing.
    pub(crate) fn ingest_flow(&self, id: &str, payload: &[u8]) -> bool {
        let before = self.watched_button_topics();
        let applied = self.flow_store().apply(id, payload);
        // A local write applies first and the broker's echo is then `Unchanged`, so the MQTT
        // task is woken here, whoever wrote the flow, when the watched button topics moved.
        let moved = |hub: &Hub| hub.watched_button_topics().keys().ne(before.keys());
        match applied {
            StoreApplied::Changed | StoreApplied::Removed => {
                self.broadcast(WsEvent::FlowsChanged {
                    flows: self.flows(),
                });
                self.send_engine(EngineRequest::Reload);
                if moved(self) {
                    self.subscriptions_changed.notify_one();
                }
                true
            }
            StoreApplied::Rejected => {
                // Never stored, so the hub could not delete it and a restart could load it in
                // place of a flow loaded today: its retained payload is cleared instead, with
                // the catch-up markers an earlier boot left, so a later flow with this id does
                // not inherit them. A marker arriving after this is cleared by `ingest_fired`.
                tracing::warn!(flow = id, "flow refused: the store is full; clearing it");
                if let Err(err) = self.publish(Publish {
                    topic: self.flow_topic(id),
                    payload: String::new(),
                    retain: true,
                    qos: 1,
                }) {
                    tracing::warn!(flow = id, %err, "cannot clear the refused flow");
                }
                self.clear_fired(id, &BTreeSet::new());
                false
            }
            StoreApplied::Unchanged | StoreApplied::NotFound => false,
        }
    }

    /// The `command_topic` of every button some enabled flow triggers on, with its entity id.
    /// A press is a message on this topic; the hub subscribes to it only while watched.
    pub(crate) fn watched_button_topics(&self) -> BTreeMap<String, Vec<String>> {
        let mut watched: BTreeSet<String> = BTreeSet::new();
        for flow in self.flow_definitions().iter().filter(|flow| flow.enabled) {
            for node in flow.triggers() {
                if let NodeKind::TriggerState(params) = &node.kind {
                    watched.insert(params.entity.clone());
                }
            }
        }
        let reg = self.read();
        let mut topics: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for id in watched {
            let Some(entity) = reg.entity(&id).filter(|e| e.kind == Kind::Button) else {
                continue;
            };
            if let Some(topic) = entity
                .bindings
                .config
                .get("command_topic")
                .and_then(serde_json::Value::as_str)
            {
                topics.entry(topic.to_owned()).or_default().push(id);
            }
        }
        topics
    }

    /// Every flow with its runs, valid or not, sorted by id.
    pub fn flows(&self) -> Vec<FlowView> {
        self.flow_store().views()
    }

    /// One flow with its runs.
    pub fn flow(&self, id: &str) -> Option<FlowView> {
        self.flow_store().get(id)
    }

    /// The valid definitions, enabled or not; what the engine arms from.
    pub fn flow_definitions(&self) -> Vec<Flow> {
        self.flow_store().flows()
    }

    /// Validates `flow` against the house, publishes it retained and applies it locally so the
    /// returned view already reflects it. Every entity a node names must exist and every
    /// `command` node must map for that entity, so a flow that could never work is refused now
    /// rather than failing at 3 a.m.
    /// The outcome carries a warning when the flow reads the sun while the house point is the
    /// Paris fallback.
    pub async fn set_flow(&self, mut flow: Flow) -> Result<FlowWriteOutcome, HubError> {
        validate(&flow).map_err(|err| HubError::InvalidFlow(err.to_string()))?;
        // Held until the write: a label deleted meanwhile cannot come back with this save.
        let _pass = self.labels_pass.lock().await;
        self.check_house(&flow)?;
        self.check_label_nodes(&flow)?;
        self.check_labels(&mut flow)?;
        self.check_area(&mut flow)?;
        self.check_speak_rooms(&mut flow)?;
        let warnings = self.flow_warnings(&flow);
        let warning = (!warnings.is_empty()).then(|| warnings.join(" "));
        let flow = self.write_flow(&flow)?;
        // Saving an enabled flow moves each marker up to now: an edited time already past
        // today is not replayed. Saved disabled, only a missing marker (new flow, option just
        // turned on) starts from now, so its first missed time is caught up.
        self.advance_markers(&flow.definition, flow.definition.enabled);
        // A trigger that is gone, renamed or without a window loses its marker, so a later one
        // with the same id starts from nothing instead of replaying an old fire.
        let keep = flow
            .definition
            .nodes
            .iter()
            .filter(|node| node.kind.catch_up_minutes() > 0)
            .map(|node| node.id.clone())
            .collect();
        self.clear_fired(&flow.definition.id, &keep);
        Ok(FlowWriteOutcome { flow, warning })
    }

    /// The definitions of `ids` (all valid flows when `ids` is `None`), as a bundle file. An
    /// unknown or invalid id is `UnknownFlow`.
    pub fn export_flows(&self, ids: Option<&[String]>) -> Result<FlowBundle, HubError> {
        let mut flows = self.flow_definitions();
        if let Some(ids) = ids {
            for id in ids {
                if !flows.iter().any(|flow| &flow.id == id) {
                    return Err(HubError::UnknownFlow(id.clone()));
                }
            }
            flows.retain(|flow| ids.contains(&flow.id));
        }
        Ok(FlowBundle::new(flows))
    }

    /// Writes each flow of `items` like `set_flow` does, one by one: a flow the house refuses is
    /// reported and the others still come in. An id that exists is skipped unless `overwrite`.
    /// Between flows it waits for room in the publish queue, so a big file never overruns it.
    /// A broker failure before anything was written aborts the whole import; after that, the
    /// flow it hit and every later one are reported as failed, next to the flows already in.
    pub async fn import_flows(
        &self,
        items: Vec<serde_json::Value>,
        overwrite: bool,
    ) -> Result<FlowImportReport, HubError> {
        let label_of = |index: usize, item: &serde_json::Value| {
            item.get("id")
                .and_then(serde_json::Value::as_str)
                .filter(|id| !id.is_empty())
                .map_or_else(|| format!("#{}", index + 1), str::to_owned)
        };
        let mut report = FlowImportReport::default();
        let mut items = items.into_iter().enumerate();
        while let Some((index, item)) = items.next() {
            let label = label_of(index, &item);
            self.wait_for_publish_room().await;
            let flow = match Flow::decode(item.to_string().as_bytes()) {
                Ok(flow) => flow,
                Err(reason) => {
                    report.failed.push(FlowImportIssue { id: label, reason });
                    continue;
                }
            };
            if !overwrite && self.flow_store().exists(&flow.id) {
                report.skipped.push(FlowImportIssue {
                    id: flow.id,
                    reason: "a flow with this id already exists".to_owned(),
                });
                continue;
            }
            let id = flow.id.clone();
            match self.set_flow(flow).await {
                Ok(_) => report.imported.push(id),
                Err(err @ HubError::Publish(_)) if report.imported.is_empty() => return Err(err),
                Err(err @ HubError::Publish(_)) => {
                    let stopped = format!("not written: the import stopped at `{id}`");
                    report.failed.push(FlowImportIssue {
                        id,
                        reason: err.to_string(),
                    });
                    report
                        .failed
                        .extend(items.map(|(index, item)| FlowImportIssue {
                            id: label_of(index, &item),
                            reason: stopped.clone(),
                        }));
                    break;
                }
                Err(err) => report.failed.push(FlowImportIssue {
                    id,
                    reason: err.to_string(),
                }),
            }
        }
        Ok(report)
    }

    /// Removes a flow, valid or not: publishes an empty retained payload and applies it. Its
    /// catch-up markers go with it.
    pub async fn delete_flow(&self, id: &str) -> Result<(), HubError> {
        if !self.flow_store().exists(id) {
            return Err(HubError::UnknownFlow(id.to_owned()));
        }
        let topic = self.flow_topic(id);
        self.publish(Publish {
            topic: topic.clone(),
            payload: String::new(),
            retain: true,
            qos: 1,
        })?;
        self.ingest_flow(id, b"");
        self.clear_fired(id, &BTreeSet::new());
        Ok(())
    }

    /// Flips `enabled`. The house checks are skipped on purpose: an entity may have vanished
    /// since the flow was saved, and switching the flow off must still work.
    pub async fn set_flow_enabled(&self, id: &str, enabled: bool) -> Result<FlowView, HubError> {
        let view = self
            .flow(id)
            .ok_or_else(|| HubError::UnknownFlow(id.to_owned()))?;
        if let Some(reason) = view.invalid {
            return Err(HubError::InvalidFlow(reason));
        }
        let mut flow = view.definition;
        flow.enabled = enabled;
        self.write_flow(&flow)
    }

    /// Changes a wake-up alarm's time and weekdays and rebuilds its flow with the alarm
    /// generator, keeping every other setting. The save goes through [`Self::set_flow`], so the
    /// house checks still run. A flow that is not a readable alarm, or a time or day set that is
    /// not valid, is refused as an invalid flow.
    pub async fn set_wake_up_time(
        &self,
        id: &str,
        hour: u8,
        minute: u8,
        days: &[u8],
    ) -> Result<FlowView, HubError> {
        let view = self
            .flow(id)
            .ok_or_else(|| HubError::UnknownFlow(id.to_owned()))?;
        if let Some(reason) = view.invalid {
            return Err(HubError::InvalidFlow(reason));
        }
        let flow = nidoo_core::flow::wake_up::retime(&view.definition, hour, minute, days)
            .map_err(|err| HubError::InvalidFlow(err.to_string()))?;
        Ok(self.set_flow(flow).await?.flow)
    }

    /// Moves a flow to another room (or to none with `None`) without touching the rest. Like
    /// [`Self::set_flow_enabled`] it skips the entity checks, so a flow whose entity vanished
    /// can still be filed.
    pub async fn set_flow_area(
        &self,
        id: &str,
        area: Option<String>,
    ) -> Result<FlowView, HubError> {
        let view = self
            .flow(id)
            .ok_or_else(|| HubError::UnknownFlow(id.to_owned()))?;
        if let Some(reason) = view.invalid {
            return Err(HubError::InvalidFlow(reason));
        }
        let mut flow = view.definition;
        flow.area = area;
        self.check_area(&mut flow)?;
        self.write_flow(&flow)
    }

    /// Sets a flow's labels without touching the rest. Like [`Self::set_flow_area`] it skips
    /// the entity checks; the labels are sorted and de-duplicated, and each must be in the
    /// catalog or already on the flow.
    pub async fn set_flow_labels(
        &self,
        id: &str,
        labels: Vec<String>,
    ) -> Result<FlowView, HubError> {
        let _pass = self.labels_pass.lock().await;
        let view = self
            .flow(id)
            .ok_or_else(|| HubError::UnknownFlow(id.to_owned()))?;
        if let Some(reason) = view.invalid {
            return Err(HubError::InvalidFlow(reason));
        }
        let mut flow = view.definition;
        flow.labels = labels;
        self.check_labels(&mut flow)?;
        self.write_flow(&flow)
    }

    /// [`Self::set_flow_enabled`] for a `flow.enable` node of run `run_id`. A run disabling its
    /// own flow is announced to the engine first (before the write's reload) so it finishes
    /// its remaining steps instead of being cancelled with the flow.
    pub(crate) async fn set_flow_enabled_by_run(
        &self,
        id: &str,
        enabled: bool,
        run_id: &str,
    ) -> Result<FlowView, HubError> {
        if !enabled && self.flow_store().active_run(id).as_deref() == Some(run_id) {
            self.send_engine(EngineRequest::KeepRun {
                flow_id: id.to_owned(),
                run_id: run_id.to_owned(),
            });
        }
        self.set_flow_enabled(id, enabled).await
    }

    /// Starts a manual run from the flow's first trigger ("Run now").
    pub fn run_flow(&self, id: &str) -> Result<RunView, HubError> {
        self.run_flow_from(id, None)
    }

    /// Starts a manual run: creates it and asks the engine to execute it, from the Manual card
    /// `node` or, without one, from the first trigger. Refused while the broker link is down,
    /// like the other writers: the run's commands could not be published. A run already active
    /// refuses it, except a card press on a `restart` flow, which replaces that run.
    pub fn run_flow_from(&self, id: &str, node: Option<&str>) -> Result<RunView, HubError> {
        if !matches!(*self.connection().borrow(), ConnectionStatus::Online) {
            return Err(HubError::Publish("broker offline".to_owned()));
        }
        let run = {
            let mut store = self.flow_store();
            let view = store
                .get(id)
                .ok_or_else(|| HubError::UnknownFlow(id.to_owned()))?;
            if let Some(reason) = view.invalid {
                return Err(HubError::InvalidFlow(reason));
            }
            let definition = view.definition;
            if !definition.enabled {
                return Err(HubError::Rejected("flow is disabled".to_owned()));
            }
            if let Some(node) = node
                && !definition
                    .nodes
                    .iter()
                    .any(|n| n.id == node && matches!(n.kind, NodeKind::TriggerManual(_)))
            {
                return Err(HubError::Rejected(format!(
                    "`{node}` is not a manual trigger of this flow"
                )));
            }
            let replaces = node.is_some() && definition.mode == FlowMode::Restart;
            if store.active_run(id).is_some() && !replaces {
                return Err(HubError::Rejected("a run is active".to_owned()));
            }
            let start = node
                .map(str::to_owned)
                .or_else(|| definition.triggers().first().map(|n| n.id.clone()));
            let trigger = start
                .as_deref()
                .and_then(|start| manual_trigger(&definition, start));
            store
                .begin_manual_run(id, trigger, clock::now())
                .ok_or_else(|| HubError::UnknownFlow(id.to_owned()))?
        };
        self.broadcast_run(id, &run);
        self.send_engine(EngineRequest::Run {
            flow_id: id.to_owned(),
            run_id: run.id.clone(),
            node: node.map(str::to_owned),
        });
        Ok(run)
    }

    /// Starts a `Running` run for the engine (a trigger fired).
    pub fn begin_run(
        &self,
        flow_id: &str,
        trigger: Option<TriggerInfo>,
    ) -> Result<RunView, HubError> {
        let run = self
            .flow_store()
            .begin_run(flow_id, trigger, clock::now())
            .ok_or_else(|| HubError::UnknownFlow(flow_id.to_owned()))?;
        self.broadcast_run(flow_id, &run);
        Ok(run)
    }

    /// Records a trigger that was dropped because a run was active.
    pub fn add_skipped_run(
        &self,
        flow_id: &str,
        trigger_node: &str,
        trigger: Option<TriggerInfo>,
    ) -> Option<RunView> {
        let run =
            self.flow_store()
                .add_skipped_run(flow_id, trigger_node, trigger, clock::now())?;
        self.broadcast_run(flow_id, &run);
        Some(run)
    }

    /// Records a scheduled tick that could not run, with the reason.
    pub fn add_skipped_run_because(
        &self,
        flow_id: &str,
        trigger_node: &str,
        reason: &str,
    ) -> Option<RunView> {
        let run = self.flow_store().add_skipped_run_because(
            flow_id,
            trigger_node,
            None,
            clock::now(),
            reason,
        )?;
        self.broadcast_run(flow_id, &run);
        Some(run)
    }

    /// Appends a step to a run, but only while it is the flow's active run (checked under the
    /// store lock). Returns whether it was: `false` means the run was cancelled, ended or its
    /// flow deleted, and the caller must stop acting.
    pub fn record_step(&self, flow_id: &str, run_id: &str, step: StepView) -> bool {
        let run = {
            let mut store = self.flow_store();
            if store.active_run(flow_id).as_deref() != Some(run_id) {
                return false;
            }
            store.record_step(flow_id, run_id, step)
        };
        match run {
            Some(run) => {
                self.broadcast_run(flow_id, &run);
                true
            }
            None => false,
        }
    }

    /// Finishes a run.
    pub fn end_run(&self, flow_id: &str, run_id: &str, status: RunStatus) {
        if status == RunStatus::Failed {
            self.flow_failures.fetch_add(1, Ordering::Relaxed);
        }
        let run = self
            .flow_store()
            .end_run(flow_id, run_id, status, clock::now());
        if let Some(run) = run {
            self.broadcast_run(flow_id, &run);
        }
    }

    /// The headline value of an entity, `None` for an unknown entity or an absent value.
    /// An entity's value with its unit, as a notify placeholder reads it.
    pub fn reading(&self, id: &str) -> Option<Reading> {
        let reg = self.read();
        let entity = reg.entity(id)?;
        Reading::of(
            &entity.component,
            entity.device_class.as_deref(),
            entity.unit.as_deref(),
            &reg.state(id)?.value,
        )
    }

    pub fn entity_scalar(&self, id: &str) -> Option<Scalar> {
        self.entity_value(id, None)
    }

    /// An entity's headline value, or `field` of its state; `None` for an unknown entity or an
    /// absent value.
    pub fn entity_value(&self, id: &str, field: Option<&str>) -> Option<Scalar> {
        let reg = self.read();
        let entity = reg.entity(id)?;
        let value = &reg.state(id)?.value;
        match field {
            None => headline_scalar(&entity.component, value),
            Some(field) => field_scalar(value, field),
        }
    }

    /// The `(min, max, step)` of a number entity, `None` when it is unknown.
    pub(crate) fn number_limits(
        &self,
        id: &str,
    ) -> Option<(Option<f64>, Option<f64>, Option<f64>)> {
        let reg = self.read();
        let caps = &reg.entity(id)?.capabilities;
        Some((caps.min, caps.max, caps.step))
    }

    fn broadcast_run(&self, flow_id: &str, run: &RunView) {
        self.broadcast(WsEvent::FlowRunChanged {
            flow_id: flow_id.to_owned(),
            run: run.clone(),
        });
    }

    /// Resolves `flow.area` to an area id and refuses an unknown room. The area already stored
    /// for this flow is always accepted, so a room deleted later does not block re-saving or
    /// toggling the flow; `Unassigned` is never a flow's room (no area means that).
    fn check_area(&self, flow: &mut Flow) -> Result<(), HubError> {
        let Some(raw) = flow.area.clone() else {
            return Ok(());
        };
        let stored = self
            .flow_store()
            .get(&flow.id)
            .filter(|view| view.invalid.is_none())
            .and_then(|view| view.definition.area);
        let reg = self.read();
        let resolved = reg.resolve_area(&raw);
        let known = reg
            .effective_areas()
            .iter()
            .any(|area| area.id == resolved && area.id != UNASSIGNED_AREA);
        if stored.as_deref() == Some(resolved.as_str()) || known {
            flow.area = Some(resolved);
            Ok(())
        } else {
            Err(HubError::InvalidFlow(format!("unknown area `{raw}`")))
        }
    }

    /// Sorts and de-duplicates `flow.labels` and refuses a label the catalog does not have,
    /// unless the stored flow already carries it (a label deleted later never blocks a save).
    fn check_labels(&self, flow: &mut Flow) -> Result<(), HubError> {
        flow.labels.sort();
        flow.labels.dedup();
        let stored = self
            .flow_store()
            .get(&flow.id)
            .map(|view| view.definition.labels)
            .unwrap_or_default();
        let catalog = self.flow_label_catalog();
        match flow
            .labels
            .iter()
            .find(|id| catalog.label(id).is_none() && !stored.contains(id))
        {
            Some(id) => Err(HubError::InvalidFlow(format!("unknown label `{id}`"))),
            None => Ok(()),
        }
    }

    /// Refuses a `flow.label` node whose label is unknown, or that picks a label in no choice.
    /// A node identical to the one stored on this flow passes, so a flow broken by a catalog
    /// edit can still be saved to fix another node.
    fn check_label_nodes(&self, flow: &Flow) -> Result<(), HubError> {
        let stored = self.flow_store().get(&flow.id).map(|view| view.definition);
        let catalog = self.flow_label_catalog();
        for node in &flow.nodes {
            let NodeKind::FlowLabel(params) = &node.kind else {
                continue;
            };
            let unchanged = stored
                .as_ref()
                .and_then(|stored| stored.node(&node.id))
                .is_some_and(|old| old.kind == node.kind);
            if unchanged {
                continue;
            }
            let error = match catalog.label(&params.label) {
                None => Some(LabelError::UnknownLabel(params.label.clone())),
                Some(label)
                    if params.action == LabelAction::Pick
                        && label
                            .choice
                            .as_deref()
                            .is_none_or(|choice| catalog.choice(choice).is_none()) =>
                {
                    Some(LabelError::NotInChoice(params.label.clone()))
                }
                Some(_) => None,
            };
            if let Some(error) = error {
                return Err(HubError::InvalidFlow(format!(
                    "{error} in node `{}`",
                    node.id
                )));
            }
        }
        Ok(())
    }

    /// Resolves the room of every `speak` and `ask` node to an area id (a name is accepted, as for
    /// `flow.area`) and refuses one the house does not have.
    fn check_speak_rooms(&self, flow: &mut Flow) -> Result<(), HubError> {
        let reg = self.read();
        let areas = reg.effective_areas();
        for node in &mut flow.nodes {
            let room = match &mut node.kind {
                NodeKind::Speak(params) => &mut params.room,
                NodeKind::Ask(params) => &mut params.room,
                _ => continue,
            };
            let Some(raw) = room.clone() else {
                continue;
            };
            let resolved = reg.resolve_area(&raw);
            if !areas
                .iter()
                .any(|area| area.id == resolved && area.id != UNASSIGNED_AREA)
            {
                return Err(HubError::InvalidFlow(format!(
                    "unknown area `{raw}` in node `{}`",
                    node.id
                )));
            }
            *room = Some(resolved);
        }
        Ok(())
    }

    /// What is worth telling the person who just saved `flow`, without refusing it: the Paris
    /// fallback under a sun flow, climate zones and wake-up alarms that do not exist (yet).
    fn flow_warnings(&self, flow: &Flow) -> Vec<String> {
        let mut warnings = Vec::new();
        if self.fallback_active() && uses_sun_or_is_dark(flow) {
            warnings.push(PARIS_FALLBACK_WARNING.to_owned());
        }
        let climate_on = self.climate_enabled();
        let known_zones = if climate_on {
            self.climate_zone_ids()
        } else {
            Vec::new()
        };
        let mut said_off = false;
        let mut alarms: Option<Vec<String>> = None;
        for node in &flow.nodes {
            let zones = match &node.kind {
                NodeKind::ClimateHold(params) => &params.zones,
                NodeKind::ClimateEco(params) => &params.zones,
                NodeKind::TriggerWakeUp(params) => {
                    let alarms = alarms.get_or_insert_with(|| {
                        self.flow_definitions()
                            .into_iter()
                            .filter(wake_up::is_managed)
                            .map(|f| f.id)
                            .collect()
                    });
                    if alarms.is_empty() {
                        warnings.push(format!(
                            "Node `{}`: no wake-up alarm exists, so it will never fire.",
                            node.id
                        ));
                    } else {
                        let unknown: Vec<&str> = params
                            .alarms
                            .iter()
                            .filter(|id| !alarms.contains(id))
                            .map(String::as_str)
                            .collect();
                        if !unknown.is_empty() {
                            warnings.push(format!(
                                "Node `{}`: unknown wake-up alarm {}.",
                                node.id,
                                unknown.join(", ")
                            ));
                        }
                    }
                    continue;
                }
                _ => continue,
            };
            if !climate_on {
                if !std::mem::replace(&mut said_off, true) {
                    warnings
                        .push("The climate engine is off, so climate steps will fail.".to_owned());
                }
                continue;
            }
            let unknown: Vec<&str> = zones
                .iter()
                .filter(|zone| !known_zones.contains(zone))
                .map(String::as_str)
                .collect();
            if !unknown.is_empty() {
                warnings.push(format!(
                    "Node `{}`: unknown climate zone {}.",
                    node.id,
                    unknown.join(", ")
                ));
            }
        }
        warnings
    }

    /// Checks every entity a node names exists and every command maps; publishes nothing.
    fn check_house(&self, flow: &Flow) -> Result<(), HubError> {
        let reg = self.read();
        let results = math_names(flow);
        for node in &flow.nodes {
            if let NodeKind::ClimateHold(params) = &node.kind
                && let ClimateSetpoint::Temp(t) = params.setpoint
            {
                nidoo_climate::doc::check_setpoint(&nidoo_climate::doc::Setpoint::Temp(t))
                    .map_err(|e| {
                        HubError::InvalidFlow(format!("node `{}`: hold setpoint: {e}", node.id))
                    })?;
            }
            // `validate` refused the default reserved topics; these are the configured ones.
            if let NodeKind::MqttPublish(params) = &node.kind
                && let Some(reason) = publish_topic_error(&params.topic, &self.reserved_topics)
            {
                return Err(HubError::InvalidFlow(format!(
                    "node `{}`: {reason}",
                    node.id
                )));
            }
            if let NodeKind::Math(params) = &node.kind {
                if reg.entity(&params.name).is_some() {
                    return Err(HubError::InvalidFlow(format!(
                        "node `{}`: result name `{}` is an entity id",
                        node.id, params.name
                    )));
                }
                let inputs = params.inputs.iter().map(|input| &input.entity);
                for entity in inputs.chain(params.save_to.as_ref()) {
                    if reg.entity(entity).is_none() {
                        return Err(HubError::InvalidFlow(format!(
                            "unknown entity `{entity}` in node `{}`",
                            node.id
                        )));
                    }
                }
                if let Some(target) = &params.save_to
                    && reg.entity(target).is_some_and(|e| e.kind != Kind::Number)
                {
                    return Err(HubError::InvalidFlow(format!(
                        "node `{}`: `{target}` is not a number entity",
                        node.id
                    )));
                }
            }
            if let NodeKind::Ask(params) = &node.kind
                && let Some(name) = &params.name
                && reg.entity(name).is_some()
            {
                return Err(HubError::InvalidFlow(format!(
                    "node `{}`: result name `{name}` is an entity id",
                    node.id
                )));
            }
            let texts = match &node.kind {
                NodeKind::Notify(params) => vec![Some(&params.title), params.body.as_ref()],
                NodeKind::Speak(params) => vec![Some(&params.text)],
                NodeKind::Ask(params) => vec![Some(&params.text)],
                NodeKind::MqttPublish(params) => vec![Some(&params.payload)],
                _ => Vec::new(),
            };
            // `validate` already refused a text that does not parse.
            for template in texts.into_iter().flatten().filter_map(|t| parse(t).ok()) {
                if let Some(id) = template
                    .entities()
                    .into_iter()
                    .find(|id| !results.contains(id) && reg.entity(id).is_none())
                {
                    return Err(HubError::InvalidFlow(format!(
                        "unknown entity `{id}` in node `{}`",
                        node.id
                    )));
                }
            }
            let entity = match &node.kind {
                NodeKind::TriggerState(params) => Some(&params.entity),
                NodeKind::TriggerSignal(params) => Some(&params.entity),
                NodeKind::TriggerSilent(params) => Some(&params.entity),
                NodeKind::If(params) => params.entity.as_ref(),
                NodeKind::Switch(params) => params.entity.as_ref(),
                NodeKind::Command(params) => Some(&params.entity),
                NodeKind::FlowEnable(params) => {
                    if let Some(target) = &params.flow
                        && *target != flow.id
                        && !self.flow_store().exists(target)
                    {
                        return Err(HubError::InvalidFlow(format!(
                            "unknown flow `{target}` in node `{}`",
                            node.id
                        )));
                    }
                    None
                }
                NodeKind::Delay(_)
                | NodeKind::Limit(_)
                | NodeKind::FlowLabel(_)
                | NodeKind::BackupRun(_)
                | NodeKind::Notify(_)
                | NodeKind::Speak(_)
                | NodeKind::Ask(_)
                | NodeKind::MqttPublish(_)
                | NodeKind::TimeBetween(_)
                | NodeKind::TriggerSchedule(_)
                | NodeKind::TriggerSun(_)
                | NodeKind::TriggerWakeUp(_)
                | NodeKind::ClimateHold(_)
                | NodeKind::ClimateEco(_)
                | NodeKind::TriggerOffPeak(_)
                | NodeKind::TriggerAlarm(_)
                | NodeKind::TriggerDeviceHealth(_)
                | NodeKind::TriggerManual(_)
                | NodeKind::Math(_) => None,
            };
            let Some(entity) = entity else { continue };
            let Some(found) = reg.entity(entity) else {
                return Err(HubError::InvalidFlow(format!(
                    "unknown entity `{entity}` in node `{}`",
                    node.id
                )));
            };
            let (field, average) = match &node.kind {
                NodeKind::TriggerState(params) => (params.field.as_deref(), None),
                NodeKind::If(params) => (params.field.as_deref(), params.average.as_ref()),
                NodeKind::Switch(params) => (params.field.as_deref(), params.average.as_ref()),
                _ => (None, None),
            };
            if let Some(field) = field {
                let reported = fields(
                    found.kind,
                    &found.component,
                    &found.capabilities,
                    found.unit.as_deref(),
                );
                let Some(info) = reported.iter().find(|info| info.name == field) else {
                    return Err(HubError::InvalidFlow(format!(
                        "node `{}`: `{entity}` reports no field `{field}`",
                        node.id
                    )));
                };
                if average.is_some() && !info.recorded {
                    return Err(HubError::InvalidFlow(format!(
                        "node `{}`: `{field}` of `{entity}` has no history to average",
                        node.id
                    )));
                }
                // An If or Switch without an entity downstream reads this field too.
                if matches!(node.kind, NodeKind::TriggerState(_))
                    && !info.recorded
                    && let Some(averaging) = averaging_trigger_value(flow, &node.id)
                {
                    return Err(HubError::InvalidFlow(format!(
                        "node `{averaging}`: `{field}` of `{entity}` has no history to average"
                    )));
                }
            }
            let signal_source =
                type_def(&found.component).is_some_and(|def| def.placement == Placement::Signal);
            match &node.kind {
                NodeKind::TriggerState(_) if signal_source => {
                    return Err(HubError::InvalidFlow(format!(
                        "node `{}`: `{entity}` sends signals, trigger on them with trigger.signal",
                        node.id
                    )));
                }
                NodeKind::TriggerSilent(_) if signal_source || found.kind == Kind::Button => {
                    return Err(HubError::InvalidFlow(format!(
                        "node `{}`: `{entity}` never reports state, so it cannot go silent",
                        node.id
                    )));
                }
                NodeKind::TriggerSignal(params) => {
                    if !signal_source {
                        return Err(HubError::InvalidFlow(format!(
                            "node `{}`: `{entity}` sends no signals, use trigger.state",
                            node.id
                        )));
                    }
                    if let Some(signal) = &params.signal
                        && !announced_signals(found).contains(signal)
                    {
                        return Err(HubError::InvalidFlow(format!(
                            "node `{}`: `{entity}` does not announce the signal `{signal}`",
                            node.id
                        )));
                    }
                }
                _ => {}
            }
            if let NodeKind::TriggerState(params) = &node.kind
                && found.kind == Kind::Button
                && [&params.to, &params.from]
                    .into_iter()
                    .any(|filter| filter.as_ref().is_some_and(|v| !v.is_null()))
            {
                return Err(HubError::InvalidFlow(format!(
                    "node `{}`: a button trigger takes no to/from",
                    node.id
                )));
            }
            if let NodeKind::Command(params) = &node.kind {
                if matches!(
                    params.command,
                    Command::Arm { code: Some(_), .. } | Command::Disarm { code: Some(_) }
                ) {
                    return Err(HubError::InvalidFlow(format!(
                        "node `{}`: alarm codes are not allowed in flows (they would be stored in clear on the broker)",
                        node.id
                    )));
                }
                let state = reg.state(entity).cloned().unwrap_or_default();
                map_command(found, &state, &params.command, reg.templates())
                    .map_err(|err| HubError::InvalidFlow(format!("node `{}`: {err}", node.id)))?;
            }
        }
        Ok(())
    }

    /// Publishes the definition retained and applies it locally (the broker's echo is then a
    /// no-op); the registry lock is not held while publishing.
    pub(crate) fn write_flow(&self, flow: &Flow) -> Result<FlowView, HubError> {
        let was_enabled = self
            .flow(&flow.id)
            .is_some_and(|view| view.definition.enabled);
        let payload = flow.encode();
        self.flow_store()
            .check_limits(&flow.id, payload.len())
            .map_err(HubError::InvalidFlow)?;
        self.publish(Publish {
            topic: self.flow_topic(&flow.id),
            payload: payload.clone(),
            retain: true,
            qos: 1,
        })?;
        self.ingest_flow(&flow.id, payload.as_bytes());
        if flow.enabled && !was_enabled {
            // Enabling moves each marker up to now: a time skipped while the flow was off is
            // never caught up, but one missed from now on is. Other writes of an enabled flow
            // (room, labels) leave the markers alone, so they cannot swallow a pending catch-up.
            self.advance_markers(flow, true);
        }
        self.flow(&flow.id)
            .ok_or_else(|| HubError::UnknownFlow(flow.id.clone()))
    }
}

impl Hub {
    /// Applies a retained `fired` marker from the broker: `{"due": <unix seconds>}`, or an empty
    /// payload when it was cleared. A marker never moves back: an older echo of our own write
    /// must not undo a newer one.
    pub(crate) fn ingest_fired(&self, flow: &str, node: &str, payload: &[u8]) {
        let key = (flow.to_owned(), node.to_owned());
        if payload.is_empty() {
            self.fired().remove(&key);
            return;
        }
        let has_room = self.flow_store().has_room_for(flow);
        if !has_room {
            // The full store cannot hold this flow, so nothing would ever clear its marker.
            tracing::warn!(flow, node, "catch-up marker of a refused flow; clearing it");
            let cleared = self.publish(Publish {
                topic: self.fired_topic(flow, node),
                payload: String::new(),
                retain: true,
                qos: 1,
            });
            if let Err(err) = cleared {
                tracing::warn!(flow, node, error = %err, "could not clear a catch-up marker");
            }
            return;
        }
        match serde_json::from_slice::<serde_json::Value>(payload)
            .ok()
            .and_then(|v| v.get("due")?.as_i64())
        {
            Some(due) => {
                let mut fired = self.fired();
                let slot = fired.entry(key).or_insert(due);
                *slot = (*slot).max(due);
            }
            None => tracing::warn!(flow, node, "invalid catch-up marker ignored"),
        }
    }

    /// When the time trigger `node` of `flow` last fired (the instant it was due, unix seconds),
    /// if a marker is known.
    pub(crate) fn fired_due(&self, flow: &str, node: &str) -> Option<i64> {
        self.fired()
            .get(&(flow.to_owned(), node.to_owned()))
            .copied()
    }

    /// Records that the time trigger `node` of `flow` fired for the instant `due`: a retained
    /// marker that survives a restart, and the local copy.
    pub(crate) fn record_fired(&self, flow: &str, node: &str, due: chrono::DateTime<chrono::Utc>) {
        let due = due.timestamp();
        let published = self.publish(Publish {
            topic: self.fired_topic(flow, node),
            payload: serde_json::json!({ "due": due }).to_string(),
            retain: true,
            qos: 1,
        });
        if let Err(err) = published {
            tracing::warn!(flow, node, error = %err, "could not publish a catch-up marker");
        }
        self.fired().insert((flow.to_owned(), node.to_owned()), due);
    }

    /// Sets the marker of each catch-up trigger of `flow` to now: when `move_up`, to
    /// `max(existing, now)`; otherwise only where none exists. Nothing is published when the
    /// marker would not change.
    fn advance_markers(&self, flow: &Flow, move_up: bool) {
        let now = i64::try_from(clock::now()).unwrap_or(i64::MAX);
        for node in &flow.nodes {
            if node.kind.catch_up_minutes() == 0 {
                continue;
            }
            let existing = self.fired_due(&flow.id, &node.id);
            if existing.is_some_and(|due| !move_up || due >= now) {
                continue;
            }
            if let Some(at) = chrono::DateTime::from_timestamp(now, 0) {
                self.record_fired(&flow.id, &node.id, at);
            }
        }
    }

    /// Clears the markers of `flow` whose node is not in `keep`: an empty retained payload each.
    fn clear_fired(&self, flow: &str, keep: &BTreeSet<String>) {
        let stale: Vec<String> = self
            .fired()
            .keys()
            .filter(|(f, node)| f == flow && !keep.contains(node))
            .map(|(_, node)| node.clone())
            .collect();
        for node in stale {
            let cleared = self.publish(Publish {
                topic: self.fired_topic(flow, &node),
                payload: String::new(),
                retain: true,
                qos: 1,
            });
            if let Err(err) = cleared {
                tracing::warn!(flow, node = %node, error = %err, "could not clear a catch-up marker");
            }
            self.fired().remove(&(flow.to_owned(), node));
        }
    }

    fn fired_topic(&self, flow: &str, node: &str) -> String {
        format!("{}/fired/{node}", self.flow_topic(flow))
    }

    /// Lets a run through the `limit` node `node` of `flow` when fewer than `max` runs passed it
    /// in the last `per`, and records the pass: `Ok` holds the passes in the window, this one
    /// included. Over the limit nothing is recorded and `Err` holds the passes in the window.
    pub fn limit_pass(
        &self,
        flow: &str,
        node: &str,
        max: u32,
        per: Duration,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<usize, usize> {
        let mut limits = self.limits();
        let (_, _, passes) = limits
            .entry((flow.to_owned(), node.to_owned()))
            .or_insert_with(|| (max, per, VecDeque::new()));
        let window = chrono::Duration::from_std(per).unwrap_or(chrono::Duration::MAX);
        while passes.front().is_some_and(|at| *at <= now - window) {
            passes.pop_front();
        }
        if passes.len() >= max as usize {
            return Err(passes.len());
        }
        passes.push_back(now);
        Ok(passes.len())
    }

    /// Forgets the counts of every `limit` node not in `keep` (its `max` and `per` text, by flow
    /// and node) or whose `max` or window changed.
    pub fn limit_retain(&self, keep: &BTreeMap<(String, String), (u32, String)>) {
        self.limits().retain(|key, (max, per, _)| {
            keep.get(key).is_some_and(|(keep_max, keep_per)| {
                keep_max == max && nidoo_core::flow::window(keep_per).is_ok_and(|p| p == *per)
            })
        });
    }
}

impl Hub {
    /// Starts the flow engine on the runtime. The event subscription is taken before the task
    /// spawns so nothing ingested right after this call is missed. A second call logs a warning
    /// and returns an already finished handle: the request receiver can be taken only once.
    pub fn start_engine(self: &Arc<Self>) -> JoinHandle<()> {
        let Some(requests) = self.take_engine_requests() else {
            tracing::warn!("the flow engine was already started");
            return tokio::spawn(async {});
        };
        let events = self.subscribe();
        let seen = self.subscribe_state_touched();
        let health = self.subscribe_health_entries();
        tokio::spawn(super::engine::run_with(
            Arc::clone(self),
            events,
            seen,
            health,
            requests,
        ))
    }
}

/// The signal names an entity announces: its `signals`, else (an `event`) the options of `last`.
/// The first If or Switch reachable from `trigger` that averages the trigger's value (no
/// `entity` of its own, an `average`).
fn averaging_trigger_value<'a>(flow: &'a Flow, trigger: &str) -> Option<&'a str> {
    let mut seen = BTreeSet::from([trigger]);
    let mut queue = vec![trigger];
    while let Some(id) = queue.pop() {
        for edge in flow.edges.iter().filter(|e| e.from == id) {
            if !seen.insert(edge.to.as_str()) {
                continue;
            }
            let averages = match flow.node(&edge.to).map(|n| &n.kind) {
                Some(NodeKind::If(p)) => p.entity.is_none() && p.average.is_some(),
                Some(NodeKind::Switch(p)) => p.entity.is_none() && p.average.is_some(),
                _ => false,
            };
            if averages {
                return Some(edge.to.as_str());
            }
            queue.push(edge.to.as_str());
        }
    }
    None
}

fn announced_signals(entity: &nidoo_core::model::Entity) -> Vec<String> {
    let Some(generic) = &entity.capabilities.generic else {
        return Vec::new();
    };
    let mut names = generic.signals.clone();
    if let Some(options) = generic.options.get("last") {
        names.extend(options.iter().cloned());
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn silent_names_an_existing_entity() {
        let (tx, _rx) = tokio::sync::mpsc::channel::<Publish>(8);
        let hub = Hub::new(&crate::config::Config::default(), tx);
        let flow = Flow::decode(
            serde_json::json!({
                "id": "quiet", "name": "quiet", "enabled": true, "mode": "single",
                "nodes": [
                    { "id": "t", "type": "trigger.silent",
                      "params": { "entity": "binary_sensor.smoke", "for": "50m" } },
                    { "id": "w", "type": "delay", "params": { "for": "1s" } },
                ],
                "edges": [{ "from": "t", "to": "w" }]
            })
            .to_string()
            .as_bytes(),
        )
        .unwrap();
        match hub.set_flow(flow).await {
            Err(HubError::InvalidFlow(reason)) => {
                assert_eq!(reason, "unknown entity `binary_sensor.smoke` in node `t`");
            }
            other => panic!("expected InvalidFlow, got {other:?}"),
        }
    }

    /// A flow that names no entity, so any hub takes it: a manual trigger and a delay.
    fn manual_flow(id: &str) -> serde_json::Value {
        serde_json::json!({
            "id": id, "name": id, "enabled": false, "mode": "single",
            "nodes": [
                { "id": "m", "type": "trigger.manual", "params": {} },
                { "id": "w", "type": "delay", "params": { "for": "1s" } },
            ],
            "edges": [{ "from": "m", "to": "w" }]
        })
    }

    fn online_hub(queue: usize) -> (Arc<Hub>, tokio::sync::mpsc::Receiver<Publish>) {
        let (tx, rx) = tokio::sync::mpsc::channel::<Publish>(queue);
        let hub = Hub::new(&crate::config::Config::default(), tx);
        hub.set_connection(ConnectionStatus::Online);
        (hub, rx)
    }

    /// An import bigger than the publish queue waits for the MQTT task to drain it between
    /// flows instead of overrunning it: every flow comes in.
    #[tokio::test]
    async fn import_waits_for_room_in_the_publish_queue() {
        let (hub, mut rx) = online_hub(4);
        tokio::spawn(async move {
            while rx.recv().await.is_some() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        });
        let ids: Vec<String> = (0..12).map(|n| format!("f{n:02}")).collect();
        let items = ids.iter().map(|id| manual_flow(id)).collect();
        let report = hub.import_flows(items, false).await.expect("import");
        assert_eq!(report.imported, ids);
        assert!(report.failed.is_empty(), "{:?}", report.failed);
    }

    /// A broker failure after some flows went in keeps the report: those flows are listed as
    /// imported, the one that failed and every later one as failed.
    #[tokio::test]
    async fn import_reports_what_went_in_before_a_broker_failure() {
        // One slot that nothing drains: the first flow fills it, the second finds it full.
        let (hub, _rx) = online_hub(1);
        let items = ["a", "b", "c"].map(manual_flow).to_vec();
        let report = hub
            .import_flows(items, false)
            .await
            .expect("a partial report");
        assert_eq!(report.imported, ["a"]);
        let failed: Vec<&str> = report.failed.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(failed, ["b", "c"]);
        assert_eq!(report.failed[0].reason, "publish: publish queue is full");
        assert_eq!(
            report.failed[1].reason,
            "not written: the import stopped at `b`"
        );
        assert!(hub.flow("a").is_some());
        assert!(hub.flow("b").is_none() && hub.flow("c").is_none());
    }

    /// With the broker down from the start nothing is written, and the import is refused as a
    /// whole rather than reported flow by flow.
    #[tokio::test]
    async fn import_with_the_broker_down_writes_nothing() {
        let (hub, _rx) = online_hub(4);
        hub.set_connection(ConnectionStatus::Connecting);
        let items = ["a", "b"].map(manual_flow).to_vec();
        match hub.import_flows(items, false).await {
            Err(HubError::Publish(_)) => {}
            other => panic!("expected Publish, got {other:?}"),
        }
        assert!(hub.flows().is_empty());
    }
}
