//! The voice gate: a sentence heard by a satellite may come from anyone in earshot, or from
//! a TV, so a plan that would touch the house's security is refused by voice unless that
//! kind of action is enabled for voice.
//!
//! Nothing the assistant does today is security-sensitive: lights, setpoints, shutters and
//! windows, TVs and plugs, the music and the vacuum all pass. Shutters and windows are not
//! part of this rule (decided 2026-11-09): voice opens them exactly like a typed sentence.
//! The gate is there for the first alarm, lock, garage or entrance door intent, which it
//! refuses from a satellite by default.

use crate::House;
use crate::plan::{Action, Plan};
use crate::view::Trace;
use nidoo_core::flow::Lang;
use nidoo_core::model::{Kind, SwitchType, is_window_covering};

/// What a security-sensitive action secures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sensitive {
    /// An alarm panel or a siren.
    Alarm,
    Lock,
    Garage,
    /// An entrance door or gate: a door cover or switch, or a cover that may be one.
    Door,
}

impl Sensitive {
    /// The French name, for the trace.
    fn name(self) -> &'static str {
        match self {
            Sensitive::Alarm => "alarme",
            Sensitive::Lock => "serrure",
            Sensitive::Garage => "porte de garage",
            Sensitive::Door => "porte d'entrée",
        }
    }
}

/// Whether `action` touches the house's security, and what. Read from the entity it targets,
/// so that any intent, a future one included, is covered: an alarm panel or a siren, a lock,
/// a cover that is not a window covering (a garage door, a gate, a door, or one with no class
/// that could be any of them), a door switch. An entity the house does not know is not
/// sensitive: the command layer refuses it anyway.
pub fn sensitive(action: &Action, house: &House) -> Option<Sensitive> {
    // No wildcard: a new kind of action is classified before it builds.
    let entity = match action {
        Action::Setpoint { .. } | Action::Timer { .. } | Action::CancelTimer { .. } => return None,
        Action::Light { entity, .. }
        | Action::Cover { entity, .. }
        | Action::Switch { entity, .. }
        | Action::Media { entity, .. }
        | Action::Speaker { entity, .. }
        | Action::Vacuum { entity, .. } => entity,
    };
    let e = house.entity(entity)?;
    if e.kind == Kind::AlarmPanel || e.protocol_kind == Kind::AlarmPanel {
        return Some(Sensitive::Alarm);
    }
    if e.component == "lock" {
        return Some(Sensitive::Lock);
    }
    // The same test as the Covers category, which the shutter intent picks from: every cover it
    // can move is a window covering, so none is sensitive.
    let cover = e.kind == Kind::Cover || e.protocol_kind == Kind::Cover;
    if cover && !is_window_covering(e.device_class.as_deref(), &e.ui) {
        return Some(if e.device_class.as_deref() == Some("garage") {
            Sensitive::Garage
        } else {
            Sensitive::Door
        });
    }
    match SwitchType::of(e.protocol_kind, &e.ui) {
        Some(SwitchType::Siren) => Some(Sensitive::Alarm),
        Some(SwitchType::Door) => Some(Sensitive::Door),
        _ => None,
    }
}

/// The plan of a sentence heard by a satellite: an act with a sensitive action not in
/// `allowed` is refused whole, with a reply and the reason in the trace; anything else passes
/// unchanged. A question passes too: its answer is planned again and gated then.
pub fn voice_gate(plan: Plan, house: &House, allowed: &[Sensitive]) -> Plan {
    let Plan::Act {
        actions,
        done,
        trace,
    } = plan
    else {
        return plan;
    };
    let refused = actions
        .iter()
        .filter_map(|a| sensitive(a, house))
        .find(|s| !allowed.contains(s));
    let Some(refused) = refused else {
        return Plan::Act {
            actions,
            done,
            trace,
        };
    };
    Plan::Answer {
        reply: match house.lang {
            Lang::Fr => "Par sécurité, je ne fais pas ça à la voix : utilise l'application.",
            Lang::En => "For safety, I don't do that by voice: use the app.",
        }
        .into(),
        trace: Trace {
            gate: Some(format!("à la voix : refusé ({})", refused.name())),
            ..trace
        },
    }
}

#[cfg(test)]
mod tests;
