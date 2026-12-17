//! The device health digest as a push: when the set of devices that need attention changes, one
//! replaceable "system" alert lists them. It follows the "notify me" system switch and uses the
//! default [`HealthThresholds`]; the report route and the MCP tool take their own.

use std::sync::Arc;
use std::time::Duration;

use nidoo_api::{DeviceProblem, HealthReport, HealthThresholds, device_health, device_views};
use serde_json::{Value, json};
use tokio::time::{Instant, MissedTickBehavior};

use crate::clock;
use crate::hub::Hub;

/// How often the watch looks at the devices.
const WATCH_EVERY: Duration = Duration::from_secs(60 * 60);

/// The first look waits this long after boot, so devices have time to report.
const FIRST_LOOK: Duration = Duration::from_secs(10 * 60);

/// Device lines in the alert body.
const MAX_LINES: usize = 8;

/// One id, so the newest digest replaces the one before it.
const ALERT_ID: &str = "device-health";

type Fingerprint = Vec<(String, Vec<DeviceProblem>)>;

/// What the watch remembers between looks.
#[derive(Debug, Default)]
pub struct Digest {
    last: Option<Fingerprint>,
}

impl Digest {
    /// The alert for `report`, or `None` when nothing needs attention or the same devices
    /// already had their alert. Coming back to all-clear re-arms the next problem.
    pub fn next(&mut self, report: &HealthReport) -> Option<Value> {
        let fingerprint = report.fingerprint();
        if self.last.as_ref() == Some(&fingerprint) {
            return None;
        }
        let quiet = fingerprint.is_empty();
        self.last = Some(fingerprint);
        if quiet {
            return None;
        }
        let (title, body) = report.summary(MAX_LINES);
        Some(json!({
            "v": 1,
            "id": ALERT_ID,
            "channel": "system",
            "severity": "warning",
            "title": title,
            "body": body,
            "silent": false,
            "ttl": 7 * 86_400,
        }))
    }
}

impl Hub {
    /// The digest of the devices now, against `limits`.
    pub fn device_health(&self, limits: HealthThresholds) -> HealthReport {
        self.device_health_at(clock::now(), limits)
    }

    /// [`Hub::device_health`] at a given time.
    pub fn device_health_at(&self, now: u64, limits: HealthThresholds) -> HealthReport {
        device_health(&device_views(&self.read()), now, limits)
    }

    /// One look of the watch: pushes the digest when it changed and the switch is on.
    pub fn check_device_health(&self, digest: &mut Digest, now: u64) {
        if !self.system_notify() {
            return;
        }
        let report = self.device_health_at(now, HealthThresholds::default());
        if let Some(alert) = digest.next(&report)
            && let Err(rejected) = self.notify("system", &alert)
        {
            tracing::warn!(?rejected, "the device health alert was rejected");
        }
    }

    /// Starts the task that looks at the devices every hour.
    pub fn start_health_watch(self: &Arc<Self>) -> tokio::task::JoinHandle<()> {
        let hub = Arc::clone(self);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval_at(Instant::now() + FIRST_LOOK, WATCH_EVERY);
            interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
            let mut digest = Digest::default();
            loop {
                interval.tick().await;
                hub.check_device_health(&mut digest, clock::now());
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nidoo_api::DeviceHealth;

    fn report(entries: &[(&str, DeviceProblem)]) -> HealthReport {
        HealthReport {
            thresholds: HealthThresholds::default(),
            checked: 10,
            devices: entries
                .iter()
                .map(|(name, problem)| DeviceHealth {
                    id: (*name).to_owned(),
                    friendly_name: (*name).to_owned(),
                    last_seen: None,
                    problems: vec![problem.clone()],
                })
                .collect(),
        }
    }

    #[test]
    fn all_clear_sends_nothing() {
        assert!(Digest::default().next(&report(&[])).is_none());
    }

    #[test]
    fn a_problem_sends_one_replaceable_system_alert() {
        let alert = Digest::default()
            .next(&report(&[(
                "door",
                DeviceProblem::LowBattery { percent: 9 },
            )]))
            .expect("alert");
        assert_eq!(alert["id"], "device-health");
        assert_eq!(alert["channel"], "system");
        assert_eq!(alert["title"], "1 device needs attention");
        assert_eq!(alert["body"], "door: battery 9%");
    }

    #[test]
    fn the_same_devices_do_not_alert_twice_even_as_the_battery_drops() {
        let mut digest = Digest::default();
        assert!(
            digest
                .next(&report(&[(
                    "door",
                    DeviceProblem::LowBattery { percent: 9 }
                )]))
                .is_some()
        );
        assert!(
            digest
                .next(&report(&[(
                    "door",
                    DeviceProblem::LowBattery { percent: 8 }
                )]))
                .is_none()
        );
    }

    #[test]
    fn a_new_device_alerts_again() {
        let mut digest = Digest::default();
        digest.next(&report(&[("door", DeviceProblem::Offline)]));
        assert!(
            digest
                .next(&report(&[
                    ("door", DeviceProblem::Offline),
                    ("lamp", DeviceProblem::WeakLink { quality: 3 })
                ]))
                .is_some()
        );
    }

    #[test]
    fn recovering_then_failing_again_alerts_again() {
        let mut digest = Digest::default();
        let bad = report(&[("door", DeviceProblem::Offline)]);
        assert!(digest.next(&bad).is_some());
        assert!(digest.next(&report(&[])).is_none());
        assert!(digest.next(&bad).is_some());
    }
}
