//! Sending commands to entities, and publishing to the broker.

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::time::Duration;

use nidoo_api::{CommandResponse, ConnectionStatus, WsEvent, mask_secret};
use nidoo_core::command::{Publish, echo_confirms, map_command};
use nidoo_core::model::{Availability, Command, Entity, Kind};
use nidoo_core::types::command::expects_echo;
use serde_json::Value;
use tokio::sync::{broadcast, mpsc};
use tokio::time::Instant;

use crate::alarm::ALARM_ENTITY_ID;

use super::{Hub, HubError};

/// How one send of a command ended.
pub(super) enum Sent {
    /// Confirmed by its echo, accepted with no echo to wait for, or refused.
    Answered(Box<CommandResponse>),
    /// Published, and nothing came back within the confirm timeout (for a group, from some
    /// of its members within the group window): the reason.
    NoEcho(String),
}

/// Whether `cmd` sent to `entity` is done once published, because nothing will ever report
/// it: a button press, a generic control with no state topic to echo on (a press, a scene),
/// or a tilt on a cover that does not report its tilt (no string `tilt_status_topic`).
pub(super) fn no_echo_expected(entity: &Entity, cmd: &Command) -> bool {
    match cmd {
        Command::Press => entity.kind == Kind::Button,
        Command::Control { control, .. } if entity.kind == Kind::Generic => {
            nidoo_core::types::type_def(&entity.component)
                .is_some_and(|def| !expects_echo(def, entity, control))
        }
        Command::SetTilt { .. } | Command::OpenTilt | Command::CloseTilt => {
            // The cover reader only reads a tilt from a string topic, so anything else
            // (null, a number) can no more echo one than a missing key.
            entity.kind == Kind::Cover
                && entity
                    .bindings
                    .config
                    .get("tilt_status_topic")
                    .and_then(Value::as_str)
                    .is_none()
        }
        _ => false,
    }
}

impl Hub {
    /// Maps `cmd`, publishes it and waits up to `confirm_timeout_ms` for the entity's value to
    /// change or for a report on one of its state topics (a no-op command is echoed
    /// unchanged). A button press, a generic control with no state to report, or a tilt on a
    /// cover with no `tilt_status_topic`, is accepted once published. An availability message
    /// alone confirms nothing. An unknown or offline entity is rejected before anything is
    /// published, and a broker link that is down is [`HubError::Publish`] right away rather
    /// than a wait for an echo that cannot come.
    pub async fn send_command(&self, id: &str, cmd: Command) -> Result<CommandResponse, HubError> {
        Ok(match self.send_once(id, cmd, &mut BTreeSet::new()).await? {
            Sent::Answered(response) => *response,
            Sent::NoEcho(reason) => self.no_echo(id, reason),
        })
    }

    /// [`Self::send_command`], sent again when no echo came back, up to `tries` sends in
    /// all, for a command that is [safe to resend](Command::safe_to_resend): a Zigbee
    /// delivery that failed once usually lands the next time. Any other command is sent
    /// once. A refusal is never retried. A group's later sends go only to the members that
    /// have not reported yet. Returns the last response and how many sends it
    /// took.
    pub async fn send_command_retrying(
        &self,
        id: &str,
        cmd: Command,
        tries: u32,
    ) -> Result<(CommandResponse, u32), HubError> {
        let tries = if cmd.safe_to_resend() {
            tries.max(1)
        } else {
            1
        };
        let mut sent = 1;
        let mut confirmed = BTreeSet::new();
        loop {
            match self.send_once(id, cmd.clone(), &mut confirmed).await? {
                Sent::Answered(response) => return Ok((*response, sent)),
                Sent::NoEcho(reason) if sent < tries => {
                    tracing::warn!(entity = %id, attempt = sent, %reason, "no echo, sending again");
                    sent += 1;
                }
                Sent::NoEcho(reason) => return Ok((self.no_echo(id, reason), sent)),
            }
        }
    }

    /// The failed response to a command whose echo never came, told to the clients too.
    pub(super) fn no_echo(&self, id: &str, reason: String) -> CommandResponse {
        self.broadcast(WsEvent::CommandFailed {
            id: id.to_owned(),
            reason: reason.clone(),
        });
        CommandResponse {
            accepted: false,
            reason: Some(reason),
            state: None,
        }
    }

    /// One send of [`Self::send_command`], without telling anyone when the echo is missing.
    /// `confirmed` is the group members that reported on an earlier send (see
    /// [`Self::group_command_once`]); any other entity ignores it.
    async fn send_once(
        &self,
        id: &str,
        cmd: Command,
        confirmed: &mut BTreeSet<String>,
    ) -> Result<Sent, HubError> {
        if id == ALARM_ENTITY_ID {
            let Some(hub) = self.me.upgrade() else {
                return Err(HubError::Rejected("hub is shutting down".to_owned()));
            };
            return Ok(Sent::Answered(Box::new(hub.alarm_command(cmd).await)));
        }
        if let Some(group_id) = id.strip_prefix("group_") {
            if !self.groups_enabled {
                return Ok(Sent::Answered(Box::new(CommandResponse {
                    accepted: false,
                    reason: Some("groups disabled".to_owned()),
                    state: None,
                })));
            }
            return Ok(self.group_command_once(group_id, cmd, confirmed).await);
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
            let no_echo_expected = no_echo_expected(entity, &cmd);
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
            return Ok(Sent::Answered(Box::new(CommandResponse {
                accepted: true,
                reason: None,
                state: None,
            })));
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

        Ok(match confirmed {
            Some(mut state) => {
                if let Some(entity) = self.read().entity(id) {
                    mask_secret(entity, &mut state);
                }
                Sent::Answered(Box::new(CommandResponse {
                    accepted: true,
                    reason: None,
                    state: Some(state),
                }))
            }
            None => Sent::NoEcho(format!(
                "no state change within {} ms",
                self.confirm_timeout.as_millis()
            )),
        })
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

    /// Waits (up to 5 s) while the publish queue is over half full, so a burst of writes
    /// leaves room for commands and gives the MQTT task time to drain it. With the broker away
    /// it does not wait: the publish that follows fails at once.
    pub(crate) async fn wait_for_publish_room(&self) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.publisher.capacity() < self.publisher.max_capacity() / 2
            && Instant::now() < deadline
            && matches!(*self.connection.borrow(), ConnectionStatus::Online)
        {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    pub(crate) fn broadcast(&self, event: WsEvent) {
        // An error only means nobody is listening right now.
        let _ = self.events.send(event);
    }
}
