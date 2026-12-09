//! The nodes that decide or wait: limit, time range, switch, if, delay and math.

use std::collections::BTreeMap;
use std::sync::Arc;

use chrono::Timelike;

use nidoo_api::{StepOutcome, TriggerInfo};
use nidoo_core::flow::math::{fit_to_entity, parse_formula};
use nidoo_core::flow::sun::is_dark_with_offset;
use nidoo_core::flow::{
    DelayParams, IfParams, LimitParams, MathParams, Missing, Node, Op, Scalar, SwitchParams,
    TimeBetweenParams, compare, format_duration, in_time_range, parse_clock, pick_duration,
    switch_exits, window,
};
use nidoo_core::model::Command;
use serde_json::Value;

use super::LIMITED;
use super::nodes::{failed, node_left, result_of, scalar_text, window_average};
use crate::clock;
use crate::flows::schedule::{Now, now_in};
use crate::hub::Hub;

/// `limit`: passes while the node ran fewer than `max` times in the window, else ends the run
/// on its `limited` port.
pub(super) fn run_limit(
    params: &LimitParams,
    hub: &Arc<Hub>,
    now: &Now,
    flow_id: &str,
    node: &Node,
) -> (StepOutcome, String, Vec<String>) {
    match window(&params.per) {
        Ok(per) => match hub.limit_pass(flow_id, &node.id, params.max, per, now()) {
            Ok(passes) => (
                StepOutcome::Ok,
                format!(
                    "passed ({passes} of {} in the last {})",
                    params.max, params.per
                ),
                Vec::new(),
            ),
            // `execute` ends the run on this port.
            Err(_) => (
                StepOutcome::Ok,
                format!("limited: {} in the last {}", params.max, params.per),
                vec![LIMITED.to_owned()],
            ),
        },
        Err(err) => failed(err),
    }
}

/// `time.between`: the `in` port when the local time is in the range, `out` otherwise.
pub(super) fn run_time_between(
    params: &TimeBetweenParams,
    hub: &Arc<Hub>,
    now: &Now,
) -> (StepOutcome, String, Vec<String>) {
    let (Ok(from), Ok(to)) = (parse_clock(&params.from), parse_clock(&params.to)) else {
        return failed("time is not HH:MM".to_owned());
    };
    let local = now().with_timezone(&hub.zone());
    let minute = u16::try_from(local.hour() * 60 + local.minute()).unwrap_or(0);
    let port = if in_time_range(from, to, minute) {
        "in"
    } else {
        "out"
    };
    (
        StepOutcome::Ok,
        format!("{:02}:{:02} → {port}", local.hour(), local.minute()),
        vec![port.to_owned()],
    )
}

/// `switch`: the exits whose case matches the value.
pub(super) async fn run_switch(
    params: &SwitchParams,
    hub: &Arc<Hub>,
    now: &Now,
    trigger: Option<&TriggerInfo>,
    results: &BTreeMap<String, f64>,
) -> (StepOutcome, String, Vec<String>) {
    let left = match node_left(
        hub,
        now,
        params.entity.as_deref(),
        params.field.as_deref(),
        params.average.as_deref(),
        params.result.as_deref(),
        trigger,
        results,
    )
    .await
    {
        Ok(left) => left,
        Err(reason) => return failed(reason),
    };
    let exits = match switch_exits(params, left.as_ref()) {
        Ok(exits) => exits,
        Err(err) => return failed(err.to_string()),
    };
    let taken = if exits.is_empty() {
        "none".to_owned()
    } else {
        exits.join(",")
    };
    let detail = match (&left, params.average.as_deref()) {
        (None, _) => format!("unknown → {taken}"),
        (Some(Scalar::Number(mean)), Some(window)) => {
            format!("average {window} = {mean:.1} → {taken}")
        }
        (Some(value), _) => format!("{} → {taken}", scalar_text(value)),
    };
    (StepOutcome::Ok, detail, exits)
}

/// `if`: the `true` or `false` port after the comparison.
pub(super) async fn run_if(
    params: &IfParams,
    hub: &Arc<Hub>,
    now: &Now,
    trigger: Option<&TriggerInfo>,
    results: &BTreeMap<String, f64>,
) -> (StepOutcome, String, Vec<String>) {
    if params.op == Op::IsOffPeak {
        let off_peak = hub.off_peak_now(now_in(now, hub.zone())).off_peak;
        let port = if off_peak { "true" } else { "false" };
        return (
            StepOutcome::Ok,
            format!("is_off_peak → {off_peak}"),
            vec![port.to_owned()],
        );
    }
    if params.op == Op::IsDark {
        let (lat, lon) = hub.house_point();
        let dark = is_dark_with_offset(lat, lon, now(), params.dark_offset());
        let port = if dark { "true" } else { "false" };
        return (
            StepOutcome::Ok,
            format!("is_dark → {dark}"),
            vec![port.to_owned()],
        );
    }
    let Some(right) = Scalar::from_json(params.value.as_ref().unwrap_or(&Value::Null)) else {
        return failed("value is not a scalar".to_owned());
    };
    let left = match node_left(
        hub,
        now,
        params.entity.as_deref(),
        params.field.as_deref(),
        params.average.as_deref(),
        params.result.as_deref(),
        trigger,
        results,
    )
    .await
    {
        Ok(left) => left,
        Err(reason) => return failed(reason),
    };
    match (&left, params.missing) {
        (None, Some(Missing::True)) => {
            return (
                StepOutcome::Ok,
                "missing → true".to_owned(),
                vec!["true".to_owned()],
            );
        }
        (None, Some(Missing::False)) => {
            return (
                StepOutcome::Ok,
                "missing → false".to_owned(),
                vec!["false".to_owned()],
            );
        }
        _ => {}
    }
    let shown = |outcome: bool| match (params.average.as_deref(), &left) {
        (Some(window), Some(Scalar::Number(mean))) => {
            format!("average {window} = {mean:.1} → {outcome}")
        }
        // The value compared, so a run's history shows why it went that way.
        (_, Some(value)) => format!("{} → {outcome}", scalar_text(value)),
        (_, None) => format!("unknown → {outcome}"),
    };
    match compare(left.as_ref(), params.op, &right) {
        Ok(true) => (StepOutcome::Ok, shown(true), vec!["true".to_owned()]),
        Ok(false) => (StepOutcome::Ok, shown(false), vec!["false".to_owned()]),
        Err(err) => failed(err.to_string()),
    }
}

/// `delay`: waits the time given, or a random time in the range.
pub(super) async fn run_delay(params: &DelayParams) -> (StepOutcome, String, Vec<String>) {
    match params.bounds() {
        Ok((low, None)) => {
            tokio::time::sleep(low).await;
            (
                StepOutcome::Ok,
                format!("waited {}", params.for_),
                Vec::new(),
            )
        }
        Ok((low, Some(high))) => {
            let duration = pick_duration(low, Some(high), clock::random_roll());
            tokio::time::sleep(duration).await;
            let detail = format!(
                "waited {} ({} to {})",
                format_duration(duration),
                params.for_,
                params.up_to.as_deref().unwrap_or_default()
            );
            (StepOutcome::Ok, detail, Vec::new())
        }
        Err(reason) => failed(reason),
    }
}

/// A number as shown in a step detail: at most 2 decimals, trailing zeros trimmed.
pub(super) fn number_text(value: f64) -> String {
    let text = format!("{value:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

/// Runs a math card: reads its inputs, evaluates the formula, keeps the result under the
/// card's name for the rest of the run and, with `save_to`, writes it to that number entity
/// (rounded to its step, kept in its range). Returns the step detail.
pub(super) async fn run_math(
    hub: &Hub,
    now: &Now,
    params: &MathParams,
    trigger: Option<&TriggerInfo>,
    results: &mut BTreeMap<String, f64>,
) -> Result<String, String> {
    let formula = parse_formula(&params.formula).map_err(|err| err.to_string())?;
    // Each input is read now but fails the step only if the formula reads it (an unused input
    // or one in an untaken `if` branch never does), so the editor's preview and the hub agree.
    let mut inputs: Vec<(&str, Result<f64, String>)> = Vec::new();
    for input in &params.inputs {
        let value = match &input.average {
            Some(window) => window_average(hub, &input.entity, None, window, now())
                .await
                .map(Scalar::Number),
            None => hub.entity_scalar(&input.entity),
        };
        let number = match value {
            Some(Scalar::Number(n)) => Ok(n),
            Some(Scalar::Bool(b)) => Ok(f64::from(u8::from(b))),
            Some(Scalar::Text(_)) => Err(format!("{} is not a number", input.name)),
            None => Err(format!("{} is unknown", input.name)),
        };
        inputs.push((input.name.as_str(), number));
    }
    let trigger_number = trigger.and_then(|t| match &t.value {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    });
    let value = formula.eval(&|name| {
        if let Some((_, value)) = inputs.iter().find(|(input, _)| *input == name) {
            value.clone()
        } else if name == "trigger" {
            trigger_number.ok_or_else(|| "trigger has no number".to_owned())
        } else {
            result_of(results, name)
        }
    })?;
    results.insert(params.name.clone(), value);
    let shown = inputs
        .iter()
        .map(|(name, value)| match value {
            Ok(value) => format!("{name}={}", number_text(*value)),
            Err(_) => format!("{name}=?"),
        })
        .collect::<Vec<_>>()
        .join(", ");
    let mut detail = if shown.is_empty() {
        String::new()
    } else {
        format!("{shown} → ")
    };
    detail.push_str(&format!("{} = {}", params.name, number_text(value)));
    let Some(target) = &params.save_to else {
        return Ok(detail);
    };
    let Some((min, max, step)) = hub.number_limits(target) else {
        return Err(format!("{detail} → unknown entity `{target}`"));
    };
    let (saved, clamped) = fit_to_entity(value, min, max, step);
    detail.push_str(&format!(" → {target} = {}", number_text(saved)));
    if clamped {
        detail.push_str(" (kept in range)");
    }
    let refusal = match hub
        .send_command(target, Command::SetNumber { value: saved })
        .await
    {
        Ok(response) if response.accepted => return Ok(detail),
        Ok(response) => response
            .reason
            .unwrap_or_else(|| "command not accepted".to_owned()),
        Err(err) => err.to_string(),
    };
    Err(format!("{detail} → {refusal}"))
}
