//! The MQTT connection: status, subscriptions and the broker callbacks.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use nidoo_api::{ConnectionStatus, WsEvent};
use tokio::sync::{broadcast, watch};

use crate::clock;

use super::Hub;

impl Hub {
    /// The broker accepted the connection: the push token map is rebuilt from scratch.
    pub fn on_connected(&self) {
        self.push.on_connected();
    }

    /// The broker acknowledged the full on-connect subscription (push filters included): the
    /// retained tokens are on their way, the push service starts its settle delay.
    pub fn on_suback(&self) {
        self.subscribed_at
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get_or_insert_with(std::time::Instant::now);
        self.push.on_subscribed();
        self.solar_subscribed.send_replace(true);
    }

    /// Turns `true` once the broker acknowledged the on-connect subscription (the solar poller
    /// waits for it before reading the retained cache).
    pub fn solar_subscribed(&self) -> tokio::sync::watch::Receiver<bool> {
        self.solar_subscribed.subscribe()
    }

    /// The bridge's lock is released before the alert goes to the push service.
    pub(super) fn on_frigate_event(&self, payload: &[u8]) {
        let Some((_, bridge)) = &self.frigate else {
            return;
        };
        let alert = bridge
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .on_event(payload, clock::now());
        if let Some(alert) = alert
            && let Err(rejected) = self.notify("frigate", &alert)
        {
            tracing::warn!(?rejected, "a Frigate alert was rejected");
        }
    }

    /// One Mosquitto log line for the ACL watchdog: from the log topic, or from the tail task
    /// when the source is a file. The watchdog's lock is released before the alert goes out.
    pub fn on_acl_line(&self, line: &str) {
        let Some(acl) = &self.acl_watchdog else {
            return;
        };
        let alert = acl
            .dog
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .on_line(line, clock::now());
        self.raise_system(alert);
    }

    /// Topics to subscribe to beyond the push ones: Frigate's events when the bridge is on, the
    /// gateway health states and the broker log topic when their watchdogs are.
    pub fn extra_filters(&self) -> Vec<String> {
        let gateway = self.gateway_watchdog.iter().map(|dog| {
            dog.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .filter()
        });
        let acl = self.acl_watchdog.iter().filter_map(|acl| acl.topic.clone());
        let climate = self
            .climate_prefix()
            .into_iter()
            .flat_map(nidoo_climate::topics::filters)
            // Always: the filters are fixed at (re)connect, and the alarm can be enabled later.
            .chain(std::iter::once(self.push.responses_topic()));
        let alarm = nidoo_alarm::topics::filters(&self.alarm.prefix);
        let broker_log = self
            .broker_clients
            .get()
            .filter(|_| {
                !self.acl_watchdog.iter().any(|acl| {
                    acl.topic.as_deref().is_some_and(|filter| {
                        nidoo_watchdog::topic_matches(filter, super::BROKER_LOG_FILTER)
                    })
                })
            })
            .map(|_| super::BROKER_LOG_FILTER.to_owned());
        self.frigate
            .iter()
            .map(|(topic, _)| topic.clone())
            .chain(gateway)
            .chain(acl)
            .chain(broker_log)
            .chain(climate)
            .chain(alarm)
            .chain(std::iter::once(
                crate::system::services::RETAINED_TOPIC.to_owned(),
            ))
            .chain(std::iter::once(crate::sound::SPOKEN_TOPIC.to_owned()))
            .collect()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<WsEvent> {
        self.events.subscribe()
    }

    pub fn connection(&self) -> watch::Receiver<ConnectionStatus> {
        self.connection.subscribe()
    }

    /// Records the broker link's status and broadcasts it when it changed.
    pub fn set_connection(&self, status: ConnectionStatus) {
        let changed = self.connection.send_if_modified(|current| {
            if *current == status {
                false
            } else {
                *current = status.clone();
                true
            }
        });
        if changed {
            if status != ConnectionStatus::Online {
                self.link_epoch.fetch_add(1, Ordering::SeqCst);
            }
            self.broadcast(WsEvent::ConnectionChanged(status));
        }
    }

    /// Every topic some entity reads.
    pub fn subscription_topics(&self) -> BTreeSet<String> {
        let mut topics = self.read().subscription_topics().clone();
        topics.extend(self.watched_button_topics().into_keys());
        topics
    }

    /// The wake-up the MQTT task waits on to re-diff its subscriptions.
    pub fn subscriptions_wakeup(&self) -> Arc<tokio::sync::Notify> {
        Arc::clone(&self.subscriptions_changed)
    }

    /// How long the MQTT task waits after a subscription change before diffing.
    pub fn subscription_debounce(&self) -> Duration {
        self.subscription_debounce
    }
}
