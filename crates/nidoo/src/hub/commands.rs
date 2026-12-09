//! Sending commands to entities, and publishing to the broker.

use std::sync::atomic::Ordering;

use nidoo_api::{CommandResponse, ConnectionStatus, WsEvent, mask_secret};
use nidoo_core::command::{Publish, echo_confirms, map_command};
use nidoo_core::model::{Availability, Command, Kind};
use nidoo_core::types::command::expects_echo;
use tokio::sync::{broadcast, mpsc};

use crate::alarm::ALARM_ENTITY_ID;

use super::{Hub, HubError};

impl Hub {
    /// Maps `cmd`, publishes it and waits up to `confirm_timeout_ms` for the entity's value to
    /// change or for a report on one of its state topics (a no-op command is echoed
    /// unchanged). A button press, or a generic control with no state to report, is accepted
    /// once published. An availability message alone confirms nothing. An unknown or offline
    /// entity is rejected before anything is published, and a broker link that is down is
    /// [`HubError::Publish`] right away rather than a wait for an echo that cannot come.
    pub async fn send_command(&self, id: &str, cmd: Command) -> Result<CommandResponse, HubError> {
        if id == ALARM_ENTITY_ID {
            let Some(hub) = self.me.upgrade() else {
                return Err(HubError::Rejected("hub is shutting down".to_owned()));
            };
            return Ok(hub.alarm_command(cmd).await);
        }
        if let Some(group_id) = id.strip_prefix("group_") {
            if !self.groups_enabled {
                return Ok(CommandResponse {
                    accepted: false,
                    reason: Some("groups disabled".to_owned()),
                    state: None,
                });
            }
            return Ok(self.on_group_command(group_id, cmd).await);
        }
        // Subscribed before publishing, so a fast echo cannot slip between the two.
        let mut events = self.subscribe();
        let mut seen = self.state_seen.subscribe();
        let (publishes, before, no_echo_expected, kind) = {
            let reg = self.read();
            let entity = reg
                .entity(id)
                .ok_or_else(|| HubError::UnknownEntity(id.to_owned()))?;
            let state = reg.state(id).cloned().unwrap_or_default();
            if state.availability == Availability::Offline {
                return Err(HubError::Rejected("entity is offline".to_owned()));
            }
            // A button press, or a generic control with no state topic to echo on (a press,
            // a scene), is done once published: nothing will ever report it.
            let no_echo_expected = match &cmd {
                Command::Press => entity.kind == Kind::Button,
                Command::Control { control, .. } if entity.kind == Kind::Generic => {
                    nidoo_core::types::type_def(&entity.component)
                        .is_some_and(|def| !expects_echo(def, entity, control))
                }
                _ => false,
            };
            (
                map_command(entity, &state, &cmd, reg.templates())?,
                state.value,
                no_echo_expected,
                entity.protocol_kind,
            )
        };
        for publish in publishes {
            self.publish(publish)?;
            self.commands_sent.fetch_add(1, Ordering::Relaxed);
        }
        if no_echo_expected {
            return Ok(CommandResponse {
                accepted: true,
                reason: None,
                state: None,
            });
        }

        let confirmed = tokio::time::timeout(self.confirm_timeout, async {
            loop {
                tokio::select! {
                    event = events.recv() => match event {
                        // Only a value change counts here: an availability flip is a
                        // `StateChanged` too, and an echo with the same value comes through
                        // `state_seen` (which excludes availability-only topics).
                        Ok(WsEvent::StateChanged { id: changed, state })
                            if changed == id
                                && state.value != before
                                && echo_confirms(kind, &cmd, &before, &state.value) =>
                        {
                            return Some(state);
                        }
                        Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                        Err(broadcast::error::RecvError::Closed) => return None,
                    },
                    seen_id = seen.recv() => match seen_id {
                        Ok(seen_id) if seen_id.id == id => {
                            let state = self.read().state(id).cloned().unwrap_or_default();
                            // A media player's state also moves when someone else uses it:
                            // only the report its command asked for is the echo.
                            if echo_confirms(kind, &cmd, &before, &state.value) {
                                return Some(state);
                            }
                        }
                        Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                        Err(broadcast::error::RecvError::Closed) => return None,
                    },
                }
            }
        })
        .await
        .ok()
        .flatten();

        match confirmed {
            Some(mut state) => {
                if let Some(entity) = self.read().entity(id) {
                    mask_secret(entity, &mut state);
                }
                Ok(CommandResponse {
                    accepted: true,
                    reason: None,
                    state: Some(state),
                })
            }
            None => {
                let reason = format!(
                    "no state change within {} ms",
                    self.confirm_timeout.as_millis()
                );
                self.broadcast(WsEvent::CommandFailed {
                    id: id.to_owned(),
                    reason: reason.clone(),
                });
                Ok(CommandResponse {
                    accepted: false,
                    reason: Some(reason),
                    state: None,
                })
            }
        }
    }

    /// Hands a publish to the MQTT task without waiting. While the broker link is not
    /// `Online` the publish is refused: a write accepted during an outage would show in the
    /// hub, never reach the broker and vanish at the next restart. A full queue (64 publishes
    /// already pending) is an error for the caller too, not a hang.
    pub(crate) fn publish(&self, publish: Publish) -> Result<(), HubError> {
        if !matches!(*self.connection.borrow(), ConnectionStatus::Online) {
            return Err(HubError::Publish("broker offline".to_owned()));
        }
        self.publisher.try_send(publish).map_err(|err| match err {
            mpsc::error::TrySendError::Full(_) => {
                HubError::Publish("publish queue is full".to_owned())
            }
            mpsc::error::TrySendError::Closed(_) => {
                HubError::Publish("the MQTT task is gone".to_owned())
            }
        })
    }

    pub(crate) fn broadcast(&self, event: WsEvent) {
        // An error only means nobody is listening right now.
        let _ = self.events.send(event);
    }
}
