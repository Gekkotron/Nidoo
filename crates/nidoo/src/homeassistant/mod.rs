//! The Home Assistant bridge: one task holds a WebSocket to HA, publishes HA's entities as
//! retained MQTT discovery and state under the reserved `ha` sub-tree, and turns the commands
//! the hub publishes on that sub-tree into HA service calls. Every other part of the hub sees
//! ordinary discovered entities.
//!
//! Design: `docs/superpowers/specs/2026-12-06-home-assistant-bridge-design.md`.

pub mod link;
pub mod mirror;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use nidoo_api::ConnectionStatus;
use nidoo_core::command::Publish;
use nidoo_ha::protocol::{HaState, Incoming, Request};
use nidoo_ha::registry::Registries;
use nidoo_ha::{command, translate};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::hub::{Hub, HubError};
use link::{LinkError, Socket};
use mirror::Mirror;

/// Commands waiting for the link task; past this, new ones are dropped.
pub const COMMAND_QUEUE: usize = 64;

/// The HA events the bridge follows.
const EVENTS: [&str; 4] = [
    "state_changed",
    "entity_registry_updated",
    "device_registry_updated",
    "area_registry_updated",
];

/// The bridge's clocks; tests shorten them.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// How long a connect and authentication may take.
    pub connect: Duration,
    /// How often a ping goes out.
    pub ping: Duration,
    /// How long a pong may take before the link counts as lost.
    pub pong: Duration,
    /// The longest pause between two connection attempts.
    pub backoff_max: Duration,
    /// The pause after HA refused the token.
    pub refused_wait: Duration,
    /// The pause after the broker's subscription acknowledgement, so the retained HA configs of
    /// an earlier run are in the registry before the first load.
    pub settle: Duration,
    /// How often the publishes the broker did not take are tried again.
    pub retry: Duration,
    /// How long the first load (subscriptions, registries and states) may take.
    pub load: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            connect: Duration::from_secs(10),
            ping: Duration::from_secs(30),
            pong: Duration::from_secs(10),
            backoff_max: Duration::from_secs(60),
            refused_wait: Duration::from_secs(600),
            settle: Duration::from_secs(2),
            retry: Duration::from_secs(2),
            load: Duration::from_secs(60),
        }
    }
}

/// The first pause between connection attempts; it doubles up to [`Timing::backoff_max`].
const BACKOFF_START: Duration = Duration::from_secs(1);

impl Hub {
    /// Starts the bridge when `[homeassistant]` is on with an address and a token, unless the
    /// first discovery prefix is Home Assistant's own (see [`Hub::homeassistant_link`]).
    pub fn start_homeassistant(self: &Arc<Self>) -> Option<JoinHandle<()>> {
        if self.homeassistant.enabled && self.homeassistant.link().is_none() {
            tracing::warn!("home assistant: on, but the address or the token is missing");
        }
        if self.homeassistant.link().is_some() && self.homeassistant_link().is_none() {
            tracing::error!(
                "home assistant: the first discovery prefix is `{}`, Home Assistant's own: \
                 its MQTT integration would show every bridged entity twice. Put another \
                 prefix (nidoo) first; the bridge stays off until then",
                crate::config::HA_DISCOVERY_PREFIX
            );
        }
        self.homeassistant_link()
            .is_some()
            .then(|| spawn_with(self, Timing::default()))
    }

    /// The bridge's address and token when it runs: on, with both set, and a first discovery
    /// prefix that is not Home Assistant's own. Publishing under that one, HA's MQTT
    /// integration would create a copy of every bridged entity in HA.
    fn homeassistant_link(&self) -> Option<(String, String)> {
        if self.discovery_prefix == crate::config::HA_DISCOVERY_PREFIX {
            return None;
        }
        self.homeassistant.link()
    }

    /// Routes a command on the bridge's topics to the link task (`true`: the message is
    /// consumed). With the bridge off, a replayed retained HA topic is cleared instead.
    pub(crate) fn ingest_homeassistant(&self, topic: &str, payload: &[u8], retain: bool) -> bool {
        let prefix = self.discovery_prefix.as_str();
        if self.homeassistant_link().is_some() {
            if !command::is_command_topic(prefix, topic) {
                return false;
            }
            if !retain {
                let text = String::from_utf8_lossy(payload).into_owned();
                if self
                    .ha_command_tx
                    .try_send((topic.to_owned(), text))
                    .is_err()
                {
                    tracing::warn!(%topic, "home assistant: too many commands waiting; dropped");
                }
            }
            return true;
        }
        self.clear_disabled_homeassistant(topic, payload, retain)
    }

    /// With the bridge off, clears a retained config under `P/<component>/ha/<o>/config` and a
    /// retained topic under `P/ha/`, so switching the bridge off removes its entities.
    fn clear_disabled_homeassistant(&self, topic: &str, payload: &[u8], retain: bool) -> bool {
        if !retain || payload.is_empty() {
            return false;
        }
        let Some(rest) = topic
            .strip_prefix(self.discovery_prefix.as_str())
            .and_then(|r| r.strip_prefix('/'))
        else {
            return false;
        };
        let segments: Vec<&str> = rest.split('/').collect();
        let ours = match segments[..] {
            [translate::SUBTREE, _, ..] => true,
            [_, translate::SUBTREE, object, "config"] => object.starts_with("ha_"),
            _ => false,
        };
        if !ours {
            return false;
        }
        let _ = self.publish(Publish {
            topic: topic.to_owned(),
            payload: String::new(),
            retain: true,
        });
        true
    }

    /// The HA entities the registry holds, as (component, object id): those whose config lists
    /// the bridge's availability topic.
    pub(crate) fn homeassistant_existing(&self) -> Vec<(String, String)> {
        let bridge = translate::bridge_availability_topic(&self.discovery_prefix);
        let registry = self.read();
        registry
            .entities()
            .filter(|e| e.unique_id.starts_with("ha_"))
            .filter(|e| {
                e.bindings.config["availability"]
                    .as_array()
                    .is_some_and(|list| list.iter().any(|a| a["topic"] == bridge.as_str()))
            })
            .map(|e| (e.component.clone(), e.unique_id.clone()))
            .collect()
    }

    /// [`Hub::publish`], but waits (up to 5 s) while the queue is over half full, so a burst
    /// of hundreds of retained messages never crowds out a command. With the broker away it
    /// does not wait: the publish fails at once.
    pub(crate) async fn publish_paced(&self, publish: Publish) -> Result<(), HubError> {
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.publisher.capacity() < self.publisher.max_capacity() / 2
            && Instant::now() < deadline
            && matches!(*self.connection().borrow(), ConnectionStatus::Online)
        {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        self.publish(publish)
    }
}

/// Spawns the bridge task with `timing`.
pub fn spawn_with(hub: &Arc<Hub>, timing: Timing) -> JoinHandle<()> {
    tokio::spawn(run(Arc::clone(hub), timing))
}

/// What the outbox did with one publish.
enum Report {
    Sent(String),
    Failed(Publish),
}

/// The bridge's publishes, sent in order by a task of their own, so a publish that waits for
/// room in the hub's queue never holds up reading the socket (pongs, events). The outcomes
/// come back in the same order and are applied to the mirror with [`Outbox::apply`]: the hub
/// refuses a publish while the broker is away or its queue is full, and the mirror keeps that
/// one for [`resend`].
struct Outbox {
    tx: mpsc::UnboundedSender<Publish>,
    reports: mpsc::UnboundedReceiver<Report>,
    /// Publishes handed over whose outcome has not been applied yet.
    in_flight: usize,
}

impl Outbox {
    fn spawn(hub: Arc<Hub>) -> Outbox {
        let (tx, mut rx) = mpsc::unbounded_channel::<Publish>();
        let (report_tx, reports) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(publish) = rx.recv().await {
                let report = match hub.publish_paced(publish.clone()).await {
                    Ok(()) => Report::Sent(publish.topic),
                    Err(e) => {
                        tracing::debug!(topic = %publish.topic, error = %e, "home assistant: publish failed; kept");
                        Report::Failed(publish)
                    }
                };
                if report_tx.send(report).is_err() {
                    return;
                }
            }
        });
        Outbox {
            tx,
            reports,
            in_flight: 0,
        }
    }

    /// Hands `out` over, in order.
    fn send(&mut self, mirror: &mut Mirror, out: Vec<Publish>) {
        for publish in out {
            match self.tx.send(publish) {
                Ok(()) => self.in_flight += 1,
                Err(mpsc::error::SendError(publish)) => mirror.failed(publish),
            }
        }
    }

    /// Whether every publish handed over has its outcome applied.
    fn idle(&self) -> bool {
        self.in_flight == 0
    }

    fn apply(&mut self, mirror: &mut Mirror, report: Report) {
        self.in_flight = self.in_flight.saturating_sub(1);
        match report {
            Report::Sent(topic) => mirror.sent(&topic),
            Report::Failed(publish) => mirror.failed(publish),
        }
    }

    /// Waits until every publish handed over has its outcome applied.
    async fn settle(&mut self, mirror: &mut Mirror) {
        while !self.idle() {
            match self.reports.recv().await {
                Some(report) => self.apply(mirror, report),
                None => self.in_flight = 0,
            }
        }
    }
}

/// Sends again what did not go out, once the broker takes publishes. Only with nothing in
/// flight, so an older value never goes out after a newer one.
fn resend(hub: &Hub, mirror: &mut Mirror, outbox: &mut Outbox) {
    if !outbox.idle() || !matches!(*hub.connection().borrow(), ConnectionStatus::Online) {
        return;
    }
    let out = mirror.retry();
    outbox.send(mirror, out);
}

/// Sleeps for `pause`, sending again what did not go out every `retry` meanwhile.
async fn rest(
    hub: &Hub,
    mirror: &mut Mirror,
    outbox: &mut Outbox,
    pause: Duration,
    retry: Duration,
) {
    let until = Instant::now() + pause;
    outbox.settle(mirror).await;
    while mirror.has_unsent() && Instant::now() + retry < until {
        tokio::time::sleep(retry).await;
        resend(hub, mirror, outbox);
        outbox.settle(mirror).await;
    }
    tokio::time::sleep_until(until).await;
}

/// The task: waits for the broker, then keeps a link to HA up for as long as the hub runs.
async fn run(hub: Arc<Hub>, timing: Timing) {
    let Some((url, token)) = hub.homeassistant_link() else {
        return;
    };
    let Some(mut commands) = hub
        .ha_command_rx
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take()
    else {
        return;
    };
    let mut connection = hub.connection();
    if connection
        .wait_for(|status| matches!(status, ConnectionStatus::Online))
        .await
        .is_err()
    {
        return;
    }
    let mut subscribed = hub.solar_subscribed();
    let _ = tokio::time::timeout(Duration::from_secs(10), subscribed.wait_for(|done| *done)).await;
    tokio::time::sleep(timing.settle).await;

    let mut mirror = Mirror::new(&hub.discovery_prefix, hub.homeassistant.filter());
    let mut outbox = Outbox::spawn(Arc::clone(&hub));
    let mut backoff = BACKOFF_START;
    let mut failing = false;
    loop {
        match link::connect(&url, &token, timing.connect).await {
            Ok((socket, version)) => {
                tracing::info!(
                    version = version.as_deref().unwrap_or("?"),
                    "home assistant: connected"
                );
                failing = false;
                backoff = BACKOFF_START;
                let why = session(
                    &hub,
                    &mut mirror,
                    &mut outbox,
                    socket,
                    &mut commands,
                    timing,
                )
                .await;
                tracing::warn!(reason = %why, "home assistant: link lost; reconnecting");
            }
            Err(LinkError::Refused) => {
                tracing::error!(
                    "home assistant: the token was refused; trying again in {} minutes",
                    timing.refused_wait.as_secs() / 60
                );
                let offline = mirror.offline();
                outbox.send(&mut mirror, vec![offline]);
                rest(
                    &hub,
                    &mut mirror,
                    &mut outbox,
                    timing.refused_wait,
                    timing.retry,
                )
                .await;
                continue;
            }
            Err(e) => {
                if !failing {
                    tracing::warn!(error = %e, "home assistant: cannot connect; retrying");
                    failing = true;
                }
            }
        }
        let offline = mirror.offline();
        outbox.send(&mut mirror, vec![offline]);
        // A command sent while the link was down is stale by the time it comes back.
        while commands.try_recv().is_ok() {}
        rest(&hub, &mut mirror, &mut outbox, backoff, timing.retry).await;
        backoff = (backoff * 2).min(timing.backoff_max);
    }
}

/// What an id in flight was asked for.
enum Pending {
    Registry(usize),
    Call(String),
}

/// One connected session: subscribe, load everything, then follow events, commands and pings
/// until the link fails. Returns why it ended.
async fn session(
    hub: &Hub,
    mirror: &mut Mirror,
    outbox: &mut Outbox,
    mut socket: Socket,
    commands: &mut mpsc::Receiver<(String, String)>,
    timing: Timing,
) -> LinkError {
    let mut next_id = 0u64;
    let mut id = || {
        next_id += 1;
        next_id
    };
    // Events that arrive while the first load is fetched, replayed after it.
    let mut early: Vec<Incoming> = Vec::new();
    let mut ask = async |socket: &mut Socket, id: u64, request: Request| {
        link::send(socket, nidoo_ha::protocol::request(id, &request)).await?;
        loop {
            match link::next(socket).await? {
                Incoming::Result {
                    id: got,
                    success,
                    result,
                } if got == id => {
                    return if success {
                        Ok(result)
                    } else {
                        Err(LinkError::Failed)
                    };
                }
                event @ Incoming::Event { .. } => early.push(event),
                _ => {}
            }
        }
    };
    let loaded = tokio::time::timeout(timing.load, async {
        for event in EVENTS {
            ask(&mut socket, id(), Request::SubscribeEvents(event)).await?;
        }
        let entities = ask(&mut socket, id(), Request::EntityRegistry).await?;
        let devices = ask(&mut socket, id(), Request::DeviceRegistry).await?;
        let areas = ask(&mut socket, id(), Request::AreaRegistry).await?;
        let states = ask(&mut socket, id(), Request::GetStates).await?;
        Ok::<_, LinkError>((
            Registries::from_lists(&entities, &devices, &areas),
            states
                .as_array()
                .map(|list| list.iter().filter_map(HaState::from_value).collect())
                .unwrap_or_default(),
        ))
    })
    .await;
    let (registries, states) = match loaded {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => return e,
        Err(_) => return LinkError::TimedOut,
    };
    let existing = hub.homeassistant_existing();
    let out = mirror.load(registries, states, &existing);
    tracing::info!(
        entities = out
            .iter()
            .filter(|p| p.topic.ends_with("/config") && !p.payload.is_empty())
            .count(),
        "home assistant: loaded"
    );
    outbox.send(mirror, out);
    // Commands sent before the link was up are stale.
    while commands.try_recv().is_ok() {}

    let mut pending: HashMap<u64, Pending> = HashMap::new();
    // The three registry lists of a re-fetch in flight, and whether another was asked meanwhile.
    let mut refetch: Option<[Option<Value>; 3]> = None;
    let mut again = false;
    // `state_changed` data held while a re-fetch is in flight: an entity with no registry row
    // yet may be one HA just created, and its row (MQTT, hidden, disabled) decides whether it
    // is bridged. Replayed in order once the registries land.
    let mut held: Vec<Value> = Vec::new();
    let mut ping = tokio::time::interval_at(Instant::now() + timing.ping, timing.ping);
    let mut pong_due: Option<Instant> = None;
    // The link outlives a broker outage: what the broker did not take is sent again.
    let mut retry = tokio::time::interval_at(Instant::now() + timing.retry, timing.retry);
    retry.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut queue: std::collections::VecDeque<Incoming> = early.into();
    loop {
        let incoming = if let Some(event) = queue.pop_front() {
            event
        } else {
            // The socket first: a pong already read must win over an expired pong deadline.
            tokio::select! {
                biased;
                message = link::next(&mut socket) => match message {
                    Ok(m) => m,
                    Err(e) => return e,
                },
                report = outbox.reports.recv(), if !outbox.idle() => {
                    match report {
                        Some(report) => outbox.apply(mirror, report),
                        None => outbox.in_flight = 0,
                    }
                    continue;
                }
                command = commands.recv() => {
                    let Some((topic, payload)) = command else {
                        return LinkError::Lost;
                    };
                    let Some(call) = command::command(&hub.discovery_prefix, &topic, &payload, |o| mirror.entity_of(o)) else {
                        tracing::debug!(%topic, "home assistant: a command that does not map; dropped");
                        continue;
                    };
                    let call_id = id();
                    pending.insert(call_id, Pending::Call(call.entity_id.clone()));
                    tracing::debug!(entity = %call.entity_id, service = %call.service, "home assistant: call");
                    if let Err(e) = link::send(&mut socket, nidoo_ha::protocol::request(call_id, &Request::CallService(call))).await {
                        return e;
                    }
                    continue;
                }
                _ = ping.tick() => {
                    if let Err(e) = link::send(&mut socket, nidoo_ha::protocol::request(id(), &Request::Ping)).await {
                        return e;
                    }
                    pong_due.get_or_insert(Instant::now() + timing.pong);
                    continue;
                }
                () = async {
                    match pong_due {
                        Some(due) => tokio::time::sleep_until(due).await,
                        None => std::future::pending().await,
                    }
                } => return LinkError::TimedOut,
                _ = retry.tick(), if mirror.has_unsent() && outbox.idle() => {
                    resend(hub, mirror, outbox);
                    continue;
                }
            }
        };
        match incoming {
            Incoming::Event { event_type, data } => {
                if event_type == "state_changed" {
                    let unknown = data
                        .get("entity_id")
                        .and_then(Value::as_str)
                        .is_some_and(|id| {
                            !mirror.has_registry_row(id)
                                || held
                                    .iter()
                                    .any(|h| h.get("entity_id") == data.get("entity_id"))
                        });
                    if refetch.is_some() && unknown {
                        held.push(data);
                    } else {
                        let out = mirror.on_state(&data);
                        outbox.send(mirror, out);
                    }
                } else if refetch.is_some() {
                    again = true;
                } else {
                    refetch = Some([None, None, None]);
                    for (slot, request) in [
                        Request::EntityRegistry,
                        Request::DeviceRegistry,
                        Request::AreaRegistry,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let rid = id();
                        pending.insert(rid, Pending::Registry(slot));
                        if let Err(e) =
                            link::send(&mut socket, nidoo_ha::protocol::request(rid, &request))
                                .await
                        {
                            return e;
                        }
                    }
                }
            }
            Incoming::Pong { .. } => pong_due = None,
            Incoming::Result {
                id: rid,
                success,
                result,
            } => match pending.remove(&rid) {
                Some(Pending::Call(entity)) if !success => {
                    tracing::warn!(%entity, "home assistant: the service call was refused");
                }
                Some(Pending::Registry(slot)) => {
                    let Some(lists) = refetch.as_mut() else {
                        continue;
                    };
                    lists[slot] = Some(if success { result } else { Value::Null });
                    if lists.iter().all(Option::is_some) {
                        let [Some(e), Some(d), Some(a)] = refetch.take().unwrap_or_default() else {
                            continue;
                        };
                        // A failed list leaves the registries as they were.
                        if !(e.is_null() || d.is_null() || a.is_null()) {
                            let out = mirror.on_registries(Registries::from_lists(&e, &d, &a));
                            outbox.send(mirror, out);
                        }
                        if std::mem::take(&mut again) {
                            // Held events wait for this follow-up: it has the newest rows.
                            queue.push_back(Incoming::Event {
                                event_type: "entity_registry_updated".into(),
                                data: Value::Null,
                            });
                        } else {
                            for data in std::mem::take(&mut held) {
                                let out = mirror.on_state(&data);
                                outbox.send(mirror, out);
                            }
                        }
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
}
