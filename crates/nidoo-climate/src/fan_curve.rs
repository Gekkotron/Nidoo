//! The fan curve: the further a room is from its target, the faster its climate units' fans run.
//!
//! Pure. The hub passes the memory kept in the zone's previous decision, the new decision and
//! the devices, sends the returned commands and keeps the returned memory in the new decision.

use std::collections::BTreeMap;

use crate::decide::Device;
use crate::doc::{Decision, FanCurveRun, FanCurveSettings, FanState, Mode, Setpoint, Source};
pub use crate::eco::FanCommand;

/// Entity -> what the curve remembers of its fan.
pub type Memory = BTreeMap<String, FanCurveRun>;

/// The fan commands of the curve for `decision` and the memory to keep with it.
///
/// The curve runs in an active zone (`active`) whose decision is a room target with a reading:
/// the schedule, an empty-room setback or a boost. Under any other decision it pauses: nothing is
/// sent and the memory is kept. It drives only the units the decision drives (not held, not off)
/// that list the step's fan mode, and skips the units in `skip` (eco commanded them this pass).
///
/// A fan moved by hand is left alone until the room target changes. With the curve off or the
/// zone no longer active, each unit still at the curve's speed gets back the fan it had before
/// the curve first changed it, once.
pub fn curve_plan(
    previous: &Memory,
    decision: &Decision,
    devices: &[Device],
    settings: &FanCurveSettings,
    active: bool,
    skip: &[String],
) -> (Memory, Vec<FanCommand>) {
    let mut memory = previous.clone();
    let mut commands = Vec::new();
    let fan_of = |id: &str| {
        devices
            .iter()
            .find(|d| d.id == id)
            .and_then(|d| d.fan_mode.clone())
    };

    if !(active && settings.enabled && !settings.steps.is_empty()) {
        memory.retain(|id, run| {
            let Some(current) = fan_of(id) else {
                return true;
            };
            if run.state != FanState::Released && current == run.set && current != run.was {
                commands.push(FanCommand {
                    entity: id.clone(),
                    fan_mode: run.was.clone(),
                });
            }
            false
        });
        return (memory, commands);
    }

    let running = matches!(
        decision.source,
        Source::Schedule | Source::Empty | Source::Boost
    );
    let (Some(mode), Some(Setpoint::Temp(target)), Some(reading), true) =
        (decision.mode, decision.setpoint, decision.reading, running)
    else {
        return (memory, commands);
    };
    let gap = match mode {
        Mode::Heat => target - reading,
        Mode::Cool => reading - target,
    };

    for device in devices {
        let id = &device.id;
        if skip.contains(id) {
            continue;
        }
        let Some(current) = device.fan_mode.clone() else {
            continue;
        };
        let driven = decision
            .entities
            .get(id)
            .is_some_and(|t| !t.held && t.mode != "off");
        if !driven {
            continue;
        }
        let entry = memory.get(id).cloned();
        let Some(step) = settings.step_for(gap, entry.as_ref().map(|r| r.step)) else {
            continue;
        };
        let want = &settings.steps[step].fan_mode;
        if !device.caps.fan_modes.contains(want) {
            continue;
        }
        let mut send = || {
            commands.push(FanCommand {
                entity: id.clone(),
                fan_mode: want.clone(),
            })
        };
        let at = |was: String, state: FanState| FanCurveRun {
            was,
            set: want.clone(),
            state,
            step,
            target,
        };
        // Take the fan from where it is now: at the step already, or send the step.
        let mut take = |was: String| {
            if current == *want {
                at(was, FanState::Set)
            } else {
                send();
                at(
                    was,
                    FanState::Sent {
                        from: current.clone(),
                    },
                )
            }
        };
        let next = match entry {
            None => take(current.clone()),
            Some(r) => match r.state.clone() {
                // Left to the user until the room target moves.
                FanState::Released if r.target == target => FanCurveRun { step, ..r },
                FanState::Released => take(r.was),
                // At what the curve set (or seen landing): follow the step.
                FanState::Set | FanState::Sent { .. } if current == r.set => take(r.was),
                // Still where it was when sent: the command did not land, send it again.
                FanState::Sent { from } if current == from => {
                    send();
                    at(r.was, FanState::Sent { from })
                }
                // Anywhere else: the user moved it.
                _ => FanCurveRun {
                    state: FanState::Released,
                    step,
                    target,
                    ..r
                },
            },
        };
        memory.insert(id.clone(), next);
    }
    (memory, commands)
}

#[cfg(test)]
mod tests;
