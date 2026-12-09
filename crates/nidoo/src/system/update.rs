//! The release check: asks GitHub for the newest Nidoo release, so Settings → About can say an
//! update is out. On by default; while the switch is off nothing leaves the LAN.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use nidoo_api::ReleaseView;
use serde::Deserialize;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::clock;
use crate::hub::{Hub, HubError};
use crate::setup::store;

/// GitHub's newest non-draft, non-prerelease release of Nidoo. Releases are created only once
/// both images are published, so a release here can be pulled.
pub const LATEST_RELEASE_URL: &str = "https://api.github.com/repos/Gekkotron/Nidoo/releases/latest";

/// The wait before the first check, so a restart loop never hammers GitHub.
pub const FIRST_CHECK: Duration = Duration::from_secs(60);

/// The wait between two checks. GitHub allows 60 unauthenticated requests an hour per address.
pub const CHECK_PERIOD: Duration = Duration::from_secs(6 * 60 * 60);

/// Where the check asks; tests point it at a stub.
#[derive(Clone, Debug)]
pub struct Endpoints {
    pub latest_release: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Endpoints {
            latest_release: LATEST_RELEASE_URL.to_owned(),
        }
    }
}

/// What the last check found.
#[derive(Clone, Debug, Default, PartialEq)]
struct Found {
    latest: Option<String>,
    url: Option<String>,
    checked_at: Option<u64>,
    error: Option<String>,
}

/// The switch, the last result and the wake-up a switch-on sends to the task.
#[derive(Debug)]
pub struct ReleaseCheck {
    enabled: AtomicBool,
    found: Mutex<Found>,
    wake: Notify,
}

impl ReleaseCheck {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled: AtomicBool::new(enabled),
            found: Mutex::new(Found::default()),
            wake: Notify::new(),
        }
    }

    fn found(&self) -> MutexGuard<'_, Found> {
        self.found
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    /// Flips the switch; turning it on wakes the task for a check now.
    fn set_enabled(&self, enabled: bool) {
        let was = self.enabled.swap(enabled, Ordering::Relaxed);
        if enabled && !was {
            self.wake.notify_one();
        }
    }

    fn view(&self, current: &str) -> ReleaseView {
        let enabled = self.enabled();
        let found = self.found().clone();
        let available = enabled
            && found
                .latest
                .as_deref()
                .is_some_and(|latest| is_newer(current, latest));
        ReleaseView {
            current: current.to_owned(),
            enabled,
            latest: found.latest,
            available,
            url: found.url,
            checked_at: found.checked_at,
            error: found.error,
        }
    }
}

/// `major.minor.patch` of a version or tag, with or without a leading `v`; `None` for anything
/// else (a pre-release, a branch name).
fn parse(version: &str) -> Option<(u64, u64, u64)> {
    let mut parts = version.strip_prefix('v').unwrap_or(version).split('.');
    let mut next = || parts.next()?.parse::<u64>().ok();
    let triple = (next()?, next()?, next()?);
    parts.next().is_none().then_some(triple)
}

/// Whether `latest` is a newer release than `current`. A tag that does not parse is never newer.
pub fn is_newer(current: &str, latest: &str) -> bool {
    match (parse(current), parse(latest)) {
        (Some(current), Some(latest)) => latest > current,
        _ => false,
    }
}

/// The part of GitHub's release object the check reads.
#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
}

/// An HTTP client for GitHub: 5 s to connect, 15 s in all.
fn client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        .user_agent(concat!("nidoo/", env!("CARGO_PKG_VERSION")))
        .build()
}

/// Asks for the newest release: its version without the `v`, and its page.
async fn fetch(client: &reqwest::Client, url: &str) -> Result<(String, String), String> {
    let response = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("GitHub answered {status}"));
    }
    let release: Release = response
        .json()
        .await
        .map_err(|e| format!("GitHub's answer was not understood: {}", e.without_url()))?;
    let version = release
        .tag_name
        .strip_prefix('v')
        .unwrap_or(&release.tag_name)
        .to_owned();
    Ok((version, release.html_url))
}

impl Hub {
    /// Whether the release check is on.
    pub fn update_check(&self) -> bool {
        self.release.enabled()
    }

    /// The version this hub runs and what the last check found.
    pub fn release_view(&self) -> ReleaseView {
        self.release.view(env!("CARGO_PKG_VERSION"))
    }

    /// Turns the release check on or off and stores it, without restarting the hub; turning
    /// it on checks right away. Errors as [`Hub::set_system_notify`]: nothing changes when the
    /// setting cannot be saved.
    pub async fn set_update_check(&self, enabled: bool) -> Result<ReleaseView, HubError> {
        let unavailable = |why: &str| HubError::Publish(format!("settings unavailable: {why}"));
        let ctx = self
            .setup
            .get()
            .ok_or_else(|| unavailable("no setup context"))?;
        store::save_live(ctx, "system", |s| s.system.update_check = enabled)
            .await
            .map_err(unavailable)?;
        self.release.set_enabled(enabled);
        Ok(self.release_view())
    }

    /// Starts the release check against GitHub: first after [`FIRST_CHECK`], then every
    /// [`CHECK_PERIOD`]. The task runs while the switch is off, idle, so turning it on needs
    /// no restart.
    pub fn start_update_check(self: &Arc<Self>) -> JoinHandle<()> {
        spawn_with(self, Endpoints::default(), FIRST_CHECK, CHECK_PERIOD)
    }

    async fn check_release(&self, client: &reqwest::Client, endpoints: &Endpoints) {
        let result = fetch(client, &endpoints.latest_release).await;
        let mut found = self.release.found();
        found.checked_at = Some(clock::now());
        match result {
            Ok((latest, url)) => {
                found.latest = Some(latest);
                found.url = Some(url);
                found.error = None;
            }
            Err(error) => {
                tracing::debug!(%error, "release check failed");
                found.error = Some(error);
            }
        }
    }
}

/// Spawns the check against `endpoints`, first after `first`, then every `period` or as soon
/// as the switch is turned on.
pub fn spawn_with(
    hub: &Arc<Hub>,
    endpoints: Endpoints,
    first: Duration,
    period: Duration,
) -> JoinHandle<()> {
    let hub = Arc::clone(hub);
    tokio::spawn(async move {
        let client = match client() {
            Ok(client) => client,
            Err(e) => {
                tracing::error!(error = %e, "release check: cannot build the HTTP client");
                return;
            }
        };
        let mut wait = first;
        loop {
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                () = hub.release.wake.notified() => {}
            }
            if hub.update_check() {
                hub.check_release(&client, &endpoints).await;
            }
            wait = period;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_compares_numbers_not_text() {
        assert!(is_newer("0.1.25", "v0.1.26"));
        assert!(is_newer("0.1.25", "0.2.0"));
        assert!(is_newer("0.1.25", "1.0.0"));
        assert!(is_newer("0.1.9", "0.1.10"));
        assert!(!is_newer("0.1.25", "v0.1.25"));
        assert!(!is_newer("0.1.26", "0.1.25"));
        assert!(!is_newer("0.1.10", "0.1.9"));
    }

    #[test]
    fn a_tag_that_is_not_a_release_is_never_newer() {
        assert!(!is_newer("0.1.25", "v0.2.0-rc1"));
        assert!(!is_newer("0.1.25", "nightly"));
        assert!(!is_newer("0.1.25", "1.2"));
        assert!(!is_newer("0.1.25", "1.2.3.4"));
        assert!(!is_newer("dev", "1.0.0"));
    }

    #[test]
    fn the_check_is_on_by_default() {
        assert!(crate::config::Config::default().system.update_check);
        assert!(crate::setup::sections::SystemSection::default().update_check);
        // A row stored before the switch existed reads as on.
        let stored: crate::setup::sections::SystemSection =
            serde_json::from_value(serde_json::json!({"notify": true})).unwrap();
        assert!(stored.notify);
        assert!(stored.update_check);
    }

    fn with_newer(check: &ReleaseCheck) {
        *check.found() = Found {
            latest: Some("9.0.0".into()),
            url: Some("https://example.test/r".into()),
            checked_at: Some(1),
            error: None,
        };
    }

    #[test]
    fn a_known_update_is_hidden_while_the_check_is_off() {
        let check = ReleaseCheck::new(true);
        with_newer(&check);
        assert!(check.view("0.1.25").available);
        check.set_enabled(false);
        let view = check.view("0.1.25");
        assert!(!view.enabled);
        assert!(!view.available);
        assert_eq!(view.latest.as_deref(), Some("9.0.0"));
    }

    #[tokio::test]
    async fn turning_the_check_on_wakes_the_task() {
        let check = ReleaseCheck::new(false);
        check.set_enabled(true);
        tokio::time::timeout(Duration::from_secs(1), check.wake.notified())
            .await
            .expect("woken");
        // Already on: no second wake-up.
        check.set_enabled(true);
        assert!(
            tokio::time::timeout(Duration::from_millis(50), check.wake.notified())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn switching_without_a_setup_context_is_unavailable() {
        let (tx, _rx) = tokio::sync::mpsc::channel(8);
        let hub = Hub::new(&crate::config::Config::default(), tx);
        let err = hub.set_update_check(false).await.unwrap_err();
        // `Publish` is the variant the HTTP layer answers with 503.
        assert!(matches!(err, HubError::Publish(_)), "{err:?}");
        assert!(hub.update_check());
    }
}
