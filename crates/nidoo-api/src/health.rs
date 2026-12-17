//! The device health digest: which devices need a look (low battery, silent for days, weak
//! link, offline). Pure: the caller hands in the devices and the clock.

use nidoo_core::model::Availability;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::DeviceView;

const DAY_SECS: u64 = 86_400;

/// The limits a device is judged against.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HealthThresholds {
    /// A battery at or under this percentage is low.
    pub battery_pct: u8,
    /// A device whose last message is at least this many days old is silent.
    pub silent_days: u32,
    /// A link quality (0..=255) under this is weak.
    pub weak_link: u32,
}

impl Default for HealthThresholds {
    fn default() -> Self {
        Self {
            battery_pct: 20,
            silent_days: 3,
            weak_link: 30,
        }
    }
}

/// Limits a caller may override; an absent one keeps its default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
pub struct HealthQuery {
    /// A battery at or under this percentage is low (20 by default).
    pub battery_pct: Option<u8>,
    /// A device with no message for this many days is silent (3 by default).
    pub silent_days: Option<u32>,
    /// A link quality (0 to 255) under this is weak (30 by default).
    pub weak_link: Option<u32>,
}

impl HealthQuery {
    pub fn thresholds(self) -> HealthThresholds {
        let d = HealthThresholds::default();
        HealthThresholds {
            battery_pct: self.battery_pct.unwrap_or(d.battery_pct),
            silent_days: self.silent_days.unwrap_or(d.silent_days),
            weak_link: self.weak_link.unwrap_or(d.weak_link),
        }
    }
}

/// One thing wrong with a device.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeviceProblem {
    /// The battery is at `percent`.
    LowBattery { percent: u8 },
    /// No message for `days` whole days.
    Silent { days: u64 },
    /// The link quality is `quality`.
    WeakLink { quality: u32 },
    /// Zigbee2MQTT reports the device offline.
    Offline,
}

/// A device with its problems; devices without any are not listed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceHealth {
    pub id: String,
    pub friendly_name: String,
    /// Unix seconds of the last message, when known.
    pub last_seen: Option<u64>,
    pub problems: Vec<DeviceProblem>,
}

/// The digest: the devices with a problem, worst first (most problems, then name).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HealthReport {
    pub thresholds: HealthThresholds,
    /// How many devices were looked at.
    pub checked: usize,
    pub devices: Vec<DeviceHealth>,
}

/// Judges `devices` at `now` (Unix seconds) against `limits`.
pub fn device_health(devices: &[DeviceView], now: u64, limits: HealthThresholds) -> HealthReport {
    let mut flagged: Vec<DeviceHealth> = devices
        .iter()
        .filter_map(|device| {
            let mut problems = Vec::new();
            if device.availability == Availability::Offline {
                problems.push(DeviceProblem::Offline);
            }
            if let Some(percent) = device.battery
                && percent <= limits.battery_pct
            {
                problems.push(DeviceProblem::LowBattery { percent });
            }
            if let Some(seen) = device.last_seen {
                let days = now.saturating_sub(seen) / DAY_SECS;
                if days >= u64::from(limits.silent_days) {
                    problems.push(DeviceProblem::Silent { days });
                }
            }
            if let Some(quality) = device.linkquality
                && quality < limits.weak_link
            {
                problems.push(DeviceProblem::WeakLink { quality });
            }
            (!problems.is_empty()).then(|| DeviceHealth {
                id: device.id.clone(),
                friendly_name: device.friendly_name.clone(),
                last_seen: device.last_seen,
                problems,
            })
        })
        .collect();
    flagged.sort_by(|a, b| {
        b.problems
            .len()
            .cmp(&a.problems.len())
            .then_with(|| a.friendly_name.cmp(&b.friendly_name))
    });
    HealthReport {
        thresholds: limits,
        checked: devices.len(),
        devices: flagged,
    }
}

impl HealthReport {
    /// The ids of the flagged devices with their problems, for telling when the digest changed.
    pub fn fingerprint(&self) -> Vec<(String, Vec<DeviceProblem>)> {
        let mut out: Vec<_> = self
            .devices
            .iter()
            .map(|d| {
                (
                    d.id.clone(),
                    d.problems.iter().map(DeviceProblem::kind_only).collect(),
                )
            })
            .collect();
        out.sort();
        out
    }

    /// The push text: a title and one line per device (at most `max_lines`).
    pub fn summary(&self, max_lines: usize) -> (String, String) {
        let n = self.devices.len();
        let title = if n == 1 {
            "1 device needs attention".to_owned()
        } else {
            format!("{n} devices need attention")
        };
        let mut lines: Vec<String> = self
            .devices
            .iter()
            .take(max_lines)
            .map(|d| {
                let what: Vec<String> = d.problems.iter().map(describe).collect();
                format!("{}: {}", d.friendly_name, what.join(", "))
            })
            .collect();
        if n > max_lines {
            lines.push(format!("and {} more", n - max_lines));
        }
        (title, lines.join("\n"))
    }
}

impl DeviceProblem {
    /// The problem without its number, so a battery sliding from 19 to 18 % is not a change.
    pub fn kind_only(&self) -> Self {
        match self {
            Self::LowBattery { .. } => Self::LowBattery { percent: 0 },
            Self::Silent { .. } => Self::Silent { days: 0 },
            Self::WeakLink { .. } => Self::WeakLink { quality: 0 },
            Self::Offline => Self::Offline,
        }
    }
}

fn describe(problem: &DeviceProblem) -> String {
    match problem {
        DeviceProblem::LowBattery { percent } => format!("battery {percent}%"),
        DeviceProblem::Silent { days } => format!("silent for {days} days"),
        DeviceProblem::WeakLink { quality } => format!("weak link ({quality})"),
        DeviceProblem::Offline => "offline".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn report(devices: &[DeviceView]) -> HealthReport {
        device_health(devices, NOW, HealthThresholds::default())
    }

    #[test]
    fn a_healthy_device_is_not_listed() {
        let mut d = device("ok");
        d.battery = Some(80);
        d.linkquality = Some(120);
        let r = report(&[d]);
        assert_eq!(r.checked, 1);
        assert!(r.devices.is_empty());
    }

    #[test]
    fn battery_at_the_limit_is_low_above_is_not() {
        let mut at = device("at");
        at.battery = Some(20);
        let mut above = device("above");
        above.battery = Some(21);
        let r = report(&[at, above]);
        assert_eq!(r.devices.len(), 1);
        assert_eq!(
            r.devices[0].problems,
            [DeviceProblem::LowBattery { percent: 20 }]
        );
    }

    #[test]
    fn silent_counts_whole_days_from_the_last_message() {
        let mut two = device("two");
        two.last_seen = Some(NOW - 2 * DAY_SECS - 3_600);
        let mut three = device("three");
        three.last_seen = Some(NOW - 3 * DAY_SECS);
        let r = report(&[two, three]);
        assert_eq!(r.devices.len(), 1);
        assert_eq!(r.devices[0].id, "three");
        assert_eq!(r.devices[0].problems, [DeviceProblem::Silent { days: 3 }]);
    }

    #[test]
    fn a_device_never_heard_is_not_called_silent() {
        let mut d = device("new");
        d.last_seen = None;
        assert!(report(&[d]).devices.is_empty());
    }

    #[test]
    fn weak_link_is_strictly_under_the_limit() {
        let mut weak = device("weak");
        weak.linkquality = Some(29);
        let mut edge = device("edge");
        edge.linkquality = Some(30);
        let r = report(&[weak, edge]);
        assert_eq!(r.devices.len(), 1);
        assert_eq!(
            r.devices[0].problems,
            [DeviceProblem::WeakLink { quality: 29 }]
        );
    }

    #[test]
    fn offline_is_flagged_unknown_is_not() {
        let mut off = device("off");
        off.availability = Availability::Offline;
        let mut unknown = device("unknown");
        unknown.availability = Availability::Unknown;
        let r = report(&[off, unknown]);
        assert_eq!(r.devices.len(), 1);
        assert_eq!(r.devices[0].problems, [DeviceProblem::Offline]);
    }

    #[test]
    fn the_worst_device_comes_first_then_by_name() {
        let mut a = device("a");
        a.battery = Some(5);
        let mut b = device("b");
        b.battery = Some(5);
        b.linkquality = Some(1);
        let mut c = device("0c");
        c.battery = Some(5);
        let names: Vec<_> = report(&[a, b, c])
            .devices
            .into_iter()
            .map(|d| d.id)
            .collect();
        assert_eq!(names, ["b", "0c", "a"]);
    }

    #[test]
    fn custom_limits_apply() {
        let mut d = device("d");
        d.battery = Some(40);
        let limits = HealthThresholds {
            battery_pct: 50,
            ..HealthThresholds::default()
        };
        assert_eq!(device_health(&[d], NOW, limits).devices.len(), 1);
    }

    #[test]
    fn a_query_overrides_only_what_it_names() {
        let q = HealthQuery {
            silent_days: Some(7),
            ..HealthQuery::default()
        };
        assert_eq!(
            q.thresholds(),
            HealthThresholds {
                silent_days: 7,
                ..HealthThresholds::default()
            }
        );
    }

    #[test]
    fn the_fingerprint_ignores_the_numbers() {
        let mut d = device("d");
        d.battery = Some(19);
        let first = report(&[d.clone()]).fingerprint();
        d.battery = Some(18);
        assert_eq!(first, report(&[d]).fingerprint());
    }

    #[test]
    fn the_summary_caps_its_lines() {
        let devices: Vec<_> = (0..3)
            .map(|i| {
                let mut d = device(&format!("d{i}"));
                d.battery = Some(5);
                d
            })
            .collect();
        let (title, body) = report(&devices).summary(2);
        assert_eq!(title, "3 devices need attention");
        assert_eq!(body, "d0: battery 5%\nd1: battery 5%\nand 1 more");
    }
}
