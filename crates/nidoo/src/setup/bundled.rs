//! `bundled.json`: the credentials of the broker and database the compose file ships.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use std::io::Write;

use anyhow::Context;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

use super::HUB_FILE;
use super::fs::{write_private_atomic, write_private_atomic_as_dir_owner};

pub const BUNDLED_FILE: &str = "bundled.json";

#[derive(Clone, Serialize, Deserialize)]
pub struct Bundled {
    pub mqtt_user: String,
    pub mqtt_password: String,
    pub db_user: String,
    pub db_password: String,
    pub db_name: String,
    /// The phone app's broker login, which the setup QR carries. Missing in a `bundled.json`
    /// written before it existed; the next `init-bundled` adds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_mqtt_user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_mqtt_password: Option<String>,
    /// The other clients' broker logins ([`CLIENT_LOGINS`]), name → password. Empty in a
    /// `bundled.json` written before them; the next `init-bundled` adds them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub logins: BTreeMap<String, String>,
    /// The hub's next broker password while a change waits for the broker to reload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_mqtt_password: Option<String>,
    /// When that change started (unix seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_since: Option<i64>,
    /// Whether the ACL has had its `nidoo-app` section denied the flows prefix: done once by
    /// `init-bundled`, so a deny the user removes afterwards stays removed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub app_flows_denied: bool,
}

impl Bundled {
    /// The phone app's broker user and password, when both exist.
    pub fn app_login(&self) -> Option<(&str, &str)> {
        Some((
            self.app_mqtt_user.as_deref()?,
            self.app_mqtt_password.as_deref()?,
        ))
    }

    /// The password of one of the [`CLIENT_LOGINS`], when it exists.
    pub fn login(&self, name: &str) -> Option<&str> {
        self.logins.get(name).map(String::as_str)
    }
}

impl fmt::Debug for Bundled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Bundled")
            .field("mqtt_user", &self.mqtt_user)
            .field("mqtt_password", &"***")
            .field("db_user", &self.db_user)
            .field("db_password", &"***")
            .field("db_name", &self.db_name)
            .field("app_mqtt_user", &self.app_mqtt_user)
            .field(
                "app_mqtt_password",
                &self.app_mqtt_password.as_ref().map(|_| "***"),
            )
            .field("logins", &self.logins.keys().collect::<Vec<_>>())
            .field(
                "pending_mqtt_password",
                &self.pending_mqtt_password.as_ref().map(|_| "***"),
            )
            .field("pending_since", &self.pending_since)
            .field("app_flows_denied", &self.app_flows_denied)
            .finish()
    }
}

/// `None` when the file is missing or unreadable: the wizard then pre-fills nothing.
pub fn load(dir: &Path) -> Option<Bundled> {
    let text = std::fs::read_to_string(dir.join(BUNDLED_FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

/// The broker configuration shipped to the bundled Mosquitto; written once, then the user's.
const MOSQUITTO_CONF: &str = include_str!("../../assets/mosquitto.conf");
/// The broker ACL shipped next to it: one `user` section per login.
const MOSQUITTO_ACL: &str = include_str!("../../assets/mosquitto.acl");
/// The ACL #205 shipped: every login full access but the app's. An upgrade replaces it only
/// when it is unchanged and no login of the user's own relies on its `pattern readwrite #`.
const MOSQUITTO_ACL_V1: &str = include_str!("../../assets/mosquitto.acl.v1");
/// The line an upgrade appends to a `mosquitto.conf` that names no ACL file.
const ACL_FILE_LINE: &str = "acl_file /mosquitto/config/acl";
/// The line an upgrade appends to a `mosquitto.conf` that does not log to `$SYS/broker/log`.
const LOG_TOPIC_LINE: &str = "log_dest topic";
/// The rule an upgrade adds to an existing `nidoo-app` section: the app edits flows through the
/// hub's API, so whoever reads the setup QR cannot add a flow that sends commands.
const APP_FLOWS_DENY: &str = "topic deny nidoo/automation/#";
/// The phone app's broker user; `mosquitto.acl` names it.
pub const APP_MQTT_USER: &str = "nidoo-app";
/// The other clients' broker users, each with its own section in `mosquitto.acl`.
pub const CLIENT_LOGINS: [&str; 3] = ["nidoo-z2m", "nidoo-sound", "nidoo-frigate"];
/// Fixed user and database names of the bundled stack.
const BUNDLED_NAME: &str = "nidoo";
/// Mosquitto's PBKDF2 iteration count for `$7$` hashes.
const PBKDF2_ROUNDS: u32 = 101;
const SECRET_LEN: usize = 24;
const ALPHABET: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

/// What `init_bundled` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitOutcome {
    Created,
    Kept,
    /// An install from before some logins: they were added to `passwd`, `bundled.json` and the
    /// ACL. `app` when the phone app's login was among them.
    LoginsAdded {
        app: bool,
    },
    /// Every login was there, but the ACL's `nidoo-app` section got [`APP_FLOWS_DENY`].
    AclUpdated,
    HubConfigured,
    DatabaseWithoutCredentials,
}

/// A `passwd` line in Mosquitto's `$7$` format (PBKDF2-HMAC-SHA512, 101 rounds); the salt is
/// the raw 12 bytes, base64-encoded in the line.
pub fn mosquitto_password_line(user: &str, password: &str, salt: &[u8; 12]) -> String {
    let mut hash = [0u8; 64];
    pbkdf2::pbkdf2_hmac::<sha2::Sha512>(password.as_bytes(), salt, PBKDF2_ROUNDS, &mut hash);
    format!(
        "{user}:$7${PBKDF2_ROUNDS}${}${}",
        STANDARD.encode(salt),
        STANDARD.encode(hash)
    )
}

/// 24 random characters from `[A-Za-z0-9]`: safe in a URL.
pub fn random_secret() -> String {
    let mut out = String::with_capacity(SECRET_LEN);
    while out.len() < SECRET_LEN {
        let mut buf = [0u8; 32];
        getrandom::getrandom(&mut buf).expect("the OS random source");
        // 248 is the largest multiple of 62 that fits in a byte: higher values would bias.
        out.extend(
            buf.iter()
                .filter(|b| **b < 248)
                .map(|b| ALPHABET[usize::from(*b) % ALPHABET.len()] as char)
                .take(SECRET_LEN - out.len()),
        );
    }
    out
}

/// Creates the bundled broker and database credentials unless they, or a hub that does not
/// use them, already exist; adds the missing logins and their ACL sections to an install from
/// before them, and denies the app's login the flows once (see [`deny_app_flows`]).
/// `bundled.json` is written last: a run that stops earlier leaves it as it was, so the next
/// run starts over.
pub fn init_bundled(dir: &Path) -> anyhow::Result<InitOutcome> {
    if dir.join(BUNDLED_FILE).exists() {
        let Some(mut b) = load(dir) else {
            return Ok(InitOutcome::Kept);
        };
        // After the logins: their upgrade swaps an unchanged #205 ACL for the shipped one,
        // which already has the deny; this one would make it differ.
        let outcome = add_missing_logins(dir, &mut b)?;
        let acl_updated = deny_app_flows(dir, &mut b)?;
        return Ok(match outcome {
            InitOutcome::Kept if acl_updated => InitOutcome::AclUpdated,
            outcome => outcome,
        });
    }
    if dir.join(HUB_FILE).exists() {
        return Ok(InitOutcome::HubConfigured);
    }
    if dir.join("timescaledb/PG_VERSION").exists() {
        return Ok(InitOutcome::DatabaseWithoutCredentials);
    }
    let app_password = random_secret();
    let app_line = password_line(APP_MQTT_USER, &app_password)?;
    let logins: BTreeMap<String, String> = CLIENT_LOGINS
        .iter()
        .map(|name| ((*name).to_owned(), random_secret()))
        .collect();
    let mut passwd = String::new();
    let bundled = Bundled {
        mqtt_user: BUNDLED_NAME.into(),
        mqtt_password: random_secret(),
        db_user: BUNDLED_NAME.into(),
        db_password: random_secret(),
        db_name: BUNDLED_NAME.into(),
        app_mqtt_user: Some(APP_MQTT_USER.into()),
        app_mqtt_password: Some(app_password),
        logins,
        pending_mqtt_password: None,
        pending_since: None,
        app_flows_denied: true,
    };
    for line in [
        password_line(&bundled.mqtt_user, &bundled.mqtt_password)?,
        app_line,
    ] {
        passwd.push_str(&line);
        passwd.push('\n');
    }
    for name in CLIENT_LOGINS {
        passwd.push_str(&password_line(name, &bundled.logins[name])?);
        passwd.push('\n');
    }

    let config = dir.join("mosquitto/config");
    std::fs::create_dir_all(&config)?;
    let conf = config.join("mosquitto.conf");
    if !conf.exists() {
        std::fs::write(&conf, MOSQUITTO_CONF).context("writing mosquitto.conf")?;
    }
    write_acl(&config)?;
    write_private_atomic_as_dir_owner(&config.join("passwd"), passwd.as_bytes())
        .context("writing the broker password file")?;
    write_private_atomic(
        &dir.join("bundled/db-password"),
        bundled.db_password.as_bytes(),
    )
    .context("writing the database password file")?;
    std::fs::create_dir_all(dir.join("mosquitto/data"))?;
    std::fs::create_dir_all(dir.join("mosquitto/log"))?;
    write_bundled(dir, &bundled)?;
    Ok(InitOutcome::Created)
}

/// Adds the logins `bundled` lacks (the app's, then [`CLIENT_LOGINS`]) to `passwd` (every
/// other line kept, a stale line of an added login replaced), their sections to the ACL, and
/// `acl_file` and `log_dest topic` lines to a `mosquitto.conf` that lacks them. An install with
/// every login is left as it is.
fn add_missing_logins(dir: &Path, bundled: &mut Bundled) -> anyhow::Result<InitOutcome> {
    let mut added: Vec<(&str, String)> = Vec::new();
    let app = bundled.app_login().is_none();
    if app {
        let password = random_secret();
        bundled.app_mqtt_user = Some(APP_MQTT_USER.into());
        bundled.app_mqtt_password = Some(password.clone());
        added.push((APP_MQTT_USER, password));
    }
    for name in CLIENT_LOGINS {
        if bundled.login(name).is_none() {
            let password = random_secret();
            bundled.logins.insert(name.to_owned(), password.clone());
            added.push((name, password));
        }
    }
    if added.is_empty() {
        return Ok(InitOutcome::Kept);
    }
    let config = dir.join("mosquitto/config");
    std::fs::create_dir_all(&config)?;
    let passwd_path = config.join("passwd");
    let old = match std::fs::read_to_string(&passwd_path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).context("reading the broker password file"),
    };
    let names: Vec<&str> = added.iter().map(|(name, _)| *name).collect();
    let known = |user: &str| {
        user == bundled.mqtt_user || user == APP_MQTT_USER || CLIENT_LOGINS.contains(&user)
    };
    let own_login = old
        .lines()
        .filter_map(|l| l.split_once(':').map(|(user, _)| user))
        .any(|user| !user.is_empty() && !known(user));
    let mut passwd: String = old
        .lines()
        .filter(|l| {
            !l.is_empty()
                && !names
                    .iter()
                    .any(|n| l.split_once(':').map(|(u, _)| u) == Some(n))
        })
        .map(|l| format!("{l}\n"))
        .collect();
    for (name, password) in &added {
        passwd.push_str(&password_line(name, password)?);
        passwd.push('\n');
    }
    add_acl_sections(&config, &names, own_login)?;
    write_private_atomic_as_dir_owner(&passwd_path, passwd.as_bytes())
        .context("writing the broker password file")?;
    add_conf_lines(&config)?;
    write_bundled(dir, bundled)?;
    Ok(InitOutcome::LoginsAdded { app })
}

/// Adds [`APP_FLOWS_DENY`] to the ACL's `nidoo-app` section, once per install: the ACL from
/// before it (every bundled install since the app login) lets the setup QR's login write
/// flows. `bundled.json` remembers it is done, so a user who removes the line keeps it
/// removed. `true` when the ACL changed; the broker sees it at its next start or SIGHUP.
fn deny_app_flows(dir: &Path, bundled: &mut Bundled) -> anyhow::Result<bool> {
    if bundled.app_flows_denied {
        return Ok(false);
    }
    let path = dir.join("mosquitto/config/acl");
    let updated = match std::fs::read_to_string(&path) {
        Ok(text) => match with_app_flows_denied(&text) {
            Some(text) => {
                write_private_atomic_as_dir_owner(&path, text.as_bytes())
                    .context("writing the broker ACL")?;
                true
            }
            None => false,
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(e).context("reading the broker ACL"),
    };
    bundled.app_flows_denied = true;
    write_bundled(dir, bundled)?;
    Ok(updated)
}

/// `acl` with [`APP_FLOWS_DENY`] in its `nidoo-app` section: after its flow-label deny, where
/// the shipped file has it, else after its last `topic` line, else after the `user` line.
/// `None` when there is no such section or it already has the line.
fn with_app_flows_denied(acl: &str) -> Option<String> {
    let lines: Vec<&str> = acl.split_inclusive('\n').collect();
    fn words(l: &str) -> Vec<&str> {
        l.split_whitespace().collect()
    }
    let start = lines
        .iter()
        .position(|l| words(l).get(..2) == Some(&["user", APP_MQTT_USER][..]))?;
    let end = lines[start + 1..]
        .iter()
        .position(|l| words(l).first() == Some(&"user"))
        .map_or(lines.len(), |i| start + 1 + i);
    let section = &lines[start..end];
    let deny = words(APP_FLOWS_DENY);
    if section.iter().any(|l| words(l) == deny) {
        return None;
    }
    let after = section
        .iter()
        .position(|l| words(l) == ["topic", "deny", "nidoo/flow_labels"])
        .or_else(|| {
            section
                .iter()
                .rposition(|l| words(l).first() == Some(&"topic"))
        })
        .unwrap_or(0);
    let mut out = String::with_capacity(acl.len() + APP_FLOWS_DENY.len() + 2);
    for (i, line) in lines.iter().enumerate() {
        out.push_str(line);
        if i == start + after {
            if !line.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(APP_FLOWS_DENY);
            out.push('\n');
        }
    }
    Some(out)
}

/// The ACL after an upgrade that added `names`. A missing file counts as the #205 one, which
/// gave every login full access. That file, unchanged and with no login of the user's own
/// (`own_login`) relying on it, becomes the shipped one; any other file keeps its text and gets
/// the section of each added login it does not name, which changes nothing for the others.
fn add_acl_sections(config: &Path, names: &[&str], own_login: bool) -> anyhow::Result<()> {
    let path = config.join("acl");
    let current = match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e).context("reading the broker ACL"),
    };
    let base = current.as_deref().unwrap_or(MOSQUITTO_ACL_V1);
    let text = if base == MOSQUITTO_ACL_V1 && !own_login {
        MOSQUITTO_ACL.to_owned()
    } else {
        let mut text = base.to_owned();
        for name in names {
            if has_user_section(&text, name) {
                continue;
            }
            let Some(section) = acl_section(name) else {
                continue;
            };
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push('\n');
            text.push_str(section);
            text.push('\n');
        }
        text
    };
    if current.as_deref() == Some(text.as_str()) {
        return Ok(());
    }
    write_private_atomic_as_dir_owner(&path, text.as_bytes()).context("writing the broker ACL")
}

/// One login's section of the shipped ACL: its `user` line up to the next one, without the
/// trailing blank lines.
fn acl_section(name: &str) -> Option<&'static str> {
    let mut start = None;
    let mut offset = 0;
    for line in MOSQUITTO_ACL.split_inclusive('\n') {
        let is_user = line.trim_start().starts_with("user ");
        match start {
            None if is_user && line.split_whitespace().nth(1) == Some(name) => {
                start = Some(offset);
            }
            Some(s) if is_user => return Some(MOSQUITTO_ACL[s..offset].trim_end()),
            _ => {}
        }
        offset += line.len();
    }
    start.map(|s| MOSQUITTO_ACL[s..].trim_end())
}

/// Whether an ACL already has a `user <name>` line (a commented one does not count).
fn has_user_section(acl: &str, name: &str) -> bool {
    acl.lines().any(|l| {
        let mut words = l.split_whitespace();
        words.next() == Some("user") && words.next() == Some(name)
    })
}

/// Appends the `acl_file` and `log_dest topic` lines a `mosquitto.conf` lacks; writes the
/// shipped file when there is none.
fn add_conf_lines(config: &Path) -> anyhow::Result<()> {
    let conf = config.join("mosquitto.conf");
    let text = match std::fs::read_to_string(&conf) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return std::fs::write(&conf, MOSQUITTO_CONF).context("writing mosquitto.conf");
        }
        Err(e) => return Err(e).context("reading mosquitto.conf"),
    };
    let mut lines = Vec::new();
    if !has_acl_file(&text) {
        lines.push(ACL_FILE_LINE);
    }
    if !has_log_topic(&text) {
        lines.push(LOG_TOPIC_LINE);
    }
    if lines.is_empty() {
        return Ok(());
    }
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&conf)
        .context("opening mosquitto.conf")?;
    let newline = if text.is_empty() || text.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    write!(f, "{newline}").context("writing mosquitto.conf")?;
    for line in lines {
        writeln!(f, "{line}").context("writing mosquitto.conf")?;
    }
    Ok(())
}

/// Whether a `mosquitto.conf` already names an ACL file (a commented line does not count).
fn has_acl_file(conf: &str) -> bool {
    conf.lines()
        .any(|l| l.split_whitespace().next() == Some("acl_file"))
}

/// Whether a `mosquitto.conf` already logs to `$SYS/broker/log` (`log_dest topic`).
fn has_log_topic(conf: &str) -> bool {
    conf.lines().any(|l| {
        let mut words = l.split_whitespace();
        words.next() == Some("log_dest") && words.next() == Some("topic")
    })
}

/// The shipped ACL, unless an ACL file is already there: then it is the user's.
fn write_acl(config: &Path) -> anyhow::Result<()> {
    let path = config.join("acl");
    if path.exists() {
        return Ok(());
    }
    write_private_atomic_as_dir_owner(&path, MOSQUITTO_ACL.as_bytes())
        .context("writing the broker ACL")
}

/// The bundled broker's password file.
pub fn passwd_path(dir: &Path) -> PathBuf {
    dir.join("mosquitto/config/passwd")
}

/// Writes `user`'s line in the bundled broker's `passwd` with `password`, keeping every other
/// line. The broker reads the file again only when it reloads.
pub fn replace_passwd_line(dir: &Path, user: &str, password: &str) -> anyhow::Result<()> {
    let path = passwd_path(dir);
    let old = std::fs::read_to_string(&path).context("reading the broker password file")?;
    let mut passwd: String = old
        .lines()
        .filter(|l| !l.is_empty() && l.split_once(':').map(|(u, _)| u) != Some(user))
        .map(|l| format!("{l}\n"))
        .collect();
    passwd.push_str(&password_line(user, password)?);
    passwd.push('\n');
    write_private_atomic_as_dir_owner(&path, passwd.as_bytes())
        .context("writing the broker password file")
}

fn password_line(user: &str, password: &str) -> anyhow::Result<String> {
    let mut salt = [0u8; 12];
    getrandom::getrandom(&mut salt).context("reading random bytes")?;
    Ok(mosquitto_password_line(user, password, &salt))
}

pub fn write_bundled(dir: &Path, bundled: &Bundled) -> anyhow::Result<()> {
    write_private_atomic(
        &dir.join(BUNDLED_FILE),
        &serde_json::to_vec_pretty(bundled)?,
    )
    .context("writing bundled.json")
}

#[cfg(test)]
mod tests;
