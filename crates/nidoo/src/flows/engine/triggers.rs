//! The trigger nodes: the step records what started the run.

use nidoo_api::{StepOutcome, TriggerInfo};
use nidoo_core::flow::{
    TriggerManualParams, TriggerOffPeakParams, TriggerScheduleParams, TriggerSignalParams,
    TriggerSilentParams, TriggerStateParams, TriggerSunParams, TriggerWakeUpParams,
};

/// A state trigger: the value that started the run.
pub(super) fn run_trigger_state(
    params: &TriggerStateParams,
    trigger: Option<&TriggerInfo>,
) -> (StepOutcome, String, Vec<String>) {
    let detail = match trigger {
        Some(trigger) => format!("{} = {}", params.entity, trigger.value),
        None => "manual".to_owned(),
    };
    (StepOutcome::Ok, detail, Vec::new())
}

/// A signal trigger: what the entity sent.
pub(super) fn run_trigger_signal(
    params: &TriggerSignalParams,
    trigger: Option<&TriggerInfo>,
) -> (StepOutcome, String, Vec<String>) {
    let detail = match trigger {
        Some(trigger) => format!("{} sent {}", params.entity, trigger.value),
        None => "manual".to_owned(),
    };
    (StepOutcome::Ok, detail, Vec::new())
}

/// A silence trigger: how long the entity stayed quiet.
pub(super) fn run_trigger_silent(
    params: &TriggerSilentParams,
    trigger: Option<&TriggerInfo>,
) -> (StepOutcome, String, Vec<String>) {
    let detail = match trigger {
        Some(_) => format!("{} silent for {}", params.entity, params.for_),
        None => "manual".to_owned(),
    };
    (StepOutcome::Ok, detail, Vec::new())
}

/// A schedule trigger.
pub(super) fn run_trigger_schedule(
    params: &TriggerScheduleParams,
) -> (StepOutcome, String, Vec<String>) {
    (
        StepOutcome::Ok,
        format!("schedule {}", params.cron),
        Vec::new(),
    )
}

/// A manual trigger, with the value its card carries.
pub(super) fn run_trigger_manual(p: &TriggerManualParams) -> (StepOutcome, String, Vec<String>) {
    let detail = match &p.value {
        Some(value) => format!("manual: {}", value.to_json()),
        None => "manual".to_owned(),
    };
    (StepOutcome::Ok, detail, Vec::new())
}

/// An off-peak trigger: which edge.
pub(super) fn run_trigger_off_peak(
    params: &TriggerOffPeakParams,
) -> (StepOutcome, String, Vec<String>) {
    (
        StepOutcome::Ok,
        format!("off-peak {}", params.edge.wire_name()),
        Vec::new(),
    )
}

/// An alarm trigger: the alarm state that started the run.
pub(super) fn run_trigger_alarm(
    trigger: Option<&TriggerInfo>,
) -> (StepOutcome, String, Vec<String>) {
    let detail = match trigger {
        Some(trigger) => format!("alarm {}", trigger.value),
        None => "manual".to_owned(),
    };
    (StepOutcome::Ok, detail, Vec::new())
}

/// A device health trigger: which device entered the digest, and why.
pub(super) fn run_trigger_device_health(
    trigger: Option<&TriggerInfo>,
) -> (StepOutcome, String, Vec<String>) {
    let detail = match trigger {
        Some(t) => format!(
            "{}: {}",
            t.data.get("name").map_or("?", String::as_str),
            t.data.get("reason").map_or("?", String::as_str),
        ),
        None => "manual".to_owned(),
    };
    (StepOutcome::Ok, detail, Vec::new())
}

/// A sun trigger: sunrise or sunset and the offset.
pub(super) fn run_trigger_sun(params: &TriggerSunParams) -> (StepOutcome, String, Vec<String>) {
    (
        StepOutcome::Ok,
        format!(
            "sun {} {:+}m",
            format!("{:?}", params.which).to_lowercase(),
            params.offset()
        ),
        Vec::new(),
    )
}

/// A wake-up trigger: how long before the wake-up time.
pub(super) fn run_trigger_wake_up(
    params: &TriggerWakeUpParams,
) -> (StepOutcome, String, Vec<String>) {
    (
        StepOutcome::Ok,
        format!("wake-up -{}m", params.before_minutes),
        Vec::new(),
    )
}
