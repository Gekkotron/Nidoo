//! The ntfy channel: every alert the hub raises can also be POSTed to `<server>/<topic>`, the
//! plain HTTP publish of <https://ntfy.sh> and of a self-hosted ntfy server. It runs beside FCM
//! with its own queue and task, so neither waits for the other, and it is never retried.
//!
//! The server address is admin configuration, so plain `http` and LAN addresses are fine. The
//! token and the topic (which is all that protects a topic on a public server) never reach a
//! log or `Debug`.

use std::fmt;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use url::Url;

use crate::normalize::{Alert, Priority, android_priority};

/// How long one publish may take.
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// Longer messages become an attachment on the server.
const MAX_BODY: usize = 4096;
const MAX_TITLE: usize = 250;

/// Where alerts are published and which ones.
#[derive(Clone, PartialEq, Eq)]
pub struct NtfySettings {
    pub url: String,
    pub topic: String,
    pub token: Option<String>,
    /// The address phones reach the hub at. Only with it set does a notification carry a link
    /// to the hub and a camera snapshot: nothing on the LAN is ever sent by default.
    pub hub_url: Option<String>,
    /// Which alerts are published: see [`Kind`].
    pub alarm: bool,
    pub camera: bool,
    pub flow: bool,
    pub device_health: bool,
}

/// Not set up, with every kind switched on.
impl Default for NtfySettings {
    fn default() -> Self {
        Self {
            url: String::new(),
            topic: String::new(),
            token: None,
            hub_url: None,
            alarm: true,
            camera: true,
            flow: true,
            device_health: true,
        }
    }
}

impl fmt::Debug for NtfySettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let topic = (!self.topic.is_empty()).then_some("***");
        let token = self.token.as_ref().map(|_| "***");
        f.debug_struct("NtfySettings")
            .field("url", &self.url)
            .field("topic", &topic)
            .field("token", &token)
            .field("hub_url", &self.hub_url)
            .field("alarm", &self.alarm)
            .field("camera", &self.camera)
            .field("flow", &self.flow)
            .field("device_health", &self.device_health)
            .finish()
    }
}

/// ntfy's rule for a topic name.
pub fn is_topic(topic: &str) -> bool {
    (1..=64).contains(&topic.len())
        && topic
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// An `http(s)` address with a host, no login, query or fragment.
pub fn is_server_url(url: &str) -> bool {
    Url::parse(url).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.host_str().is_some_and(|h| !h.is_empty())
            && u.username().is_empty()
            && u.password().is_none()
            && u.query().is_none()
            && u.fragment().is_none()
    })
}

/// What an alert is, for the per-kind switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Alarm,
    Camera,
    /// Flows, MCP and producers on the broker.
    Flow,
    /// The hub's own `system` alerts: device health, sensors, outages, restarts, backups.
    DeviceHealth,
}

pub fn kind_of(alert: &Alert) -> Kind {
    match alert.channel.as_str() {
        "alarm" => Kind::Alarm,
        "camera" => Kind::Camera,
        _ if alert.source == "system" => Kind::DeviceHealth,
        _ => Kind::Flow,
    }
}

/// ntfy's 1 (lowest) to 5 (urgent): a silent alert is 2, the alarm and anything critical 5,
/// the other high-priority alerts 4, the rest 3 (ntfy's default).
pub fn priority(alert: &Alert) -> u8 {
    if alert.silent {
        2
    } else if alert.channel == "alarm" || alert.severity == "critical" {
        5
    } else if android_priority(alert) == Priority::High {
        4
    } else {
        3
    }
}

/// The emoji ntfy shows before the title.
fn tag(channel: &str) -> &'static str {
    match channel {
        "alarm" => "rotating_light",
        "security" => "lock",
        "camera" => "camera",
        "energy" => "zap",
        "climate" => "thermometer",
        "system" => "wrench",
        _ => "bell",
    }
}

/// `text` cut to `max` bytes on a character boundary, with an ellipsis.
fn cut(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max - "…".len();
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

/// A header value: one line, RFC 2047 encoded when it is not plain ASCII.
fn header_text(text: &str) -> String {
    let line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if line.is_ascii() {
        line
    } else {
        format!("=?UTF-8?B?{}?=", STANDARD.encode(line))
    }
}

/// The alert id as an ntfy sequence id, so an update replaces the notification it updates.
fn sequence_id(id: &str) -> String {
    id.chars()
        .take(64)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// The hub path serving a picture URL, or `None` for one the hub does not serve.
pub type MediaPath = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// One publish, ready to send.
pub(crate) struct Message {
    id: String,
    headers: Vec<(&'static str, String)>,
    body: String,
}

pub struct Ntfy {
    settings: NtfySettings,
    endpoint: Url,
    hub_url: Option<String>,
    media: Option<MediaPath>,
    http: reqwest::Client,
}

impl Ntfy {
    /// `None` when ntfy is not set up (no server or no topic), or cannot be used.
    pub fn new(settings: NtfySettings, timeout: Duration) -> Option<Ntfy> {
        let server = settings.url.trim().trim_end_matches('/');
        let topic = settings.topic.trim();
        if server.is_empty() || topic.is_empty() {
            return None;
        }
        if !is_server_url(server) || !is_topic(topic) {
            tracing::warn!("ntfy is off: its server address or topic is not valid");
            return None;
        }
        let endpoint = Url::parse(&format!("{server}/{topic}")).ok()?;
        let hub_url = settings
            .hub_url
            .as_deref()
            .map(|u| u.trim().trim_end_matches('/'))
            .filter(|u| is_server_url(u))
            .map(str::to_owned);
        // A redirected POST would turn into a GET, or carry the message elsewhere.
        let http = reqwest::Client::builder()
            .timeout(timeout)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .ok()?;
        Some(Ntfy {
            settings,
            endpoint,
            hub_url,
            media: None,
            http,
        })
    }

    /// How a camera picture is served under the hub address.
    pub fn with_media(mut self, media: MediaPath) -> Ntfy {
        self.media = Some(media);
        self
    }

    /// What to publish for `alert`; `None` for a cancel or a kind that is switched off.
    pub(crate) fn message(&self, alert: &Alert) -> Option<Message> {
        let s = &self.settings;
        let wanted = match kind_of(alert) {
            Kind::Alarm => s.alarm,
            Kind::Camera => s.camera,
            Kind::Flow => s.flow,
            Kind::DeviceHealth => s.device_health,
        };
        if !wanted || alert.cancel {
            return None;
        }
        let mut headers = vec![
            ("X-Title", header_text(&cut(&alert.title, MAX_TITLE))),
            ("X-Priority", priority(alert).to_string()),
            ("X-Tags", tag(&alert.channel).to_owned()),
            ("X-Sequence-ID", sequence_id(&alert.id)),
        ];
        if let Some(hub) = &self.hub_url {
            headers.push(("X-Click", header_text(hub)));
            let picture = alert.image_url.as_deref();
            if let Some(path) = picture.and_then(|u| self.media.as_ref()?(u)) {
                headers.push(("X-Attach", header_text(&format!("{hub}{path}"))));
            }
        }
        Some(Message {
            id: alert.id.clone(),
            headers,
            body: cut(&alert.body, MAX_BODY),
        })
    }

    /// Publishes once. A failure is logged, without the address, topic or token.
    pub(crate) async fn send(&self, message: Message) {
        let mut request = self.http.post(self.endpoint.clone()).body(message.body);
        for (name, value) in message.headers {
            request = request.header(name, value);
        }
        if let Some(token) = self.settings.token.as_deref().filter(|t| !t.is_empty()) {
            request = request.bearer_auth(token);
        }
        match request.send().await {
            Ok(reply) if reply.status().is_success() => {
                tracing::debug!(id = %message.id, "ntfy notification sent");
            }
            Ok(reply) => tracing::warn!(
                id = %message.id,
                status = reply.status().as_u16(),
                "ntfy refused the notification"
            ),
            Err(error) => tracing::warn!(
                id = %message.id,
                error = %error.without_url(),
                "ntfy notification not sent"
            ),
        }
    }
}
