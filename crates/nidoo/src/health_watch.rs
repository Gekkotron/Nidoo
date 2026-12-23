//! The device health digest as a push: when a device or a problem joins the set of devices that
//! need attention, one replaceable "system" alert lists them. A partial recovery updates the set
//! without a push; the last one cancels the alert. It follows the "notify me" system switch and
//! uses the default [`HealthThresholds`]; the report route and the MCP tool take their own.
//!
//! Apart from the push, and whatever the switch says, each look tells the flow engine which
//! devices entered the digest, and why, for `trigger.device_health`.
//!
//! What the watch remembers is kept in `device-health.json` in the data folder, so a restart
//! neither pushes the same set again nor makes a device look silent for longer than it is.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use nidoo_api::{
    ConnectionStatus, DeviceProblem, DeviceView, HealthReport, HealthThresholds, device_health,
    device_views,
};
use nidoo_core::flow::HealthReason;
use nidoo_core::model::Availability;
use nidoo_push::normalize::LOC_MAX_VALUE;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tokio::time::{Instant, MissedTickBehavior};

use crate::clock;
use crate::hub::Hub;
use crate::setup::fs::write_private_atomic;

/// How often the watch looks at the devices.
const WATCH_EVERY: Duration = Duration::from_secs(60 * 60);

/// The first look waits this long after boot, so devices have time to report.
const FIRST_LOOK: Duration = Duration::from_secs(10 * 60);

/// Device lines in the alert body.
const MAX_LINES: usize = 8;

/// One id, so the newest digest replaces the one before it.
const ALERT_ID: &str = "device-health";

/// The phone's localisation key for the alert.
const LOC_KEY: &str = "devices.need_attention";

/// The file in the data folder that keeps the [`Digest`] across restarts.
const DIGEST_FILE: &str = "device-health.json";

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

/// A device that entered the digest for a reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HealthEntry {
    pub device_id: String,
    pub name: String,
    pub reason: HealthReason,
}

fn reason_of(problem: &DeviceProblem) -> HealthReason {
    match problem {
        DeviceProblem::LowBattery { .. } => HealthReason::LowBattery,
        DeviceProblem::Silent { .. } => HealthReason::Silent,
        DeviceProblem::WeakLink { .. } => HealthReason::WeakLink,
        DeviceProblem::Offline => HealthReason::Offline,
    }
}

/// Whether `device` has no reading that could show `problem` is over.
fn unknown(device: &DeviceView, problem: &DeviceProblem) -> bool {
    match problem {
        DeviceProblem::LowBattery { .. } => device.battery.is_none(),
        DeviceProblem::Silent { .. } => device.last_seen.is_none(),
        DeviceProblem::WeakLink { .. } => device.linkquality.is_none(),
        DeviceProblem::Offline => device.availability == Availability::Unknown,
    }
}

/// What the watch remembers between looks, and across restarts.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Digest {
    #[serde(default)]
    flagged: BTreeSet<Flag>,
    /// The latest time each device was seen at a look. After a restart the registry holds, for
    /// a device that has not reported yet, the recorded time of its last value change, which
    /// can be days older than its last message.
    #[serde(default)]
    seen: BTreeMap<String, u64>,
    /// What the flow triggers were last told is in the digest, apart from `flagged`, which
    /// only follows the looks taken with the push switched on. `None` before the first look.
    #[serde(default)]
    entered: Option<BTreeSet<Flag>>,
}

impl Digest {
    /// The digest kept in `dir`; empty when there is none or it cannot be read.
    pub fn load(dir: &Path) -> Self {
        std::fs::read(dir.join(DIGEST_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Keeps the digest in `dir`.
    pub fn save(&self, dir: &Path) -> io::Result<()> {
        let bytes = serde_json::to_vec(self).map_err(io::Error::other)?;
        write_private_atomic(&dir.join(DIGEST_FILE), &bytes)
    }

    /// Gives each device the later of its `last_seen` and the time remembered for it, and
    /// remembers that time. Devices no longer listed are forgotten.
    pub fn remember_seen(&mut self, devices: &mut [DeviceView]) {
        let mut seen = BTreeMap::new();
        for device in devices {
            device.last_seen = device.last_seen.max(self.seen.get(&device.id).copied());
            if let Some(at) = device.last_seen {
                seen.insert(device.id.clone(), at);
            }
        }
        self.seen = seen;
    }

    /// What entered the digest since the last call, with the default limits and the release
    /// margins of the push. The first call ever only records: what was already wrong has not
    /// just entered. A device with no reading to show a problem is over keeps it.
    pub fn entries(&mut self, devices: &[DeviceView], now: u64) -> Vec<HealthEntry> {
        let limits = HealthThresholds::default();
        let strict = flags(&device_health(devices, now, limits));
        let release = flags(&device_health(devices, now, release_limits(limits)));
        let Some(before) = self.entered.take() else {
            self.entered = Some(strict);
            return Vec::new();
        };
        let mut held: BTreeSet<Flag> = before
            .iter()
            .filter(|(id, problem)| {
                devices.iter().find(|d| d.id == *id).is_some_and(|d| {
                    release.contains(&(id.clone(), problem.clone())) || unknown(d, problem)
                })
            })
            .cloned()
            .collect();
        let mut entries = Vec::new();
        for (id, problem) in strict {
            if held.insert((id.clone(), problem.clone()))
                && let Some(device) = devices.iter().find(|d| d.id == id)
            {
                entries.push(HealthEntry {
                    device_id: id,
                    name: device.friendly_name.clone(),
                    reason: reason_of(&problem),
                });
            }
        }
        self.entered = Some(held);
        entries
    }

    /// One look of the watch at `devices` (the registry's list) at `now`, with the default
    /// limits: the push it needs, if any.
    ///
    /// `None`, the list not received yet, is skipped: the registry has no devices at boot until
    /// Zigbee2MQTT's retained `bridge/devices` arrives, and a look then would cancel an alert
    /// that still holds and forget every remembered time. An empty list received is all clear.
    pub fn look(&mut self, devices: Option<Vec<DeviceView>>, now: u64) -> Option<Value> {
        let mut devices = devices?;
        self.remember_seen(&mut devices);
        let limits = HealthThresholds::default();
        let strict = device_health(&devices, now, limits);
        let release = device_health(&devices, now, release_limits(limits));
        self.next(&strict, &release)
    }

    /// The push for this look: the alert when something was added since the last look, a
    /// cancel when the last flagged device recovered, else `None`.
    ///
    /// `strict` is judged at the limits and `release` at [`release_limits`] (a superset of
    /// `strict`). A problem not flagged before needs `strict`; one already flagged stays while
    /// `release` still has it, so a value wandering around a limit does not flap. Only a device
    /// or a problem joining the set alerts: a partial recovery updates the set silently, and a
    /// problem that cleared and comes back later alerts again.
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
        let cleared = now.is_empty() && !self.flagged.is_empty();
        self.flagged = now;
        if cleared {
            return Some(json!({"v": 1, "id": ALERT_ID, "channel": "system", "cancel": true}));
        }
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
            "loc": {"key": LOC_KEY, "args": loc_args(&report)},
        }))
    }
}

/// The arguments of [`LOC_KEY`], all strings: `n` devices, the `names` of the first ones (as
/// many of the listed ones as fit a localisation argument), `more` left out, and how many
/// devices have each problem.
fn loc_args(report: &HealthReport) -> Value {
    let n = report.devices.len();
    let mut names = String::new();
    let mut listed = 0;
    for device in report.devices.iter().take(MAX_LINES) {
        let longer = if names.is_empty() {
            device.friendly_name.clone()
        } else {
            format!("{names}, {}", device.friendly_name)
        };
        if longer.chars().count() > LOC_MAX_VALUE {
            break;
        }
        names = longer;
        listed += 1;
    }
    let with = |kind: DeviceProblem| {
        report
            .devices
            .iter()
            .filter(|d| d.problems.iter().any(|p| p.kind_only() == kind))
            .count()
            .to_string()
    };
    json!({
        "n": n.to_string(),
        "names": names,
        "more": (n - listed).to_string(),
        "low_battery": with(DeviceProblem::LowBattery { percent: 0 }),
        "silent": with(DeviceProblem::Silent { days: 0 }),
        "weak_link": with(DeviceProblem::WeakLink { quality: 0 }),
        "offline": with(DeviceProblem::Offline),
    })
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

    /// The devices entering the health digest, as each look finds them.
    pub fn subscribe_health_entries(&self) -> broadcast::Receiver<HealthEntry> {
        self.health_entries.subscribe()
    }

    /// One look of the watch: tells the flows what entered the digest, and, when the switch
    /// is on, pushes the digest when a device or problem was added, or the cancel when every
    /// device recovered.
    pub fn check_device_health(&self, digest: &mut Digest, now: u64) {
        let devices = {
            let reg = self.read();
            reg.devices_received().then(|| device_views(&reg))
        };
        let Some(mut devices) = devices else {
            return;
        };
        digest.remember_seen(&mut devices);
        // With the broker link down a run's commands could not go out: the entries wait.
        if *self.connection().borrow() == ConnectionStatus::Online {
            for entry in digest.entries(&devices, now) {
                // No receiver only means no flow engine.
                let _ = self.health_entries.send(entry);
            }
        }
        if self.system_notify()
            && let Some(alert) = digest.look(Some(devices), now)
            && let Err(rejected) = self.notify("system", &alert)
        {
            tracing::warn!(?rejected, "the device health alert was rejected");
        }
    }

    /// Starts the task that looks at the devices every hour. Without a data folder the digest
    /// lives in memory only.
    pub fn start_health_watch(self: &Arc<Self>) -> tokio::task::JoinHandle<()> {
        let hub = Arc::clone(self);
        let dir = self.setup.get().map(|ctx| ctx.data_dir.clone());
        tokio::spawn(async move {
            let mut interval = tokio::time::interval_at(Instant::now() + FIRST_LOOK, WATCH_EVERY);
            interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
            let mut digest = dir.as_deref().map(Digest::load).unwrap_or_default();
            loop {
                interval.tick().await;
                hub.check_device_health(&mut digest, clock::now());
                if let Some(dir) = &dir
                    && let Err(error) = digest.save(dir)
                {
                    tracing::warn!(%error, "the device health digest was not saved");
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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

    fn is_cancel(push: Option<Value>) -> bool {
        push.is_some_and(|p| p["id"] == "device-health" && p["cancel"] == true)
    }

    #[test]
    fn a_partial_recovery_is_silent() {
        let mut digest = Digest::default();
        look(&mut digest, &[offline("door"), link("lamp", 3)]);
        assert!(look(&mut digest, &[offline("door"), link("lamp", 120)]).is_none());
    }

    #[test]
    fn the_last_recovery_cancels_the_alert() {
        let mut digest = Digest::default();
        look(&mut digest, &[offline("door"), link("lamp", 3)]);
        look(&mut digest, &[offline("door"), link("lamp", 120)]);
        let cancel = look(&mut digest, &[device("door"), link("lamp", 120)]).expect("cancel");
        assert_eq!(cancel["channel"], "system");
        assert!(is_cancel(Some(cancel)));
        // Once cancelled, all clear stays quiet.
        assert!(look(&mut digest, &[device("door")]).is_none());
    }

    #[test]
    fn recovering_then_failing_again_alerts_again() {
        let mut digest = Digest::default();
        assert!(look(&mut digest, &[offline("door")]).is_some());
        assert!(is_cancel(look(&mut digest, &[device("door")])));
        let again = look(&mut digest, &[offline("door")]).expect("alert");
        assert_eq!(again["title"], "1 device needs attention");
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
        assert!(is_cancel(look(&mut digest, &[link("lamp", 40)])));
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
        assert!(is_cancel(look(&mut digest, &[battery("door", 26)])));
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

    #[test]
    fn the_alert_carries_a_loc_key_and_its_arguments() {
        let mut both = battery("door", 9);
        both.availability = Availability::Offline;
        let alert = look(
            &mut Digest::default(),
            &[both, link("lamp", 3), battery("plug", 15)],
        )
        .expect("alert");
        assert_eq!(alert["loc"]["key"], "devices.need_attention");
        assert_eq!(
            alert["loc"]["args"],
            json!({
                "n": "3",
                "names": "door, lamp, plug",
                "more": "0",
                "low_battery": "2",
                "silent": "0",
                "weak_link": "1",
                "offline": "1",
            })
        );
    }

    #[test]
    fn the_loc_names_fit_the_argument_limit() {
        let devices: Vec<DeviceView> = (0..12)
            .map(|i| offline(&format!("{i:02} {}", "x".repeat(40))))
            .collect();
        let alert = look(&mut Digest::default(), &devices).expect("alert");
        let args = &alert["loc"]["args"];
        let names = args["names"].as_str().unwrap();
        assert!(names.chars().count() <= nidoo_push::normalize::LOC_MAX_VALUE);
        let listed = names.split(", ").count();
        assert_eq!(listed, 4, "{names}");
        assert_eq!(args["more"], (12 - listed).to_string());
        assert_eq!(args["n"], "12");
    }

    #[test]
    fn a_saved_digest_does_not_alert_again_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut digest = Digest::default();
        assert!(look(&mut digest, &[battery("door", 9), link("lamp", 34)]).is_some());
        digest.save(dir.path()).unwrap();
        let mut reloaded = Digest::load(dir.path());
        assert!(look(&mut reloaded, &[battery("door", 8)]).is_none());
        assert!(is_cancel(look(&mut reloaded, &[device("door")])));
    }

    #[test]
    fn a_missing_or_broken_file_loads_an_empty_digest() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Digest::load(dir.path()).flagged.is_empty());
        std::fs::write(dir.path().join("device-health.json"), b"{not json").unwrap();
        assert!(Digest::load(dir.path()).flagged.is_empty());
    }

    fn seen_at(name: &str, at: Option<u64>) -> DeviceView {
        let mut d = device(name);
        d.last_seen = at;
        d
    }

    /// A look as `check_device_health` takes it, the remembered times included.
    fn look_seen(digest: &mut Digest, mut devices: Vec<DeviceView>) -> Option<Value> {
        digest.remember_seen(&mut devices);
        look(digest, &devices)
    }

    #[test]
    fn a_restart_does_not_age_a_device_seen_before_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut digest = Digest::default();
        assert!(look_seen(&mut digest, vec![seen_at("door", Some(NOW - 600))]).is_none());
        digest.save(dir.path()).unwrap();
        // After the restart the registry holds the recorded time of the last value change,
        // five days old, until the door reports again.
        let mut reloaded = Digest::load(dir.path());
        let restored = seen_at("door", Some(NOW - 5 * 86_400));
        assert!(look_seen(&mut reloaded, vec![restored]).is_none());
    }

    #[test]
    fn a_device_dead_before_a_restart_is_still_flagged() {
        let dir = tempfile::tempdir().unwrap();
        let mut digest = Digest::default();
        digest.remember_seen(&mut [seen_at("door", Some(NOW - 4 * 86_400))]);
        digest.save(dir.path()).unwrap();
        let restored = seen_at("door", Some(NOW - 5 * 86_400));
        let alert = look_seen(&mut Digest::load(dir.path()), vec![restored]).expect("alert");
        assert_eq!(alert["body"], "door: silent for 4 days");
    }

    #[test]
    fn a_device_list_not_received_yet_is_skipped() {
        // At boot the registry has no devices until Zigbee2MQTT's retained bridge/devices
        // arrives; a look then must neither cancel the alert nor forget what it remembers.
        let mut digest = Digest::default();
        let door = seen_at("door", Some(NOW - 4 * 86_400));
        assert!(digest.look(Some(vec![door.clone()]), NOW).is_some());
        assert!(digest.look(None, NOW).is_none());
        assert_eq!(digest.flagged.len(), 1);
        assert_eq!(digest.seen.get("door"), Some(&(NOW - 4 * 86_400)));
        // When the devices come back, the same list is not pushed again.
        assert!(digest.look(Some(vec![door]), NOW).is_none());
    }

    #[test]
    fn an_empty_device_list_received_cancels_the_alert() {
        // Every device unpaired, or Zigbee2MQTT publishing an empty list: nothing needs
        // attention any more, and the removed devices are forgotten.
        let mut digest = Digest::default();
        let door = seen_at("door", Some(NOW - 4 * 86_400));
        assert!(digest.look(Some(vec![door]), NOW).is_some());
        assert!(is_cancel(digest.look(Some(Vec::new()), NOW)));
        assert!(digest.flagged.is_empty());
        assert!(digest.seen.is_empty());
        // Once cancelled, it stays quiet.
        assert!(digest.look(Some(Vec::new()), NOW).is_none());
    }

    #[tokio::test]
    async fn the_hub_looks_once_zigbee2mqtt_sent_its_list_even_an_empty_one() {
        let mut cfg = crate::config::Config::default();
        cfg.system.notify = true;
        let (tx, _rx) = tokio::sync::mpsc::channel(8);
        let hub = Hub::new(&cfg, tx);
        let mut digest = Digest::default();
        assert!(digest.look(Some(vec![offline("door")]), NOW).is_some());
        // The list has not arrived yet: the open alert holds.
        hub.check_device_health(&mut digest, NOW);
        assert_eq!(digest.flagged.len(), 1);
        // Zigbee2MQTT has no devices: nothing needs attention any more.
        hub.ingest(&format!("{}/bridge/devices", cfg.topics.z2m_base), b"[]");
        hub.check_device_health(&mut digest, NOW);
        assert!(digest.flagged.is_empty());
    }

    fn entered(digest: &mut Digest, devices: &[DeviceView]) -> Vec<(String, HealthReason)> {
        digest
            .entries(devices, NOW)
            .into_iter()
            .map(|e| (e.name, e.reason))
            .collect()
    }

    fn low(name: &str) -> (String, HealthReason) {
        (name.to_owned(), HealthReason::LowBattery)
    }

    #[test]
    fn a_device_enters_once_until_it_recovers() {
        let mut digest = Digest::default();
        assert_eq!(entered(&mut digest, &[battery("door", 90)]), []);
        assert_eq!(entered(&mut digest, &[battery("door", 9)]), [low("door")]);
        assert_eq!(entered(&mut digest, &[battery("door", 8)]), []);
        // Within the release margin it has not recovered.
        assert_eq!(entered(&mut digest, &[battery("door", 22)]), []);
        assert_eq!(entered(&mut digest, &[battery("door", 20)]), []);
        assert_eq!(entered(&mut digest, &[battery("door", 90)]), []);
        assert_eq!(entered(&mut digest, &[battery("door", 9)]), [low("door")]);
    }

    #[test]
    fn the_first_look_only_records_and_the_record_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut digest = Digest::default();
        assert_eq!(entered(&mut digest, &[battery("door", 9)]), []);
        digest.save(dir.path()).unwrap();
        let mut digest = Digest::load(dir.path());
        assert_eq!(
            entered(&mut digest, &[battery("door", 9), battery("lamp", 5)]),
            [low("lamp")]
        );
    }

    #[test]
    fn a_reading_not_known_yet_keeps_the_device_entered() {
        let mut digest = Digest::default();
        entered(&mut digest, &[device("door")]);
        assert_eq!(entered(&mut digest, &[battery("door", 9)]), [low("door")]);
        // After a restart a sleepy sensor has no battery value until it reports.
        assert_eq!(entered(&mut digest, &[device("door")]), []);
        assert_eq!(entered(&mut digest, &[battery("door", 9)]), []);
    }

    #[test]
    fn a_removed_device_is_forgotten() {
        let mut digest = Digest::default();
        entered(&mut digest, &[]);
        assert_eq!(entered(&mut digest, &[battery("door", 9)]), [low("door")]);
        assert_eq!(entered(&mut digest, &[]), []);
        assert_eq!(entered(&mut digest, &[battery("door", 9)]), [low("door")]);
    }

    #[test]
    fn the_remembered_times_forget_removed_devices() {
        let mut digest = Digest::default();
        let mut devices = vec![seen_at("door", Some(NOW - 60)), seen_at("lamp", None)];
        digest.remember_seen(&mut devices);
        assert_eq!(digest.seen.len(), 1);
        let mut devices = vec![seen_at("plug", Some(NOW))];
        digest.remember_seen(&mut devices);
        assert_eq!(digest.seen.keys().collect::<Vec<_>>(), ["plug"]);
    }
}
