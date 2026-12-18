//! System health: the hub's own figures, restart history and service states.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The system health page; times are Unix seconds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SystemView {
    /// When this hub process started.
    pub started_at: u64,
    /// Share of the last 30 days the hub was up, 0 to 100.
    pub uptime_pct: f64,
    /// Recent starts, with how long the hub was down before each.
    pub restarts: Vec<RestartView>,
    /// Processor load; absent when it cannot be measured.
    pub cpu: Option<CpuView>,
    /// Memory use; absent when it cannot be measured.
    pub ram: Option<MemView>,
    /// Disk use; absent when it cannot be measured.
    pub disk: Option<DiskView>,
    /// Machine temperature in degrees Celsius, when a sensor exists.
    pub temperature_c: Option<f64>,
    /// How many devices the hub knows.
    pub devices: u32,
    /// How many entities the hub knows.
    pub entities: u32,
    /// How many retained messages the broker holds, when known.
    pub retained: Option<u64>,
    /// Commands sent today.
    pub commands_today: u64,
    /// The services the hub depends on.
    pub services: Vec<ServiceView>,
    /// Whether a service outage sends a push.
    pub notify: bool,
    /// The hub's own counters since it started.
    #[serde(default)]
    pub internals: InternalsView,
}

/// What the hub counts about itself; times are Unix seconds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct InternalsView {
    /// States the history lost since the hub started; `None` when history is off.
    pub history_dropped: Option<u64>,
    /// When the history last lost a state.
    pub history_dropped_at: Option<u64>,
    /// Times the engine fell behind its event feed since the hub started.
    pub engine_lag_events: u64,
    /// When the engine last fell behind.
    pub engine_lag_at: Option<u64>,
    /// Flow runs that failed today.
    pub flow_failures_today: u64,
}

/// One start of the hub.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RestartView {
    /// When the hub started.
    pub started_at: u64,
    /// Seconds the hub was down before this start; unknown when absent.
    pub down_secs: Option<u64>,
    /// How the previous run ended.
    pub stop: StopKind,
    /// The core task that failed, when the run ended on a task failure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
}

/// How a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StopKind {
    /// No earlier run is known.
    First,
    /// The hub was stopped on purpose.
    Clean,
    /// The hub went down without saying so.
    Unexpected,
    /// A core task ended and the hub exited to be restarted.
    TaskFailed,
}

/// Processor load in percent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CpuView {
    /// The whole machine.
    pub server_pct: f64,
    /// The hub process.
    pub hub_pct: f64,
}

/// Memory use in bytes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MemView {
    pub used_bytes: u64,
    pub total_bytes: u64,
    /// The hub process.
    pub hub_bytes: u64,
}

/// Disk use in bytes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiskView {
    pub used_bytes: u64,
    pub total_bytes: u64,
    /// The database size, when known.
    pub db_bytes: Option<u64>,
}

/// A service's state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ServiceView {
    pub service: SystemService,
    pub state: ServiceState,
    /// When the state last changed.
    pub since: Option<u64>,
}

/// A service the hub depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SystemService {
    Broker,
    Zigbee2mqtt,
    Database,
}

/// Whether a service answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ServiceState {
    Up,
    Down,
    /// Not measurable right now.
    Unknown,
}

/// The body that switches outage pushes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotifyInput {
    pub notify: bool,
}

/// Whether a newer Nidoo release exists, as the hub last heard from GitHub.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseView {
    /// The version this hub runs, such as `0.1.25`.
    pub current: String,
    /// Whether the hub checks for new releases.
    pub enabled: bool,
    /// The newest release the hub has seen, without the `v`; absent before the first check.
    pub latest: Option<String>,
    /// Whether `latest` is newer than `current` (always false while the check is off).
    pub available: bool,
    /// The release's page, with its notes.
    pub url: Option<String>,
    /// When the last check succeeded or failed, Unix seconds.
    pub checked_at: Option<u64>,
    /// Why the last check failed; absent after a success.
    pub error: Option<String>,
}

/// The body that switches the update check.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReleaseCheckInput {
    pub enabled: bool,
}

/// The ids of the system sensors.
pub mod ids {
    pub const CPU: &str = "system_cpu";
    pub const CPU_HUB: &str = "system_cpu_hub";
    pub const RAM_USED: &str = "system_ram_used";
    pub const RAM_HUB: &str = "system_ram_hub";
    pub const DISK_USED: &str = "system_disk_used";
    pub const DB_SIZE: &str = "system_db_size";
    pub const TEMPERATURE: &str = "system_temperature";
    pub const DEVICES: &str = "system_devices";
    pub const ENTITIES: &str = "system_entities";
    pub const RETAINED: &str = "system_retained";
    pub const COMMANDS: &str = "system_commands";
    pub const STARTED: &str = "system_started";
    pub const BROKER: &str = "system_broker";
    pub const ZIGBEE2MQTT: &str = "system_zigbee2mqtt";
    pub const DATABASE: &str = "system_database";
    /// When the last successful backup ended.
    pub const LAST_BACKUP: &str = "system_last_backup";
    /// Every system entity id.
    pub const ALL: [&str; 16] = [
        CPU,
        CPU_HUB,
        RAM_USED,
        RAM_HUB,
        DISK_USED,
        DB_SIZE,
        TEMPERATURE,
        DEVICES,
        ENTITIES,
        RETAINED,
        COMMANDS,
        STARTED,
        BROKER,
        ZIGBEE2MQTT,
        DATABASE,
        LAST_BACKUP,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn system_view_wire_shape() {
        let view = SystemView {
            started_at: 1,
            uptime_pct: 99.5,
            restarts: vec![RestartView {
                started_at: 10,
                down_secs: None,
                stop: StopKind::Unexpected,
                task: None,
            }],
            cpu: None,
            ram: None,
            disk: None,
            temperature_c: None,
            devices: 3,
            entities: 9,
            retained: None,
            commands_today: 7,
            services: vec![ServiceView {
                service: SystemService::Zigbee2mqtt,
                state: ServiceState::Down,
                since: Some(5),
            }],
            notify: false,
            internals: InternalsView {
                flow_failures_today: 2,
                ..InternalsView::default()
            },
        };
        let value = serde_json::to_value(&view).unwrap();
        assert_eq!(value["startedAt"], 1);
        assert_eq!(value["uptimePct"], 99.5);
        assert_eq!(value["commandsToday"], 7);
        assert_eq!(value["internals"]["flowFailuresToday"], 2);
        assert!(value["internals"]["historyDropped"].is_null());
        assert!(value["restarts"][0]["downSecs"].is_null());
        assert_eq!(value["restarts"][0]["stop"], "unexpected");
        assert_eq!(value["services"][0]["service"], "zigbee2mqtt");
        assert_eq!(value["services"][0]["state"], "down");
        let back: SystemView = serde_json::from_value(value).unwrap();
        assert_eq!(back, view);
    }

    #[test]
    fn ids_all_are_distinct_and_prefixed() {
        let mut seen = std::collections::HashSet::new();
        for id in ids::ALL {
            assert!(id.starts_with("system_"), "{id}");
            assert!(seen.insert(id), "{id} repeated");
        }
        let bad = serde_json::from_value::<NotifyInput>(json!({"notify": true, "x": 1}));
        assert!(bad.is_err());
        let ok: NotifyInput = serde_json::from_value(json!({"notify": true})).unwrap();
        assert!(ok.notify);
    }

    #[test]
    fn release_check_input_rejects_unknown_fields() {
        let bad = serde_json::from_value::<ReleaseCheckInput>(json!({"enabled": true, "x": 1}));
        assert!(bad.is_err());
        let ok: ReleaseCheckInput = serde_json::from_value(json!({"enabled": false})).unwrap();
        assert!(!ok.enabled);
    }

    #[test]
    fn release_view_is_camel_case() {
        let view = ReleaseView {
            current: "0.1.25".into(),
            enabled: true,
            latest: Some("0.1.30".into()),
            available: true,
            url: Some("https://github.com/Gekkotron/Nidoo/releases/tag/v0.1.30".into()),
            checked_at: Some(1_700_000_000),
            error: None,
        };
        let value = serde_json::to_value(&view).unwrap();
        assert_eq!(value["checkedAt"], 1_700_000_000);
        assert_eq!(value["latest"], "0.1.30");
        let back: ReleaseView = serde_json::from_value(value).unwrap();
        assert_eq!(back, view);
    }
}

/// One line of the hub's own log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    /// When it was logged, in Unix milliseconds.
    pub at: u64,
    /// Its severity.
    pub level: LogLevel,
    /// The module that logged it.
    pub target: String,
    /// The message, followed by its `key=value` fields.
    pub message: String,
}

/// A log severity, most severe first.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl LogLevel {
    /// Whether a line of this severity shows when `floor` is the least severe level asked for.
    pub fn passes(self, floor: LogLevel) -> bool {
        self <= floor
    }

    /// The level named `text` (lower case), if it is one.
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "error" => Self::Error,
            "warn" => Self::Warn,
            "info" => Self::Info,
            "debug" => Self::Debug,
            "trace" => Self::Trace,
            _ => return None,
        })
    }

    /// The lower-case name, as it is in the API.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
            Self::Trace => "trace",
        }
    }
}

/// The recent log lines, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LogsView {
    pub entries: Vec<LogEntry>,
}

/// One log line as plain text, `LEVEL target: message`; the client adds the time.
pub fn log_line(entry: &LogEntry) -> String {
    format!(
        "{:<5} {}: {}",
        entry.level.as_str().to_uppercase(),
        entry.target,
        entry.message
    )
}

#[cfg(test)]
mod log_tests {
    use super::*;

    #[test]
    fn a_level_passes_when_at_least_as_severe_as_the_floor() {
        assert!(LogLevel::Error.passes(LogLevel::Warn));
        assert!(LogLevel::Warn.passes(LogLevel::Warn));
        assert!(!LogLevel::Info.passes(LogLevel::Warn));
    }

    #[test]
    fn parse_round_trips_the_names() {
        for l in [
            LogLevel::Error,
            LogLevel::Warn,
            LogLevel::Info,
            LogLevel::Debug,
            LogLevel::Trace,
        ] {
            assert_eq!(LogLevel::parse(l.as_str()), Some(l));
        }
        assert_eq!(LogLevel::parse("loud"), None);
    }

    #[test]
    fn a_line_is_level_target_message() {
        let e = LogEntry {
            at: 0,
            level: LogLevel::Warn,
            target: "nidoo::mqtt".into(),
            message: "link lost".into(),
        };
        assert_eq!(log_line(&e), "WARN  nidoo::mqtt: link lost");
    }
}
