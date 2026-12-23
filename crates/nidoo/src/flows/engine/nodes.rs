//! Running one node of a flow: each kind has its handler.

use std::collections::BTreeMap;
use std::sync::Arc;

use nidoo_api::{StepOutcome, TriggerInfo};
use nidoo_core::flow::{Flow, Node, NodeKind, Scalar, parse_duration};
use nidoo_core::history::buckets::{Sample, readings_mean};

use super::actions::{
    run_ask, run_backup, run_command, run_flow_enable, run_flow_label, run_mqtt_publish,
    run_notify, run_speak,
};
use super::climate::{climate_eco, climate_hold};
use super::logic::{run_delay, run_if, run_limit, run_math, run_switch, run_time_between};
use super::triggers::{
    run_trigger_alarm, run_trigger_device_health, run_trigger_manual, run_trigger_off_peak,
    run_trigger_schedule, run_trigger_signal, run_trigger_silent, run_trigger_state,
    run_trigger_sun, run_trigger_wake_up,
};
use crate::flows::schedule::Now;
use crate::hub::Hub;

/// Runs one node: its outcome, the detail to record and the output port to follow.
pub(super) async fn run_node(
    hub: &Arc<Hub>,
    now: &Now,
    flow_id: &str,
    run_id: &str,
    node: &Node,
    trigger: Option<&TriggerInfo>,
    results: &mut BTreeMap<String, f64>,
) -> (StepOutcome, String, Vec<String>) {
    match &node.kind {
        NodeKind::TriggerState(params) => run_trigger_state(params, trigger),
        NodeKind::TriggerSignal(params) => run_trigger_signal(params, trigger),
        NodeKind::TriggerSilent(params) => run_trigger_silent(params, trigger),
        NodeKind::Limit(params) => run_limit(params, hub, now, flow_id, node),
        NodeKind::TriggerSchedule(params) => run_trigger_schedule(params),
        NodeKind::TriggerManual(p) => run_trigger_manual(p),
        NodeKind::TriggerOffPeak(params) => run_trigger_off_peak(params),
        NodeKind::TriggerAlarm(_) => run_trigger_alarm(trigger),
        NodeKind::TriggerSun(params) => run_trigger_sun(params),
        NodeKind::TriggerDeviceHealth(_) => run_trigger_device_health(trigger),
        NodeKind::TriggerWakeUp(params) => run_trigger_wake_up(params),
        NodeKind::ClimateHold(params) => climate_hold(hub, now, params).await,
        NodeKind::ClimateEco(params) => climate_eco(hub, now, params).await,
        NodeKind::FlowEnable(params) => run_flow_enable(params, hub, flow_id, run_id).await,
        NodeKind::FlowLabel(params) => run_flow_label(params, hub, flow_id, run_id).await,
        NodeKind::BackupRun(params) => run_backup(params, hub).await,
        NodeKind::Math(params) => match run_math(hub, now, params, trigger, results).await {
            Ok(detail) => (StepOutcome::Ok, detail, Vec::new()),
            Err(reason) => failed(reason),
        },
        NodeKind::TimeBetween(params) => run_time_between(params, hub, now),
        NodeKind::Switch(params) => run_switch(params, hub, now, trigger, results).await,
        NodeKind::Notify(params) => run_notify(params, hub, flow_id, run_id, trigger, results),
        NodeKind::MqttPublish(params) => run_mqtt_publish(params, hub, trigger, results),
        NodeKind::Ask(params) => run_ask(hub, results, trigger, params).await,
        NodeKind::Speak(params) => run_speak(params, hub, trigger, results).await,
        NodeKind::If(params) => run_if(params, hub, now, trigger, results).await,
        NodeKind::Delay(params) => run_delay(params).await,
        NodeKind::Command(params) => run_command(params, hub, results).await,
    }
}

/// A failed step: nothing to follow.
pub(super) fn failed(detail: String) -> (StepOutcome, String, Vec<String>) {
    (StepOutcome::Failed, detail, Vec::new())
}

/// The result a math card of this run stored under `name`.
pub(super) fn result_of(results: &BTreeMap<String, f64>, name: &str) -> Result<f64, String> {
    results
        .get(name)
        .copied()
        .ok_or_else(|| format!("no result {name} in this run"))
}

/// A scalar as shown in a step detail.
pub(super) fn scalar_text(value: &Scalar) -> String {
    match value {
        Scalar::Bool(b) => b.to_string(),
        Scalar::Number(n) => n.to_string(),
        Scalar::Text(t) => t.clone(),
    }
}

/// The value an `if` or `switch` node compares: the math result `result`, else `field` of
/// `entity` (else the value that fired the trigger), as its current value or, with `average`,
/// the mean of its readings over that window. `Ok(None)` when the value is unknown; `Err` carries the failure reason.
#[allow(clippy::too_many_arguments)]
pub(super) async fn node_left(
    hub: &Hub,
    now: &Now,
    entity: Option<&str>,
    field: Option<&str>,
    average: Option<&str>,
    result: Option<&str>,
    trigger: Option<&TriggerInfo>,
    results: &BTreeMap<String, f64>,
) -> Result<Option<Scalar>, String> {
    if let Some(name) = result {
        return result_of(results, name).map(|value| Some(Scalar::Number(value)));
    }
    let (entity, field) = match (entity, trigger) {
        (Some(entity), _) => (entity, field),
        (None, Some(trigger)) => match trigger.entity.as_deref() {
            Some(entity) => (entity, trigger.field.as_deref()),
            // A Manual card's value: nothing to read, nothing to average.
            None if average.is_some() => return Err("no entity to average".to_owned()),
            None => return Ok(Scalar::from_json(&trigger.value)),
        },
        (None, None) => return Err("no triggering entity".to_owned()),
    };
    Ok(match average {
        Some(window) => window_average(hub, entity, field, window, now())
            .await
            .map(Scalar::Number),
        None => hub.entity_value(entity, field),
    })
}

/// The entities the `if` and `switch` nodes of `flows` average, each with its longest window in
/// microseconds. A node without `entity` averages the entities its flow's triggers watch.
pub(super) fn averaged_windows(flows: &[Flow]) -> BTreeMap<String, i64> {
    let mut windows = BTreeMap::new();
    for flow in flows {
        let triggers: Vec<&String> = flow
            .nodes
            .iter()
            .filter_map(|node| match &node.kind {
                NodeKind::TriggerState(params) => Some(&params.entity),
                _ => None,
            })
            .collect();
        for node in &flow.nodes {
            if let NodeKind::Math(params) = &node.kind {
                for input in &params.inputs {
                    let Some(window) = input
                        .average
                        .as_deref()
                        .and_then(|w| parse_duration(w).ok())
                    else {
                        continue;
                    };
                    let micros = i64::try_from(window.as_micros()).unwrap_or(i64::MAX);
                    let longest = windows.entry(input.entity.clone()).or_insert(micros);
                    *longest = (*longest).max(micros);
                }
                continue;
            }
            let (entity, average) = match &node.kind {
                NodeKind::If(params) => (&params.entity, &params.average),
                NodeKind::Switch(params) => (&params.entity, &params.average),
                _ => continue,
            };
            let Some(window) = average.as_deref().and_then(|w| parse_duration(w).ok()) else {
                continue;
            };
            let micros = i64::try_from(window.as_micros()).unwrap_or(i64::MAX);
            let entities = match entity {
                Some(entity) => vec![entity],
                None => triggers.clone(),
            };
            for entity in entities {
                let longest = windows.entry(entity.clone()).or_insert(micros);
                *longest = (*longest).max(micros);
            }
        }
    }
    windows
}

/// The mean of the readings of `entity` (its recorded `field` when set) over the `window` ending
/// at `now`: the ones the hub kept, newest included, with history filling the part of the window
/// before them (after a restart, or a flow saved since). With no reading in the window the value
/// held throughout, the current one, is the mean. `None` when the entity is unknown, unavailable or not a number.
pub(super) async fn window_average(
    hub: &Hub,
    entity: &str,
    field: Option<&str>,
    window: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> Option<f64> {
    // A field is averaged only when it is the entity's recorded number, so its current value is
    // the number the readings and the history hold.
    let Scalar::Number(current) = hub.entity_value(entity, field)? else {
        return None;
    };
    let window = parse_duration(window).ok()?;
    let end = now.timestamp_micros();
    let start = end - i64::try_from(window.as_micros()).ok()?;
    let recent = hub.readings_since(entity, start);
    let recorded = match hub.history().map(|history| history.db()) {
        Some(Ok(db)) => match db.samples(start, end + 1, Some(entity)).await {
            Ok(rows) => rows.into_iter().map(|(_, sample)| sample).collect(),
            Err(err) => {
                tracing::warn!(%entity, %err, "average: history read failed");
                Vec::new()
            }
        },
        _ => Vec::<Sample>::new(),
    };
    Some(readings_mean(&recorded, &recent, start).unwrap_or(current))
}
