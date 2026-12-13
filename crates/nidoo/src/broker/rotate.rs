//! Changing the hub's own broker password: a new one goes into the broker's `passwd`, and the
//! hub adopts it (and restarts) once the broker, reloaded by the user, accepts it.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use crate::config::MqttConfig;
use crate::setup::bundled::{self, Bundled};
use crate::setup::{Mode, SetupCtx, Written, probe};

/// How often the watcher asks the broker whether it accepts the pending password.
const WATCH_INTERVAL: Duration = Duration::from_secs(10);

/// Start, cancel and adopt never interleave.
static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RotateError {
    NotBundled,
    AlreadyPending,
    NothingPending,
    NotRunning,
    /// A file could not be read or written; the text is for the log and holds no secret.
    Io(String),
}

impl RotateError {
    /// The fixed text the API returns.
    pub fn message(&self) -> &'static str {
        match self {
            RotateError::NotBundled => "the hub does not use the bundled broker's login",
            RotateError::AlreadyPending => "a password change is already waiting for the broker",
            RotateError::NothingPending => "no password change is waiting",
            RotateError::NotRunning => "the hub is not running",
            RotateError::Io(_) => "cannot write the broker files",
        }
    }
}

impl std::fmt::Display for RotateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for RotateError {}

fn io(e: impl std::fmt::Display) -> RotateError {
    RotateError::Io(e.to_string())
}

/// The bundled login and `hub.json`'s MQTT section, when the hub runs on that login and the
/// broker's password file exists.
async fn bundled_hub(ctx: &SetupCtx) -> Result<(Bundled, MqttConfig), RotateError> {
    let stored = bundled::load(&ctx.data_dir).ok_or(RotateError::NotBundled)?;
    let mqtt = ctx
        .file
        .lock()
        .await
        .mqtt
        .clone()
        .ok_or(RotateError::NotBundled)?;
    if mqtt.user.as_deref() != Some(stored.mqtt_user.as_str())
        || !bundled::passwd_path(&ctx.data_dir).exists()
    {
        return Err(RotateError::NotBundled);
    }
    Ok((stored, mqtt))
}

/// Puts a fresh password in the broker's `passwd` and records it as pending; `hub.json` is
/// untouched until the broker accepts it.
pub async fn start_rotation(ctx: &SetupCtx) -> Result<(), RotateError> {
    if ctx.mode != Mode::Run {
        return Err(RotateError::NotRunning);
    }
    let _guard = LOCK.lock().await;
    let (mut stored, _) = bundled_hub(ctx).await?;
    if stored.pending_mqtt_password.is_some() {
        return Err(RotateError::AlreadyPending);
    }
    let new = bundled::random_secret();
    bundled::replace_passwd_line(&ctx.data_dir, &stored.mqtt_user, &new).map_err(io)?;
    stored.pending_mqtt_password = Some(new);
    stored.pending_since = Some(crate::clock::now() as i64);
    bundled::write_bundled(&ctx.data_dir, &stored).map_err(io)
}

/// Puts the hub's current password back in `passwd` and forgets the pending one.
pub async fn cancel_rotation(ctx: &SetupCtx) -> Result<(), RotateError> {
    if ctx.mode != Mode::Run {
        return Err(RotateError::NotRunning);
    }
    let _guard = LOCK.lock().await;
    let (mut stored, mqtt) = bundled_hub(ctx).await?;
    if stored.pending_mqtt_password.is_none() {
        return Err(RotateError::NothingPending);
    }
    let current = mqtt.password.clone().unwrap_or_default();
    bundled::replace_passwd_line(&ctx.data_dir, &stored.mqtt_user, &current).map_err(io)?;
    stored.pending_mqtt_password = None;
    stored.pending_since = None;
    bundled::write_bundled(&ctx.data_dir, &stored).map_err(io)
}

/// Asks the broker, through `probe`, whether it accepts the pending password. `Ok(false)`:
/// nothing pending, or not accepted yet (nothing changed). `Ok(true)`: `hub.json` and
/// `bundled.json` hold it, the pending fields are cleared and the hub restarts.
///
/// `hub.json` is written first, `bundled.json` second. A crash between them leaves the hub
/// on the new password with `bundled.json` still pending that same password: the boot
/// watcher probes it, the broker accepts it, and the next call only finishes `bundled.json`
/// (the password in `hub.json` already matches, so no second restart).
pub async fn adopt_if_accepted<P, F>(ctx: &Arc<SetupCtx>, probe: P) -> Result<bool, RotateError>
where
    P: Fn(MqttConfig) -> F,
    F: Future<Output = bool>,
{
    let _guard = LOCK.lock().await;
    let Some(mut stored) = bundled::load(&ctx.data_dir) else {
        return Ok(false);
    };
    let Some(pending) = stored.pending_mqtt_password.clone() else {
        return Ok(false);
    };
    let mut cfg = ctx
        .file
        .lock()
        .await
        .mqtt
        .clone()
        .ok_or(RotateError::NotBundled)?;
    if cfg.user.as_deref() != Some(stored.mqtt_user.as_str()) {
        return Err(RotateError::NotBundled);
    }
    let already = cfg.password.as_deref() == Some(pending.as_str());
    cfg.password = Some(pending.clone());
    if !probe(cfg).await {
        return Ok(false);
    }
    if !already {
        match ctx.write_mqtt_password(&pending).await.map_err(io)? {
            Written::Saved => {}
            Written::Restarting => return Ok(false),
            Written::Refused(message) => return Err(RotateError::Io(message)),
        }
    }
    stored.mqtt_password = pending;
    stored.pending_mqtt_password = None;
    stored.pending_since = None;
    bundled::write_bundled(&ctx.data_dir, &stored).map_err(io)?;
    Ok(true)
}

/// Retries [`adopt_if_accepted`] every `every` until it adopts or nothing is pending.
pub fn spawn_watcher_with<P, F>(ctx: Arc<SetupCtx>, every: Duration, probe: P)
where
    P: Fn(MqttConfig) -> F + Send + Sync + 'static,
    F: Future<Output = bool> + Send + 'static,
{
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(every).await;
            match adopt_if_accepted(&ctx, &probe).await {
                Ok(true) => return,
                Ok(false) => {
                    let pending = bundled::load(&ctx.data_dir)
                        .is_some_and(|b| b.pending_mqtt_password.is_some());
                    if !pending {
                        return;
                    }
                }
                Err(e) => {
                    tracing::warn!(error = %e, "the broker password change is not adopted yet")
                }
            }
        }
    });
}

/// [`spawn_watcher_with`] on the real broker, every 10 seconds.
pub fn spawn_watcher(ctx: Arc<SetupCtx>) {
    spawn_watcher_with(ctx, WATCH_INTERVAL, |cfg| async move {
        probe::mqtt(&cfg).await.ok
    });
}

/// At boot: starts the watcher when a change is waiting and the hub runs on the bundled
/// login. Returns whether it did.
pub async fn resume_with<P, F>(ctx: &Arc<SetupCtx>, every: Duration, probe: P) -> bool
where
    P: Fn(MqttConfig) -> F + Send + Sync + 'static,
    F: Future<Output = bool> + Send + 'static,
{
    let Some(stored) = bundled::load(&ctx.data_dir) else {
        return false;
    };
    let on_bundled = ctx
        .file
        .lock()
        .await
        .mqtt
        .as_ref()
        .and_then(|m| m.user.clone())
        == Some(stored.mqtt_user.clone());
    if stored.pending_mqtt_password.is_none() || !on_bundled {
        return false;
    }
    spawn_watcher_with(Arc::clone(ctx), every, probe);
    true
}

/// [`resume_with`] on the real broker.
pub async fn resume_at_boot(ctx: &Arc<SetupCtx>) -> bool {
    resume_with(ctx, WATCH_INTERVAL, |cfg| async move {
        probe::mqtt(&cfg).await.ok
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::setup::sections::Sections;
    use crate::setup::{HubFile, RestartHook};

    fn setup(pending: Option<&str>) -> (tempfile::TempDir, Arc<SetupCtx>, Arc<AtomicUsize>) {
        let dir = tempfile::tempdir().unwrap();
        let b = Bundled {
            mqtt_user: "nidoo".to_owned(),
            mqtt_password: "hub-pw".to_owned(),
            db_user: "nidoo".to_owned(),
            db_password: "db".to_owned(),
            db_name: "nidoo".to_owned(),
            app_mqtt_user: None,
            app_mqtt_password: None,
            logins: Default::default(),
            pending_mqtt_password: pending.map(str::to_owned),
            pending_since: pending.map(|_| 5),
            app_flows_denied: false,
        };
        bundled::write_bundled(dir.path(), &b).unwrap();
        let passwd = bundled::passwd_path(dir.path());
        std::fs::create_dir_all(passwd.parent().unwrap()).unwrap();
        std::fs::write(&passwd, "nidoo:$7$old\nnidoo-app:$7$app\n").unwrap();
        let file = HubFile {
            mqtt: Some(MqttConfig {
                user: Some("nidoo".to_owned()),
                password: Some("hub-pw".to_owned()),
                ..MqttConfig::default()
            }),
            ..HubFile::default()
        };
        let restarts = Arc::new(AtomicUsize::new(0));
        let ctx = Arc::new(SetupCtx::new(
            dir.path().to_path_buf(),
            Mode::Run,
            file,
            None,
            Sections::default(),
            RestartHook::Record(Arc::clone(&restarts)),
        ));
        (dir, ctx, restarts)
    }

    #[tokio::test]
    async fn a_refusing_broker_changes_nothing() {
        let (dir, ctx, restarts) = setup(Some("next-pw"));
        let before = std::fs::read(dir.path().join("bundled.json")).unwrap();
        let adopted = adopt_if_accepted(&ctx, |_| async { false }).await;
        assert_eq!(adopted, Ok(false));
        assert_eq!(
            std::fs::read(dir.path().join("bundled.json")).unwrap(),
            before
        );
        assert_eq!(
            ctx.file
                .lock()
                .await
                .mqtt
                .as_ref()
                .unwrap()
                .password
                .as_deref(),
            Some("hub-pw")
        );
        assert_eq!(restarts.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn the_probe_gets_the_pending_password() {
        let (_dir, ctx, _) = setup(Some("next-pw"));
        let seen = Arc::new(std::sync::Mutex::new(None));
        let sink = Arc::clone(&seen);
        adopt_if_accepted(&ctx, move |cfg| {
            *sink.lock().unwrap() = cfg.password.clone();
            async { false }
        })
        .await
        .unwrap();
        assert_eq!(seen.lock().unwrap().as_deref(), Some("next-pw"));
    }

    #[tokio::test]
    async fn an_accepting_broker_is_adopted() {
        let (dir, ctx, restarts) = setup(Some("next-pw"));
        assert_eq!(adopt_if_accepted(&ctx, |_| async { true }).await, Ok(true));
        let hub: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.path().join("hub.json")).unwrap()).unwrap();
        assert_eq!(hub["mqtt"]["password"], "next-pw");
        let b = bundled::load(dir.path()).unwrap();
        assert_eq!(b.mqtt_password, "next-pw");
        assert!(b.pending_mqtt_password.is_none() && b.pending_since.is_none());
        assert_eq!(restarts.load(Ordering::SeqCst), 1);
        assert_eq!(adopt_if_accepted(&ctx, |_| async { true }).await, Ok(false));
    }

    #[tokio::test]
    async fn nothing_pending_is_not_adopted() {
        let (_dir, ctx, restarts) = setup(None);
        assert_eq!(adopt_if_accepted(&ctx, |_| async { true }).await, Ok(false));
        assert_eq!(restarts.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_crash_between_the_two_writes_is_finished_without_a_second_restart() {
        // hub.json already holds the pending password, bundled.json still lists it as pending.
        let (dir, ctx, restarts) = setup(Some("next-pw"));
        ctx.update_file(|f| f.mqtt.as_mut().unwrap().password = Some("next-pw".to_owned()))
            .await
            .unwrap();
        assert_eq!(adopt_if_accepted(&ctx, |_| async { true }).await, Ok(true));
        assert_eq!(restarts.load(Ordering::SeqCst), 0);
        let b = bundled::load(dir.path()).unwrap();
        assert_eq!(b.mqtt_password, "next-pw");
        assert!(b.pending_mqtt_password.is_none());
    }

    #[tokio::test]
    async fn boot_with_pending_starts_watcher() {
        let (dir, ctx, restarts) = setup(Some("next-pw"));
        assert!(resume_with(&ctx, Duration::from_millis(10), |_| async { true }).await);
        for _ in 0..200 {
            if restarts.load(Ordering::SeqCst) == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(restarts.load(Ordering::SeqCst), 1);
        assert_eq!(bundled::load(dir.path()).unwrap().mqtt_password, "next-pw");
    }

    #[tokio::test]
    async fn boot_without_pending_starts_nothing() {
        let (_dir, ctx, _) = setup(None);
        assert!(!resume_with(&ctx, Duration::from_millis(10), |_| async { true }).await);
    }

    #[tokio::test]
    async fn start_then_cancel_round_trips_the_passwd_line() {
        let (dir, ctx, _) = setup(None);
        start_rotation(&ctx).await.unwrap();
        assert_eq!(start_rotation(&ctx).await, Err(RotateError::AlreadyPending));
        let passwd = std::fs::read_to_string(bundled::passwd_path(dir.path())).unwrap();
        assert!(passwd.contains("nidoo-app:$7$app\n"));
        assert!(!passwd.contains("nidoo:$7$old"));
        cancel_rotation(&ctx).await.unwrap();
        assert_eq!(
            cancel_rotation(&ctx).await,
            Err(RotateError::NothingPending)
        );
        assert!(
            bundled::load(dir.path())
                .unwrap()
                .pending_mqtt_password
                .is_none()
        );
    }
}
