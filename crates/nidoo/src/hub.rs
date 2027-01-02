//! The hub: the registry behind a lock, the event broadcast, the connection status and the
//! three writers (commands, overrides, areas). The MQTT task feeds it through [`Hub::ingest`]
//! and drains its publishes from the channel given to [`Hub::new`]; the HTTP layer reads it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{
    Arc, Mutex, MutexGuard, OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard, Weak,
};
use std::time::Duration;

use crate::alerts::AlertStore;
use crate::ambiances::AmbianceStore;
use crate::dashboards::DashboardStore;
use crate::flows::FlowStore;
use crate::groups::GroupStore;
use crate::history::History;
use crate::media::MediaProxy;
use crate::network::NetworkStore;
use crate::pictures::Pictures;
use nidoo_api::{ConnectionStatus, EntityView, Snapshot, WatchStatus, WsEvent, snapshot};
use nidoo_core::command::{CommandError, Publish};
use nidoo_core::flow::ReservedTopics;
use nidoo_core::model::{PatchError, UiOverride};
use nidoo_core::registry::{Registry, RegistryConfig};
use nidoo_push::PushService;
use nidoo_push::fcm::{FcmError, FcmTransport, HttpFcm, ServiceAccount};
use nidoo_push::ntfy::{self, Ntfy};
use tokio::sync::{broadcast, mpsc, watch};

use crate::alarm::AlarmHub;
use crate::climate::ClimateHub;
use crate::clock;
use crate::config::{AclSource, Config};
pub use crate::flows::EngineRequest;

mod areas;
mod commands;
mod connection;
mod group_ops;
mod ingest;
mod stores;
mod views;

pub(crate) use ingest::history_num_of;

/// Events kept for a slow WebSocket client before it starts missing some.
const EVENT_CAPACITY: usize = 1024;
/// The topic Mosquitto publishes its notice-level log lines on (connections are notices).
const BROKER_LOG_FILTER: &str = "$SYS/broker/log/N";

/// Why a request to the hub failed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum HubError {
    #[error("unknown entity `{0}`")]
    UnknownEntity(String),
    /// The entity cannot take the request right now; nothing was published.
    #[error("rejected: {0}")]
    Rejected(String),
    #[error(transparent)]
    Patch(#[from] PatchError),
    #[error(transparent)]
    Command(#[from] CommandError),
    /// The publish was refused (the broker link is down) or could not be handed to the MQTT
    /// task; nothing was applied locally.
    #[error("publish: {0}")]
    Publish(String),
    #[error("unknown alert `{0}`")]
    UnknownAlert(String),
    #[error("unknown action `{0}`")]
    UnknownAction(String),
    #[error("unknown flow `{0}`")]
    UnknownFlow(String),
    #[error("unknown area `{0}`")]
    UnknownArea(String),
    #[error("unknown dashboard `{0}`")]
    UnknownDashboard(String),
    #[error("unknown ambiance `{0}`")]
    UnknownAmbiance(String),
    #[error("unknown assistant turn `{0}`")]
    UnknownTurn(String),
    #[error("unknown shortcut `{0}`")]
    UnknownShortcut(String),
    /// The flow cannot be saved or run: it does not validate, or names something the house
    /// does not have.
    #[error("invalid flow: {0}")]
    InvalidFlow(String),
}

/// The FCM HTTP v1 endpoint.
const FCM_BASE: &str = "https://fcm.googleapis.com/";

/// The FCM sender for `[push] credentials`, or `None` (history only) with one warning: no
/// credentials configured, or a key file that cannot be read. Only the path is ever logged.
fn push_transport(cfg: &crate::config::PushConfig) -> Option<Arc<dyn FcmTransport>> {
    if let Some(raw) = cfg.service_account.as_deref() {
        return match ServiceAccount::from_json(raw) {
            Ok(account) => {
                let base = url::Url::parse(FCM_BASE).expect("FCM base URL parses");
                Some(Arc::new(HttpFcm::new(account, base)))
            }
            Err(source) => {
                // Only the position: a serde message could quote part of the key.
                tracing::warn!(
                    line = source.line(),
                    column = source.column(),
                    "push sending is off: the stored service account is not a service-account key; alerts are kept in the history only"
                );
                None
            }
        };
    }
    let Some(path) = cfg.credentials.as_deref() else {
        tracing::warn!(
            "push sending is off: no [push] credentials and no secrets/firebase.json next to the config; alerts are kept in the history only"
        );
        return None;
    };
    let account = match ServiceAccount::load(path) {
        Ok(account) => account,
        Err(FcmError::Read { source, .. }) => {
            tracing::warn!(
                path = %path.display(),
                error = %source,
                "push sending is off: cannot read the [push] credentials file; alerts are kept in the history only"
            );
            return None;
        }
        Err(FcmError::Parse { source, .. }) => {
            // Only the position: a serde message could quote part of the key file.
            tracing::warn!(
                path = %path.display(),
                line = source.line(),
                column = source.column(),
                "push sending is off: the [push] credentials file is not a service-account key; alerts are kept in the history only"
            );
            return None;
        }
    };
    let base = url::Url::parse(FCM_BASE).expect("FCM base URL parses");
    Some(Arc::new(HttpFcm::new(account, base)))
}

/// The ntfy sender for `[push.ntfy]`, `None` until a server and a topic are set. A camera
/// snapshot is offered only through the hub's own media proxy (`media_origin`, Frigate's).
fn push_ntfy(cfg: &crate::config::NtfyConfig, media_origin: Option<&str>) -> Option<Ntfy> {
    let ntfy = Ntfy::new(cfg.settings(), ntfy::TIMEOUT)?;
    let Some(origin) = media_origin.map(str::to_owned) else {
        return Some(ntfy);
    };
    Some(ntfy.with_media(Box::new(move |url| {
        crate::media::is_event_media(url)
            .then(|| crate::media::proxied(url, &origin))
            .flatten()
    })))
}

/// The `install_id` the web sends in a reply; the app sends its own install id.
const WEB_INSTALL_ID: &str = "nidoo-web";

/// The reply the app's `ReplyWorker` publishes, field order included.
#[derive(serde::Serialize)]
struct Reply<'a> {
    id: &'a str,
    action: &'a str,
    install_id: &'a str,
    ts: u64,
}

/// What [`Hub::entity_detail`] returns: the view plus what the view leaves out.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityDetail {
    pub view: EntityView,
    /// The expanded discovery config the entity was built from.
    pub bindings: serde_json::Value,
    /// The override retained on `<ui_prefix>/<id>`, verbatim.
    pub raw_override: Option<UiOverride>,
}

/// A report on a state topic of `id`, with the link epoch it was ingested in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateSeen {
    pub id: String,
    /// [`Hub::link_epoch`] when the report arrived; a report from before the latest link drop
    /// is stale and must not seed anything.
    pub epoch: u64,
}

/// A message on a state topic of `id`, whatever the entity read from it. `read` is true when
/// the entity read something (a [`StateSeen`] went out too) and false when the value stayed
/// unknown (a `null` field, a missing key).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateTouched {
    pub id: String,
    /// [`Hub::link_epoch`] when the message arrived.
    pub epoch: u64,
    pub read: bool,
}

/// What [`Hub::run_group_migration_once`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationOutcome {
    /// The ids of the groups created.
    pub created: Vec<String>,
    /// Why nothing was attempted; `None` when the migration ran.
    pub skipped_reason: Option<&'static str>,
}

/// What [`Hub::run_shutter_mark_once`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShutterMarkOutcome {
    /// The ids of the covers marked.
    pub marked: Vec<String>,
    /// Why nothing was attempted; `None` when the migration ran.
    pub skipped_reason: Option<&'static str>,
}

/// The broker ACL watchdog and, for the topic source, the log filter it listens on.
struct AclWatchdog {
    topic: Option<String>,
    dog: Mutex<nidoo_watchdog::AclWatchdog>,
}

pub struct Hub {
    /// The hub's own `Arc`, so a message handler can spawn work that outlives its `&self`.
    pub(crate) me: Weak<Hub>,
    registry: RwLock<Registry>,
    events: broadcast::Sender<WsEvent>,
    /// The ids whose state was reported, changed or not: Zigbee2MQTT echoes the whole device
    /// state on every `/set`, so a no-op command is confirmed by its echo.
    state_seen: broadcast::Sender<StateSeen>,
    /// The ids a message arrived for on a state topic, including those whose value stayed
    /// unknown. Only the flow engine's liveness checks read it; command confirmation and the
    /// seeding consumers stay on `state_seen`.
    state_touched: broadcast::Sender<StateTouched>,
    pub(crate) health_entries: broadcast::Sender<crate::health_watch::HealthEntry>,
    /// Woken when the set of topics to subscribe to may have changed outside a broker message
    /// (a local flow write); the MQTT task diffs its subscriptions on it.
    pub(crate) subscriptions_changed: Arc<tokio::sync::Notify>,
    /// Counts the times the broker link left `Online`.
    link_epoch: AtomicU64,
    connection: watch::Sender<ConnectionStatus>,
    pub(crate) publisher: mpsc::Sender<Publish>,
    pub(crate) ui_prefix: String,
    /// The first discovery prefix: virtual entities are published under it.
    pub(crate) discovery_prefix: String,
    /// The configured topics an `action.mqtt_publish` node may not write.
    pub(crate) reserved_topics: ReservedTopics,
    /// Push notifications: the service owns `<prefix>/history`; the alert store decodes the
    /// broker's echo of it for the web and the API.
    push: Arc<PushService>,
    alerts: Mutex<AlertStore>,
    /// The Frigate event bridge and the topic it reads, when `[frigate] bridge` is on.
    frigate: Option<(String, Mutex<nidoo_frigate::FrigateBridge>)>,
    /// The gateway health watchdog, when `[watchdog.gateway]` is on.
    gateway_watchdog: Option<Mutex<nidoo_watchdog::GatewayWatchdog>>,
    /// The broker ACL watchdog, when `[watchdog.acl]` is on.
    acl_watchdog: Option<AclWatchdog>,
    /// The retained flow definitions and their runs.
    flow_store: Mutex<FlowStore>,
    /// The flow label catalog, retained on `flow_labels_topic`.
    flow_labels: Mutex<nidoo_core::flow::FlowLabelCatalog>,
    /// `[topics] flow_labels`.
    pub(crate) flow_labels_topic: String,
    /// Whether the retained catalog (or its absence, an empty payload) has been applied once:
    /// until then the slot is a placeholder and a catalog edit would overwrite the real one.
    pub(crate) flow_labels_loaded: std::sync::atomic::AtomicBool,
    /// When the broker first acknowledged the on-connect subscription; a broker with no
    /// retained catalog sends nothing, so the catalog counts as loaded a settle later.
    pub(crate) subscribed_at: Mutex<Option<std::time::Instant>>,
    /// Held by every write that touches labels across flows (catalog edits, label switches,
    /// flow saves), so each one reads the flows and the catalog as the last one left them.
    pub(crate) labels_pass: tokio::sync::Mutex<()>,
    /// Every reading of the entities an `if` averages; the engine sets which on reload.
    recent_readings: Mutex<crate::flows::readings::RecentReadings>,
    /// The passes of every `limit` node still inside its window, by (flow, node). Runs execute
    /// in tasks that only hold the hub, so the counts live here, not in the engine.
    limits: Mutex<crate::flows::LimitCounts>,
    /// The due instant (unix seconds) of the last fire of every time trigger with a catch-up
    /// window, by (flow, node); mirrors the retained `fired` markers on the broker.
    fired: Mutex<std::collections::BTreeMap<(String, String), i64>>,
    group_store: Mutex<GroupStore>,
    /// Whether the retained shutter-mark marker was seen or published.
    shutters_marked: AtomicBool,
    /// `[groups] enabled`: group writes and listing are refused while it is false.
    groups_enabled: bool,
    /// The retained network watch definitions.
    network_store: Mutex<NetworkStore>,
    /// `[network] enabled`: watch writes and listing are refused while it is false.
    pub(crate) network_enabled: bool,
    /// The last verdict of each watch, by id.
    pub(crate) network_status: Mutex<BTreeMap<String, WatchStatus>>,
    /// Bumped on every change of the network store.
    network_rev: watch::Sender<u64>,
    /// The climate engine's documents, present only while `[climate] enabled`.
    pub(crate) climate: Option<ClimateHub>,
    /// The alarm's documents; the engine always listens and idles while the alarm is off.
    pub(crate) alarm: AlarmHub,
    /// `[weather] enabled` and `refresh_minutes`.
    pub(crate) weather_enabled: bool,
    pub(crate) weather_notify_unreachable: bool,
    pub(crate) solar_notify_unreachable: bool,
    pub(crate) outages: Mutex<crate::outage::Outages>,
    /// `[system] notify`: push when the hub itself, or a service it depends on, goes down.
    pub(crate) system_notify: std::sync::atomic::AtomicBool,
    /// `[system] update_check` and what GitHub last said about the newest release.
    pub(crate) release: crate::system::update::ReleaseCheck,
    /// Device commands published since boot (one per publish, group members each count).
    pub(crate) commands_sent: AtomicU64,
    pub(crate) engine_lag_events: AtomicU64,
    /// Unix seconds of the last engine lag, 0 when never.
    pub(crate) engine_lag_at: AtomicU64,
    pub(crate) flow_failures: AtomicU64,
    /// The broker's last retained-message report; `None` until the first one.
    pub(crate) system_retained: Mutex<Option<crate::system::RetainedReport>>,
    /// The system task's figures, service states and published sensors.
    pub(crate) system: Mutex<crate::system::task::SystemState>,
    /// The sensor supervisor's settings, open problems and report clocks.
    pub(crate) supervisor: Mutex<crate::supervisor::SupervisorRuntime>,
    pub(crate) weather_refresh_minutes: u64,
    pub(crate) weather_city: String,
    pub(crate) weather_country: Option<String>,
    pub(crate) weather_coordinates: Option<(f64, f64)>,
    pub(crate) weather: Mutex<crate::weather::hub::WeatherSlot>,
    /// `[solcast]`: `enabled`, `sites`, `daily_limit` and `api_key_file`.
    pub(crate) solar_enabled: bool,
    pub(crate) solar_sites: Vec<String>,
    pub(crate) solar_daily_limit: u32,
    pub(crate) solar_key_file: Option<std::path::PathBuf>,
    /// The API key itself, when set from the browser; never logged.
    pub(crate) solar_api_key: Option<String>,
    pub(crate) solar: Mutex<crate::solar::hub::SolarSlot>,
    /// Set once the broker acknowledged the on-connect subscription: the retained solar cache
    /// has been requested, and the poller may read the ledger.
    pub(crate) solar_subscribed: tokio::sync::watch::Sender<bool>,
    /// `[homeassistant]`: the bridge's settings. The token is never logged.
    pub(crate) homeassistant: crate::config::HomeAssistantConfig,
    /// Commands seen on the bridge's topics (`topic`, `payload`), for the link task.
    pub(crate) ha_command_tx: mpsc::Sender<(String, String)>,
    pub(crate) ha_command_rx: Mutex<Option<mpsc::Receiver<(String, String)>>>,
    /// The retained dashboard definitions, under `<ui_prefix>/dashboards/<id>`.
    dashboard_store: Mutex<DashboardStore>,
    /// Held while a dashboard write picks orders from the store and publishes, so two writers
    /// never take the same `order`. Never held across an `await`.
    pub(crate) dashboards_write: Mutex<()>,
    /// The retained ambiance definitions, under `<ui_prefix>/ambiances/<id>`.
    ambiance_store: Mutex<AmbianceStore>,
    /// Ids of the ambiances being applied right now.
    pub(crate) ambiances_running: Mutex<BTreeSet<String>>,
    /// The home settings document, retained on `<ui_prefix>/_home`.
    pub(crate) home_settings: Mutex<nidoo_api::HomeSettings>,
    /// The assistant's pending questions and turn log.
    pub(crate) assist: crate::assist::AssistState,
    /// The topic prefix flows are retained under, one topic per flow id.
    automation_prefix: String,
    /// The time zone schedules and their preview run in.
    zone: chrono_tz::Tz,
    /// The house (latitude, longitude), Paris when `[flows]` sets none.
    house_point: (f64, f64),
    /// Whether `house_point` is the Paris fallback, latched at startup.
    fallback_active: bool,
    /// The `[flows]` section as configured.
    flows_config: crate::config::FlowsConfig,
    /// Requests for the flow engine; the engine takes the receiving end once.
    engine_tx: mpsc::UnboundedSender<EngineRequest>,
    engine_rx: Mutex<Option<mpsc::UnboundedReceiver<EngineRequest>>>,
    /// Frigate media served through the hub; `None` without a `[frigate] url`.
    media: Option<Arc<MediaProxy>>,
    /// The latest picture of each camera or image entity.
    pictures: Arc<Pictures>,
    confirm_timeout: Duration,
    subscription_debounce: Duration,
    /// Entities whose template failure was already logged, so each failure is logged once.
    logged_failures: Mutex<BTreeSet<String>>,
    /// Ignored discovery topics (with their reason) already logged, so each is logged once.
    logged_ignored: Mutex<BTreeSet<(String, String)>>,
    /// Set once at startup when `[history] url` is configured; receives one [`Incoming`]
    /// per `Change::StateChanged` emitted by [`Self::ingest`].
    history: OnceLock<Arc<History>>,
    tts: OnceLock<Arc<crate::assist::tts::Tts>>,
    stt: OnceLock<Arc<crate::assist::stt::Stt>>,
    /// The voice service's way in for questions the hub asks out loud.
    pub(crate) voice_asks: OnceLock<tokio::sync::mpsc::Sender<crate::assist::stt::ask::AskRequest>>,
    /// `nidoo-sound`'s "sentence played" reports, for the voice service.
    spoken: broadcast::Sender<crate::sound::Spoken>,
    /// The setup context, set once at startup in Run mode; the settings MCP tools use it.
    pub(crate) setup: OnceLock<Arc<crate::setup::SetupCtx>>,
    broker_clients: OnceLock<Arc<crate::broker::BrokerClients>>,
    /// The one backup job slot.
    pub(crate) backups: crate::backup::job::Backups,
}

impl Hub {
    /// The house time zone, `[flows] timezone`.
    pub fn zone(&self) -> chrono_tz::Tz {
        self.zone
    }

    /// The house (latitude, longitude), `[flows] latitude`/`longitude` or Paris.
    pub fn house_point(&self) -> (f64, f64) {
        self.house_point
    }

    /// The `[flows]` settings as the UI reads them.
    pub fn flows_config_view(&self) -> nidoo_api::FlowsConfigView {
        nidoo_api::FlowsConfigView {
            latitude: self.flows_config.latitude,
            longitude: self.flows_config.longitude,
            timezone: self.zone.name().to_owned(),
            fallback_active: self.fallback_active,
        }
    }

    /// True when `house_point` is the Paris fallback.
    pub fn fallback_active(&self) -> bool {
        self.fallback_active
    }

    pub fn new(cfg: &Config, publisher: mpsc::Sender<Publish>) -> Arc<Hub> {
        let registry = Registry::new(RegistryConfig {
            discovery_prefixes: cfg.topics.discovery_prefixes.clone(),
            ui_prefix: cfg.topics.ui_prefix.clone(),
            z2m_base: cfg.topics.z2m_base.clone(),
            reserved: RegistryConfig::default_reserved(),
        });
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let (state_seen, _) = broadcast::channel(EVENT_CAPACITY);
        let (state_touched, _) = broadcast::channel(EVENT_CAPACITY);
        let (health_entries, _) = broadcast::channel(EVENT_CAPACITY);
        let (connection, _) = watch::channel(ConnectionStatus::Connecting);
        let media = MediaProxy::new(cfg.frigate.clone());
        let alerts = AlertStore::with_media_origin(media.as_ref().map(|m| m.origin().to_owned()));
        let (engine_tx, engine_rx) = mpsc::unbounded_channel();
        let (ha_command_tx, ha_command_rx) = mpsc::channel(crate::homeassistant::COMMAND_QUEUE);
        let push = PushService::with_ntfy(
            cfg.push.settings(),
            publisher.clone(),
            push_transport(&cfg.push),
            push_ntfy(&cfg.push.ntfy, media.as_ref().map(|m| m.origin())),
            clock::now,
        );
        let reserved_topics = ReservedTopics {
            discovery: cfg.topics.discovery_prefixes.clone(),
            trees: vec![
                cfg.topics.ui_prefix.clone(),
                cfg.topics.automation_prefix.clone(),
                cfg.topics.flow_labels.clone(),
                cfg.push.prefix.clone(),
            ],
            alarm: cfg.alarm.prefix.clone(),
        };
        Arc::new_cyclic(|me| Hub {
            me: me.clone(),
            registry: RwLock::new(registry),
            events,
            state_seen,
            state_touched,
            health_entries,
            subscriptions_changed: Arc::new(tokio::sync::Notify::new()),
            link_epoch: AtomicU64::new(0),
            connection,
            publisher,
            ui_prefix: cfg.topics.ui_prefix.clone(),
            discovery_prefix: cfg
                .topics
                .discovery_prefixes
                .first()
                .cloned()
                .unwrap_or_else(|| "nidoo".to_owned()),
            reserved_topics,
            push,
            alerts: Mutex::new(alerts),
            frigate: cfg.frigate.bridge_settings().map(|settings| {
                (
                    cfg.frigate.events_topic(),
                    Mutex::new(nidoo_frigate::FrigateBridge::new(settings)),
                )
            }),
            gateway_watchdog: cfg.watchdog.gateway.enabled.then(|| {
                Mutex::new(nidoo_watchdog::GatewayWatchdog::new(
                    cfg.watchdog.gateway.prefix.clone(),
                ))
            }),
            acl_watchdog: cfg.watchdog.acl.enabled.then(|| AclWatchdog {
                // The file source is fed by `on_acl_line`, through the tail task in main.
                topic: (cfg.watchdog.acl.source == AclSource::Topic)
                    .then(|| cfg.watchdog.acl.log_topic.clone()),
                dog: Mutex::new(nidoo_watchdog::AclWatchdog::new(cfg.watchdog.acl.cooldown)),
            }),
            flow_store: Mutex::new(FlowStore::new(cfg.automation.runs_kept)),
            recent_readings: Mutex::new(Default::default()),
            limits: Mutex::new(Default::default()),
            fired: Mutex::new(Default::default()),
            group_store: Mutex::new(GroupStore::default()),
            shutters_marked: AtomicBool::new(false),
            groups_enabled: cfg.groups.enabled,
            network_store: Mutex::new(NetworkStore::default()),
            network_enabled: cfg.network.enabled,
            network_status: Mutex::new(BTreeMap::new()),
            network_rev: watch::channel(0).0,
            climate: cfg
                .climate
                .enabled
                .then(|| ClimateHub::new(&cfg.climate.prefix)),
            alarm: AlarmHub::new(&cfg.alarm.prefix),
            weather_enabled: cfg.weather.enabled,
            weather_notify_unreachable: cfg.weather.notify_unreachable,
            solar_notify_unreachable: cfg.solcast.notify_unreachable,
            system_notify: std::sync::atomic::AtomicBool::new(cfg.system.notify),
            release: crate::system::update::ReleaseCheck::new(cfg.system.update_check),
            commands_sent: AtomicU64::new(0),
            engine_lag_events: AtomicU64::new(0),
            engine_lag_at: AtomicU64::new(0),
            flow_failures: AtomicU64::new(0),
            system_retained: Mutex::new(None),
            system: Mutex::new(crate::system::task::SystemState::new(
                cfg.system.notify,
                clock::now(),
            )),
            supervisor: Mutex::new(crate::supervisor::SupervisorRuntime::new(
                cfg.system.supervisor.clone(),
                clock::now(),
            )),
            outages: Mutex::new(crate::outage::Outages::new(
                cfg.weather.notify_unreachable,
                cfg.solcast.notify_unreachable,
            )),
            weather_refresh_minutes: cfg.weather.refresh_minutes,
            weather_city: cfg.weather.city.trim().to_owned(),
            weather_country: cfg.weather.country.clone(),
            weather_coordinates: cfg.weather.latitude.zip(cfg.weather.longitude),
            weather: Mutex::default(),
            solar_enabled: cfg.solcast.enabled,
            solar_sites: cfg.solcast.sites.clone(),
            solar_daily_limit: cfg.solcast.daily_limit,
            solar_key_file: cfg.solcast.api_key_file.clone(),
            solar_api_key: cfg.solcast.api_key.clone(),
            solar: Mutex::default(),
            solar_subscribed: tokio::sync::watch::channel(false).0,
            homeassistant: cfg.homeassistant.clone(),
            ha_command_tx,
            ha_command_rx: Mutex::new(Some(ha_command_rx)),
            dashboard_store: Mutex::new(DashboardStore::new()),
            dashboards_write: Mutex::new(()),
            ambiance_store: Mutex::new(AmbianceStore::new()),
            ambiances_running: Mutex::new(BTreeSet::new()),
            home_settings: Mutex::new(nidoo_api::HomeSettings::default()),
            assist: crate::assist::AssistState::default(),
            automation_prefix: cfg.topics.automation_prefix.clone(),
            flow_labels: Mutex::default(),
            flow_labels_topic: cfg.topics.flow_labels.trim().to_owned(),
            flow_labels_loaded: std::sync::atomic::AtomicBool::new(false),
            subscribed_at: Mutex::new(None),
            labels_pass: tokio::sync::Mutex::new(()),
            zone: crate::flows::house_zone(&cfg.flows),
            house_point: cfg.flows.house_point(),
            fallback_active: cfg.flows.fallback_active(),
            flows_config: cfg.flows.clone(),
            engine_tx,
            engine_rx: Mutex::new(Some(engine_rx)),
            media,
            pictures: Arc::new(Pictures::new()),
            confirm_timeout: Duration::from_millis(cfg.commands.confirm_timeout_ms),
            subscription_debounce: Duration::from_millis(cfg.commands.subscription_debounce_ms),
            logged_failures: Mutex::new(BTreeSet::new()),
            logged_ignored: Mutex::new(BTreeSet::new()),
            history: OnceLock::new(),
            tts: OnceLock::new(),
            stt: OnceLock::new(),
            voice_asks: OnceLock::new(),
            spoken: broadcast::channel(64).0,
            setup: OnceLock::new(),
            broker_clients: OnceLock::new(),
            backups: crate::backup::job::Backups::new(cfg),
        })
    }

    /// Hands the recorder to the hub; the second call is a no-op.
    pub fn set_history(&self, history: Arc<History>) {
        let _ = self.history.set(history);
    }

    /// The broker backups read the retained documents from, instead of the hub's own (tests).
    pub fn set_backup_broker(&self, broker: Arc<dyn crate::backup::retained::RetainedBroker>) {
        self.backups.set_broker(broker);
    }

    /// The source backups ask for Zigbee2MQTT's backup, instead of its own MQTT connection (tests).
    pub fn set_backup_z2m(&self, source: Arc<dyn crate::backup::z2m::Z2mSource>) {
        self.backups.set_z2m(source);
    }

    /// Hands the setup context to the hub; the second call is a no-op.
    pub fn set_setup(&self, ctx: Arc<crate::setup::SetupCtx>) {
        let _ = self.setup.set(ctx);
    }

    /// Hands the broker connect-log tracker to the hub; the second call is a no-op.
    pub fn set_broker_clients(&self, c: Arc<crate::broker::BrokerClients>) {
        let _ = self.broker_clients.set(c);
    }

    /// The broker connect-log tracker, when the hub runs against the bundled broker.
    pub fn broker_clients(&self) -> Option<&Arc<crate::broker::BrokerClients>> {
        self.broker_clients.get()
    }

    /// Hands the speech facade to the hub; the second call is a no-op.
    pub fn set_tts(&self, tts: Arc<crate::assist::tts::Tts>) {
        let _ = self.tts.set(tts);
    }

    /// The speech facade, when one is configured.
    pub fn tts(&self) -> Option<&Arc<crate::assist::tts::Tts>> {
        self.tts.get()
    }

    /// Hands the speech input facade to the hub; the second call is a no-op.
    pub fn set_stt(&self, stt: Arc<crate::assist::stt::Stt>) {
        let _ = self.stt.set(stt);
    }

    /// The speech input facade, when one is configured.
    pub fn stt(&self) -> Option<&Arc<crate::assist::stt::Stt>> {
        self.stt.get()
    }

    /// `nidoo-sound`'s reports that a sentence finished playing.
    pub fn subscribe_spoken(&self) -> broadcast::Receiver<crate::sound::Spoken> {
        self.spoken.subscribe()
    }

    /// The recorder, when one is configured.
    pub fn history(&self) -> Option<&Arc<History>> {
        self.history.get()
    }

    /// The `limit` counts, taken as they are when a thread panicked while holding them.
    pub(crate) fn limits(&self) -> MutexGuard<'_, crate::flows::LimitCounts> {
        self.limits
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The catch-up markers, taken as they are when a thread panicked while holding them.
    pub(crate) fn fired(
        &self,
    ) -> MutexGuard<'_, std::collections::BTreeMap<(String, String), i64>> {
        self.fired
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn recent_readings(&self) -> MutexGuard<'_, crate::flows::readings::RecentReadings> {
        self.recent_readings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Keeps every reading of the entities in `windows`, each for its window in microseconds.
    pub fn set_averaged(&self, windows: std::collections::BTreeMap<String, i64>) {
        self.recent_readings().set_windows(windows);
    }

    /// The readings of `id` received at or after `from` while it was averaged, oldest first.
    pub fn readings_since(&self, id: &str, from: i64) -> Vec<nidoo_core::history::buckets::Sample> {
        self.recent_readings().since(id, from)
    }

    pub fn snapshot(&self) -> Snapshot {
        let connection = self.connection.borrow().clone();
        let mut snapshot = snapshot(&self.read(), connection, clock::now());
        snapshot.alerts = self.alerts();
        snapshot.flows = self.flows();
        snapshot
    }

    /// The Frigate media proxy, when `[frigate] url` is configured.
    pub fn media(&self) -> Option<Arc<MediaProxy>> {
        self.media.clone()
    }

    /// The push service (always built; it sends nothing without `[push] credentials`).
    pub fn push(&self) -> &Arc<PushService> {
        &self.push
    }

    /// A poisoned lock means a thread panicked while holding it; the registry never panics on
    /// a hostile payload, so the state is taken as it is and the fact is logged.
    pub(crate) fn read(&self) -> RwLockReadGuard<'_, Registry> {
        self.registry.read().unwrap_or_else(|poisoned| {
            tracing::error!("registry lock was poisoned; continuing with its last state");
            poisoned.into_inner()
        })
    }

    fn write(&self) -> RwLockWriteGuard<'_, Registry> {
        self.registry.write().unwrap_or_else(|poisoned| {
            tracing::error!("registry lock was poisoned; continuing with its last state");
            poisoned.into_inner()
        })
    }
}
