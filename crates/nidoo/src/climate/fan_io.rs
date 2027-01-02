//! The fan curve on the hub side: send the fan speeds the curve wants and keep its memory in the
//! decision.

use nidoo_climate::doc::{Decision, FanRestore, FanState, ZoneState};
use nidoo_climate::fan_curve::{Memory, curve_plan};

use super::inputs::OwnedZoneInputs;
use crate::hub::Hub;

impl Hub {
    /// Sends the fan commands of the room's fan curve for `decision` and keeps its memory in it.
    /// `skip` holds the units eco sent a fan command to in this pass; a unit that left the zone
    /// gets back the fan it had before the curve, once, like eco's.
    pub(super) async fn command_fan_curve(
        &self,
        inp: &OwnedZoneInputs,
        decision: &mut Decision,
        previous: &Memory,
        skip: &[String],
        now: u64,
    ) {
        let (here, departed): (Memory, Memory) = previous
            .clone()
            .into_iter()
            .partition(|(id, _)| inp.entity_ids.contains(id));
        let restores = departed
            .iter()
            .map(|(id, run)| {
                let restore = FanRestore {
                    was: run.was.clone(),
                    set: run.set.clone(),
                    state: run.state.clone(),
                };
                (id.clone(), restore)
            })
            .collect();
        let kept = self.restore_departed(restores, now).await;
        let mut runs: Memory = departed
            .into_iter()
            .filter(|(id, _)| kept.contains_key(id))
            .collect();

        let (mut memory, commands) = curve_plan(
            &here,
            decision,
            &inp.devices,
            &inp.settings.fan,
            inp.settings.state == ZoneState::Active,
            skip,
        );
        for command in commands {
            let landed = self
                .command_fan(&command.entity, &command.fan_mode, now)
                .await;
            match (memory.get_mut(&command.entity), landed) {
                // Set and confirmed.
                (Some(run), true) if run.set == command.fan_mode => run.state = FanState::Set,
                // Not confirmed: the entry stays `Sent`, and the next pass looks again.
                (Some(_), _) => {}
                // A put-back that did not land: keep the memory, try again next pass.
                (None, false) => {
                    if let Some(run) = here.get(&command.entity) {
                        memory.insert(command.entity, run.clone());
                    }
                }
                (None, true) => {}
            }
        }
        memory.append(&mut runs);
        decision.fan_curve = memory;
    }
}
