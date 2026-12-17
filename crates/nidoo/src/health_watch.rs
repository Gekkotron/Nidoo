//! The device health digest as a push: when a device or a problem joins the set of devices that
//! need attention, one replaceable "system" alert lists them. A recovery updates the set without
//! a push. It follows the "notify me" system switch and uses the default [`HealthThresholds`];
//! the report route and the MCP tool take their own.

use std::collections::BTreeSet;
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

/// Once flagged, a weak link stays flagged until its quality is this much over the limit:
/// Zigbee link quality wanders by several points from one message to the next.
const WEAK_LINK_MARGIN: u32 = 10;

/// Once flagged, a low battery stays flagged until it is this many points over the limit.
const BATTERY_MARGIN: u8 = 5;

/// A device id with one problem, without its number ([`DeviceProblem::kind_only`]).
type Flag = (String, DeviceProblem);

/// The limits a device already flagged must clear to stop being flagged.
pub fn release_limits(limits: HealthThresholds) -> HealthThresholds {
    HealthThresholds {
        battery_pct: limits.battery_pct.saturating_add(BATTERY_MARGIN),
        weak_link: limits.weak_link.saturating_add(WEAK_LINK_MARGIN),
        ..limits
    }
}

fn flags(report: &HealthReport) -> BTreeSet<Flag> {
    report
        .devices
        .iter()
        .flat_map(|d| d.problems.iter().map(|p| (d.id.clone(), p.kind_only())))
        .collect()
}

/// What the watch remembers between looks.
#[derive(Debug, Default)]
pub struct Digest {
    flagged: BTreeSet<Flag>,
}

impl Digest {
    /// The alert for this look, or `None` when nothing was added since the last look.
    ///
    /// `strict` is judged at the limits and `release` at [`release_limits`] (a superset of
    /// `strict`). A problem not flagged before needs `strict`; one already flagged stays while
    /// `release` still has it, so a value wandering around a limit does not flap. Only a device
    /// or a problem joining the set alerts: a recovery updates the set silently, and a problem
    /// that cleared and comes back later alerts again.
    pub fn next(&mut self, strict: &HealthReport, release: &HealthReport) -> Option<Value> {
        let new = flags(strict);
        let mut report = release.clone();
        for device in &mut report.devices {
            device.problems.retain(|p| {
                let flag = (device.id.clone(), p.kind_only());
                new.contains(&flag) || self.flagged.contains(&flag)
            });
        }
        report.devices.retain(|d| !d.problems.is_empty());
        let now = flags(&report);
        let added = now.difference(&self.flagged).next().is_some();
        self.flagged = now;
        if !added {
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

    /// One look of the watch: pushes the digest when a device or problem was added and the
    /// switch is on.
    pub fn check_device_health(&self, digest: &mut Digest, now: u64) {
        if !self.system_notify() {
            return;
        }
        let devices = device_views(&self.read());
        let limits = HealthThresholds::default();
        let strict = device_health(&devices, now, limits);
        let release = device_health(&devices, now, release_limits(limits));
        if let Some(alert) = digest.next(&strict, &release)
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
    use nidoo_api::DeviceView;
    use nidoo_core::model::Availability;

    const NOW: u64 = 10_000_000;

    fn device(name: &str) -> DeviceView {
        DeviceView {
            id: name.to_owned(),
            ieee: String::new(),
            friendly_name: name.to_owned(),
            model: None,
            vendor: None,
            description: None,
            supported: true,
            interview_state: "SUCCESSFUL".to_owned(),
            power_source: None,
            entity_ids: Vec::new(),
            availability: Availability::Online,
            battery: None,
            linkquality: None,
            last_seen: Some(NOW - 60),
            update: None,
        }
    }

    fn offline(name: &str) -> DeviceView {
        let mut d = device(name);
        d.availability = Availability::Offline;
        d
    }

    fn battery(name: &str, percent: u8) -> DeviceView {
        let mut d = device(name);
        d.battery = Some(percent);
        d
    }

    fn link(name: &str, quality: u32) -> DeviceView {
        let mut d = device(name);
        d.linkquality = Some(quality);
        d
    }

    /// One look of the watch over `devices`, as `check_device_health` does it.
    fn look(digest: &mut Digest, devices: &[DeviceView]) -> Option<Value> {
        let limits = HealthThresholds::default();
        let strict = device_health(devices, NOW, limits);
        let release = device_health(devices, NOW, release_limits(limits));
        digest.next(&strict, &release)
    }

    #[test]
    fn all_clear_sends_nothing() {
        assert!(look(&mut Digest::default(), &[device("ok")]).is_none());
    }

    #[test]
    fn a_problem_sends_one_replaceable_system_alert() {
        let alert = look(&mut Digest::default(), &[battery("door", 9)]).expect("alert");
        assert_eq!(alert["id"], "device-health");
        assert_eq!(alert["channel"], "system");
        assert_eq!(alert["title"], "1 device needs attention");
        assert_eq!(alert["body"], "door: battery 9%");
    }

    #[test]
    fn the_same_devices_do_not_alert_twice_even_as_the_battery_drops() {
        let mut digest = Digest::default();
        assert!(look(&mut digest, &[battery("door", 9)]).is_some());
        assert!(look(&mut digest, &[battery("door", 8)]).is_none());
    }

    #[test]
    fn a_new_device_alerts_again() {
        let mut digest = Digest::default();
        look(&mut digest, &[offline("door")]);
        assert!(look(&mut digest, &[offline("door"), link("lamp", 3)]).is_some());
    }

    #[test]
    fn a_new_problem_on_a_flagged_device_alerts_again() {
        let mut digest = Digest::default();
        look(&mut digest, &[battery("door", 9)]);
        let mut both = battery("door", 9);
        both.availability = Availability::Offline;
        assert!(look(&mut digest, &[both]).is_some());
    }

    #[test]
    fn a_recovery_is_silent() {
        let mut digest = Digest::default();
        look(&mut digest, &[offline("door"), link("lamp", 3)]);
        assert!(look(&mut digest, &[offline("door"), link("lamp", 120)]).is_none());
        assert!(look(&mut digest, &[device("door"), link("lamp", 120)]).is_none());
    }

    #[test]
    fn recovering_then_failing_again_alerts_again() {
        let mut digest = Digest::default();
        assert!(look(&mut digest, &[offline("door")]).is_some());
        assert!(look(&mut digest, &[device("door")]).is_none());
        assert!(look(&mut digest, &[offline("door")]).is_some());
    }

    #[test]
    fn a_link_wandering_around_the_limit_alerts_once() {
        let mut digest = Digest::default();
        assert!(look(&mut digest, &[link("lamp", 26)]).is_some());
        for quality in [34, 27, 38, 29, 33] {
            assert!(
                look(&mut digest, &[link("lamp", quality)]).is_none(),
                "{quality}"
            );
        }
        // Clear of the release limit, the flag drops; a later fall alerts again.
        assert!(look(&mut digest, &[link("lamp", 40)]).is_none());
        assert!(look(&mut digest, &[link("lamp", 34)]).is_none());
        assert!(look(&mut digest, &[link("lamp", 28)]).is_some());
    }

    #[test]
    fn a_battery_wandering_around_the_limit_alerts_once() {
        let mut digest = Digest::default();
        assert!(look(&mut digest, &[battery("door", 20)]).is_some());
        for percent in [22, 19, 25] {
            assert!(
                look(&mut digest, &[battery("door", percent)]).is_none(),
                "{percent}"
            );
        }
        assert!(look(&mut digest, &[battery("door", 26)]).is_none());
        assert!(look(&mut digest, &[battery("door", 20)]).is_some());
    }

    #[test]
    fn a_device_held_by_the_margin_stays_in_the_next_alert() {
        let mut digest = Digest::default();
        look(&mut digest, &[link("lamp", 26)]);
        let alert = look(&mut digest, &[link("lamp", 34), offline("door")]).expect("alert");
        assert_eq!(alert["title"], "2 devices need attention");
        assert_eq!(alert["body"], "door: offline\nlamp: weak link (34)");
    }

    #[test]
    fn a_device_near_the_limit_never_flagged_is_not_listed() {
        let mut digest = Digest::default();
        let alert = look(&mut digest, &[link("lamp", 34), offline("door")]).expect("alert");
        assert_eq!(alert["body"], "door: offline");
    }
}
