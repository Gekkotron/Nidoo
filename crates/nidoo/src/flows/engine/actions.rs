//! The nodes that act: commands, flows and labels, backups, alerts, speech and questions.

use std::collections::BTreeMap;
use std::sync::Arc;

use nidoo_api::{StepOutcome, TriggerInfo};
use nidoo_core::command::Publish;
use nidoo_core::flow::answer::{first_number, match_answer, not_understood};
use nidoo_core::flow::math::fit_to_entity;
use nidoo_core::flow::template::{Lang, TRIGGER_FIELDS, parse, render};
use nidoo_core::flow::{
    ASK_NONE_PORT, AskParams, BACKUP_FAILED_PORT, BACKUP_OK_PORT, BACKUP_PARTIAL_PORT,
    BackupRunParams, CommandParams, FlowEnableParams, FlowLabelParams, MqttPublishParams,
    NotifyParams, Reading, Scalar, SpeakParams, command_with_number, publish_topic_error,
};
use nidoo_core::model::Command;
use serde_json::Value;

use super::logic::number_text;
use super::nodes::{failed, result_of};
use crate::assist::stt::ask::{ASK_LIMIT, AskOutcome};
use crate::flows::labels::switch_detail;
use crate::hub::{Hub, HubError};
use crate::sound::SpeakTarget;
/// `flow.enable`: enables or disables a flow, this one by default.
pub(super) async fn run_flow_enable(
    params: &FlowEnableParams,
    hub: &Arc<Hub>,
    flow_id: &str,
    run_id: &str,
) -> (StepOutcome, String, Vec<String>) {
    let target = params.flow.as_deref().unwrap_or(flow_id);
    if hub.flow(target).is_none() {
        return failed(format!("unknown flow `{target}`"));
    }
    let result = if target == flow_id {
        hub.set_flow_enabled_by_run(target, params.enabled, run_id)
            .await
    } else {
        hub.set_flow_enabled(target, params.enabled).await
    };
    match result {
        Ok(_) => {
            let verb = if params.enabled {
                "enabled"
            } else {
                "disabled"
            };
            (StepOutcome::Ok, format!("{verb} {target}"), Vec::new())
        }
        Err(err) => failed(err.to_string()),
    }
}

/// `flow.label`: switches the flows carrying a label.
pub(super) async fn run_flow_label(
    params: &FlowLabelParams,
    hub: &Arc<Hub>,
    flow_id: &str,
    run_id: &str,
) -> (StepOutcome, String, Vec<String>) {
    match hub
        .switch_flow_label(&params.label, params.action, Some((flow_id, run_id)))
        .await
    {
        Ok(result) => (StepOutcome::Ok, switch_detail(&result), Vec::new()),
        // The reason alone: "unknown label `x`" reads better than "rejected: …".
        Err(HubError::Rejected(reason)) => failed(reason),
        Err(err) => failed(err.to_string()),
    }
}

/// `backup.run`: starts a backup, or joins the running one, and waits for it.
pub(super) async fn run_backup(
    params: &BackupRunParams,
    hub: &Arc<Hub>,
) -> (StepOutcome, String, Vec<String>) {
    let limit = std::time::Duration::from_secs(60 * u64::from(params.timeout_minutes));
    // The limit is the job's own when this step starts it; when it joins a running job
    // it is how long to wait. Dropping the wait (the run cancelled, the limit reached)
    // leaves the backup running.
    let waited = tokio::time::timeout(limit, hub.backup_and_wait(limit))
        .await
        .unwrap_or(Err(crate::backup::BackupError::TimeLimit));
    match waited {
        Ok(done) => (
            StepOutcome::Ok,
            backup_detail(
                &crate::backup::job::human_size(done.size),
                &done.host,
                &done.file,
                done.z2m_warning.as_deref(),
            ),
            // `execute` turns `partial` into `ok` when nothing is wired to it.
            vec![
                if done.z2m_warning.is_some() {
                    BACKUP_PARTIAL_PORT
                } else {
                    BACKUP_OK_PORT
                }
                .to_owned(),
            ],
        ),
        Err(err) => (
            StepOutcome::Ok,
            err.to_string(),
            vec![BACKUP_FAILED_PORT.to_owned()],
        ),
    }
}

/// `notify`: sends an alert to the phones.
pub(super) fn run_notify(
    params: &NotifyParams,
    hub: &Arc<Hub>,
    flow_id: &str,
    run_id: &str,
    trigger: Option<&TriggerInfo>,
    results: &BTreeMap<String, f64>,
) -> (StepOutcome, String, Vec<String>) {
    let lang = params.lang.unwrap_or_default();
    let fill = |text: &str| fill_text(hub, results, trigger, lang, text);
    let title = fill(&params.title);
    let mut alert = serde_json::json!({
        "v": 1,
        "id": params
            .id
            .clone()
            .unwrap_or_else(|| format!("flow-{flow_id}-{run_id}")),
        "title": title,
        "channel": params.channel.as_deref().unwrap_or("misc"),
        "severity": params.severity.as_deref().unwrap_or("info"),
    });
    for (key, value) in [
        ("body", params.body.as_deref().map(fill)),
        ("entity_id", params.entity_id.clone()),
        ("image_url", params.image_url.clone()),
    ] {
        if let Some(value) = value {
            alert[key] = Value::String(value);
        }
    }
    if let Some(silent) = params.silent {
        alert["silent"] = Value::Bool(silent);
    }
    match hub.notify("flow", &alert) {
        Ok(id) => (StepOutcome::Ok, format!("sent {id}: {title}"), Vec::new()),
        Err(rejected) => failed(rejected.reason),
    }
}

/// `speak`: says a sentence on the satellites of a room, or all of them.
pub(super) async fn run_speak(
    params: &SpeakParams,
    hub: &Arc<Hub>,
    trigger: Option<&TriggerInfo>,
    results: &BTreeMap<String, f64>,
) -> (StepOutcome, String, Vec<String>) {
    let text = fill_text(hub, results, trigger, speech_lang(hub), &params.text);
    let target = match &params.room {
        Some(room) => SpeakTarget::Room(room.clone()),
        None => SpeakTarget::All,
    };
    match hub.speak_in(target, &text, None, None).await {
        Ok(n) => (
            StepOutcome::Ok,
            format!("spoke on {n} satellite(s): {text}"),
            Vec::new(),
        ),
        Err(err) => failed(err.to_string()),
    }
}

/// `action.mqtt_publish`: publishes the payload on the node's topic with the hub's login.
pub(super) fn run_mqtt_publish(
    params: &MqttPublishParams,
    hub: &Arc<Hub>,
    trigger: Option<&TriggerInfo>,
    results: &BTreeMap<String, f64>,
) -> (StepOutcome, String, Vec<String>) {
    // Checked here too: a flow published straight to the broker never met `set_flow`.
    if let Some(reason) = publish_topic_error(&params.topic, &hub.reserved_topics) {
        return failed(reason);
    }
    let payload = match parse(&params.payload).and_then(|template| {
        let lookup = |id: &str| reading_in_run(hub, results, trigger, id);
        template.render_raw(&lookup, trigger_reading(hub, trigger).as_ref())
    }) {
        Ok(payload) => payload,
        Err(err) => return failed(err.reason),
    };
    let detail = format!("published to {}: {payload}", params.topic);
    match hub.publish(Publish {
        topic: params.topic.clone(),
        payload,
        retain: params.retain,
        qos: params.qos,
    }) {
        Ok(()) => (StepOutcome::Ok, detail, Vec::new()),
        Err(err) => failed(err.to_string()),
    }
}

/// How many times a `command` node sends a command that is safe to resend when no echo comes
/// back. A run nobody watches, such as the 01:00 lights-off, has no one to press again.
const COMMAND_TRIES: u32 = 3;

/// `command`: sends a command to an entity, its number from a math result when asked.
pub(super) async fn run_command(
    params: &CommandParams,
    hub: &Arc<Hub>,
    results: &BTreeMap<String, f64>,
) -> (StepOutcome, String, Vec<String>) {
    let mut kept_in_range = false;
    let command = match &params.value_from {
        Some(name) => {
            let value = match result_of(results, name) {
                Ok(value) => value,
                Err(reason) => return failed(reason),
            };
            match command_with_number(&params.command, value) {
                // A number entity takes what fits its range and step, as `save_to` does.
                Some(Command::SetNumber { value }) => {
                    let Some((min, max, step)) = hub.number_limits(&params.entity) else {
                        return failed(format!("unknown entity `{}`", params.entity));
                    };
                    let (fitted, clamped) = fit_to_entity(value, min, max, step);
                    kept_in_range = clamped;
                    Command::SetNumber { value: fitted }
                }
                Some(command) => command,
                None => return failed("this command takes no number".to_owned()),
            }
        }
        None => params.command.clone(),
    };
    match hub
        .send_command_retrying(&params.entity, command, COMMAND_TRIES)
        .await
    {
        Ok((response, sent)) if response.accepted => {
            let mut detail = "accepted".to_owned();
            if sent > 1 {
                detail.push_str(&format!(" after {sent} tries"));
            }
            if kept_in_range {
                detail.push_str(" (kept in range)");
            }
            (StepOutcome::Ok, detail, Vec::new())
        }
        Ok((response, sent)) => {
            let mut reason = response
                .reason
                .unwrap_or_else(|| "command not accepted".to_owned());
            if sent > 1 {
                reason.push_str(&format!(" ({sent} tries)"));
            }
            failed(reason)
        }
        Err(err) => failed(err.to_string()),
    }
}

/// The detail of a finished `backup.run` step; a warning says what the backup lacks.
pub(super) fn backup_detail(size: &str, host: &str, file: &str, warning: Option<&str>) -> String {
    let base = format!("Backed up {size} to {host} as {file}");
    match warning {
        Some(reason) => format!("{base}, without Zigbee2MQTT data: {reason}"),
        None => base,
    }
}

/// `text` with its placeholders filled: `{entity_id}` is the entity's value (a math result of
/// this run wins over an entity of the same name) and `{trigger}` the value that started the
/// run, with the unit and words of its entity. `validate` refused a text that does not parse, so
/// the fallback to the raw text never shows.
fn fill_text(
    hub: &Hub,
    results: &BTreeMap<String, f64>,
    trigger: Option<&TriggerInfo>,
    lang: Lang,
    text: &str,
) -> String {
    let lookup = |id: &str| reading_in_run(hub, results, trigger, id);
    let trigger = trigger_reading(hub, trigger);
    render(text, lang, &lookup, trigger.as_ref()).unwrap_or_else(|_| text.to_owned())
}

/// What `{id}` reads in this run: a `{trigger.…}` field of the trigger, else a math result,
/// which wins over an entity of the same name.
fn reading_in_run(
    hub: &Hub,
    results: &BTreeMap<String, f64>,
    trigger: Option<&TriggerInfo>,
    id: &str,
) -> Option<Reading> {
    if TRIGGER_FIELDS.contains(&id) {
        let key = id.strip_prefix("trigger.")?;
        return trigger?.data.get(key).map(|text| Reading {
            value: Scalar::Text(text.clone()),
            unit: None,
            device_class: None,
        });
    }
    results
        .get(id)
        .map(|value| Reading {
            value: Scalar::Number(*value),
            unit: None,
            device_class: None,
        })
        .or_else(|| hub.reading(id))
}

/// The value the trigger carried, with the unit and words of its entity.
fn trigger_reading(hub: &Hub, trigger: Option<&TriggerInfo>) -> Option<Reading> {
    let trigger = trigger?;
    let value = Scalar::from_json(&trigger.value)?;
    let mut reading = trigger
        .entity
        .as_deref()
        .and_then(|id| hub.reading(id))
        .unwrap_or(Reading {
            value: value.clone(),
            unit: None,
            device_class: None,
        });
    reading.value = value;
    Some(reading)
}

/// The language a spoken sentence's values are written in: French when the house speaks French,
/// English otherwise.
fn speech_lang(hub: &Hub) -> Lang {
    let house = hub
        .tts()
        .and_then(|tts| tts.status().languages.into_iter().next());
    match house.as_ref().and_then(|l| l.code.split('-').next()) {
        Some("fr") => Lang::Fr,
        _ => Lang::En,
    }
}

/// Below this much time left, a not-understood answer gets no retry.
const ASK_RETRY_MIN: std::time::Duration = std::time::Duration::from_secs(5);

/// Runs an ask card: says the question, listens, and picks the output port of the answer
/// heard. A heard answer that matches nothing gets one retry on the satellite that heard it.
/// Every way of not getting an answer leaves by `none` with the step Ok.
pub(super) async fn run_ask(
    hub: &Hub,
    results: &mut BTreeMap<String, f64>,
    trigger: Option<&TriggerInfo>,
    params: &AskParams,
) -> (StepOutcome, String, Vec<String>) {
    let none = |detail: String| (StepOutcome::Ok, detail, vec![ASK_NONE_PORT.to_owned()]);
    let lang = speech_lang(hub);
    let text = fill_text(hub, results, trigger, lang, &params.text);
    let target = match &params.room {
        Some(room) => SpeakTarget::Room(room.clone()),
        None => SpeakTarget::All,
    };
    // The whole step, retry included, stays within one limit.
    let deadline = tokio::time::Instant::now() + ASK_LIMIT;
    let (sid, first) = match hub.ask_aloud_within(target, &text, ASK_LIMIT).await {
        AskOutcome::Heard { sid, text } => (sid, text),
        AskOutcome::Silence => return none(format!("asked \"{text}\" → no answer")),
        AskOutcome::NoSatellite(reason) => return none(format!("ask: {reason}")),
        AskOutcome::Off => return none("ask: speech input is off".to_owned()),
    };
    let mut heard = vec![first];
    let mut found = match_answer(&params.answers, &heard[0]);
    let mut retry_failed = None;
    if found.is_none() {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left >= ASK_RETRY_MIN {
            let again = format!("{} {text}", not_understood(lang));
            match hub
                .ask_aloud_within(SpeakTarget::Satellite(sid), &again, left)
                .await
            {
                AskOutcome::Heard { text: second, .. } => {
                    found = match_answer(&params.answers, &second);
                    heard.push(second);
                }
                AskOutcome::Silence => {}
                AskOutcome::NoSatellite(reason) => retry_failed = Some(reason),
                AskOutcome::Off => retry_failed = Some("speech input is off".to_owned()),
            }
        }
    }
    let said = heard
        .iter()
        .map(|h| format!("\"{h}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let Some(index) = found else {
        let retry = retry_failed.map_or_else(String::new, |why| format!(" → retry: {why}"));
        return none(format!("asked \"{text}\" → heard {said}{retry} → none"));
    };
    let said_number = heard.last().and_then(|h| first_number(h));
    let number = said_number.or(params.default);
    let mut detail = format!(
        "asked \"{text}\" → heard {said} → {}",
        params.answers[index].label
    );
    if let (Some(name), Some(n)) = (&params.name, number) {
        results.insert(name.clone(), n);
        if said_number.is_some() {
            detail.push_str(&format!(" ({})", number_text(n)));
        } else {
            detail.push_str(&format!(" (default {})", number_text(n)));
        }
    }
    (StepOutcome::Ok, detail, vec![(index + 1).to_string()])
}
