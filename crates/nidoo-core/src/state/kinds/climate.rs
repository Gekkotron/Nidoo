//! Climate: one topic (+ template) per field; `value_template` is the fallback template.

use crate::model::{ClimateState, Entity, EntityState, StateValue};
use crate::state::util::Message;
use crate::state::{Applied, StateError};
use crate::template::Templates;

pub(super) fn apply(
    entity: &Entity,
    state: &mut EntityState,
    topic: &str,
    payload: &str,
    templates: &Templates,
) -> Result<Applied, StateError> {
    let message = Message {
        templates,
        config: &entity.bindings.config,
        topic,
        payload,
    };
    let mut climate = match &state.value {
        StateValue::Climate(c) => c.clone(),
        _ => ClimateState::default(),
    };
    let mut applied = Applied::NotForThisEntity;
    message.number_field(
        "current_temperature_topic",
        "current_temperature_template",
        &mut applied,
        &mut climate.current,
    )?;
    message.number_field(
        "temperature_state_topic",
        "temperature_state_template",
        &mut applied,
        &mut climate.target,
    )?;
    message.text_field(
        "mode_state_topic",
        "mode_state_template",
        &mut applied,
        &mut climate.mode,
    )?;
    message.text_field(
        "fan_mode_state_topic",
        "fan_mode_state_template",
        &mut applied,
        &mut climate.fan_mode,
    )?;
    message.text_field_or(
        "preset_mode_state_topic",
        "preset_mode_value_template",
        none_preset(&entity.capabilities.preset_modes),
        &mut applied,
        &mut climate.preset,
    )?;
    message.text_field(
        "action_topic",
        "action_template",
        &mut applied,
        &mut climate.action,
    )?;
    if applied == Applied::Changed {
        state.value = StateValue::Climate(climate);
    }
    Ok(applied)
}

/// The `none` entry of the climate's presets, as offered: Home Assistant's "no preset" choice, a
/// preset of its own when the climate has it.
fn none_preset(presets: &[String]) -> Option<&str> {
    presets
        .iter()
        .map(String::as_str)
        .find(|preset| preset.eq_ignore_ascii_case("none"))
}
