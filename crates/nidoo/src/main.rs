#![forbid(unsafe_code)]

use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use nidoo::cli::Cli;
use nidoo::config::{AclSource, Config, LogConfig};
use nidoo::history::History;
use nidoo::hub::Hub;
use nidoo::setup::boot::{Boot, resolve, spawn_location_lookup};
use nidoo::setup::bundled::{self, InitOutcome};
use nidoo::setup::{HubFile, SetupCtx, banner};
use nidoo::system::core::{CoreTask, wait_core};
use nidoo::system::heartbeat;
use nidoo::weather::open_meteo::Endpoints;
use nidoo::{clock, http, logging, mcp, mqtt};
use tokio::sync::{Notify, mpsc};

/// Publishes waiting for the MQTT task before the hub refuses new ones.
const PUBLISH_QUEUE: usize = 64;
/// Log lines waiting for the ACL watchdog.
const ACL_LINES: usize = 256;
/// How long the Disconnect packet gets to reach the wire before the task is dropped.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);
/// The core task that carries the MQTT link; the shutdown disconnects it first.
const MQTT_LINK: &str = "mqtt link";

/// Feeds the ACL watchdog from the Mosquitto log file when that is its source: the tail task and
/// the task that hands its lines to the hub.
fn spawn_acl_tail(cfg: &Config, hub: &Arc<Hub>) -> Vec<tokio::task::JoinHandle<()>> {
    let acl = &cfg.watchdog.acl;
    let (true, AclSource::File, Some(path)) = (acl.enabled, acl.source, acl.log_file.clone())
    else {
        return Vec::new();
    };
    tracing::info!(path = %path.display(), "watching the broker log for ACL denials");
    let (tx, mut rx) = mpsc::channel::<String>(ACL_LINES);
    let tail = nidoo_watchdog::tail(path, tx);
    let hub = Arc::clone(hub);
    let feed = tokio::spawn(async move {
        while let Some(line) = rx.recv().await {
            hub.on_acl_line(&line);
        }
    });
    vec![tail, feed]
}

/// The log settings, read before anything else so the boot itself can log: `hub.json` when it
/// exists, else the defaults, under the `NIDOO_LOG__*` overrides.
fn early_log_config(data_dir: &Path) -> LogConfig {
    // A broken file is reported by `resolve`.
    HubFile::load(data_dir)
        .unwrap_or_default()
        .unwrap_or_default()
        .with_bootstrap_env()
        .map(|f| f.log)
        .unwrap_or_default()
}

/// Registers the Ctrl-C and, on Unix, SIGTERM (what `docker stop` and systemd
/// send) handlers now; the returned future resolves when either fires.
fn shutdown_listener() -> std::io::Result<impl std::future::Future<Output = ()>> {
    #[cfg(unix)]
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    let mut ctrl_c = Box::pin(tokio::signal::ctrl_c());
    Ok(async move {
        #[cfg(unix)]
        tokio::select! {
            _ = &mut ctrl_c => {}
            _ = term.recv() => {}
        }
        #[cfg(not(unix))]
        let _ = ctrl_c.await;
    })
}

/// Stop request shared between the early signal listener and the final wait.
struct Stop {
    /// Set once startup is over; from then on the main task owns the shutdown.
    running: AtomicBool,
    requested: Notify,
}

/// Listen for Ctrl-C / SIGTERM from the very first moment. A signal that
/// arrives during startup writes the clean-stop marker and exits at once; a
/// later one wakes the main task, which shuts down in order.
fn listen_for_stop(data_dir: std::path::PathBuf) -> std::io::Result<Arc<Stop>> {
    let stop = Arc::new(Stop {
        running: AtomicBool::new(false),
        requested: Notify::new(),
    });
    let listener = shutdown_listener()?;
    let task_stop = Arc::clone(&stop);
    tokio::spawn(async move {
        listener.await;
        if task_stop.running.load(Ordering::SeqCst) {
            task_stop.requested.notify_one();
        } else {
            if let Err(e) = heartbeat::write_clean_stop(&data_dir, clock::now()) {
                eprintln!("could not write the clean-stop marker: {e}");
            }
            std::process::exit(0);
        }
    });
    Ok(stop)
}

impl Stop {
    /// Startup is done: wait for the stop request.
    async fn wait(&self) {
        self.running.store(true, Ordering::SeqCst);
        self.requested.notified().await;
    }
}

/// Setup mode: only HTTP, serving the setup API and the web UI.
async fn run_setup(ctx: Arc<SetupCtx>, stop: Arc<Stop>) -> anyhow::Result<ExitCode> {
    let http_cfg = ctx.file.lock().await.http.clone();
    tracing::info!("setup mode: the hub is not configured yet; MQTT and the engine are off");
    let finished = ctx.file.lock().await.finished;
    let http_task = http::serve(&http_cfg, http::setup_router(ctx)).await?;
    banner::log_banner(&http_cfg.bind, finished);
    stop.wait().await;
    tracing::info!("shutting down");
    http_task.abort();
    tracing::info!("stopped");
    Ok(ExitCode::SUCCESS)
}

/// Restore mode: like setup mode, only HTTP, until the restore is done or given up.
async fn run_restore(ctx: Arc<SetupCtx>, stop: Arc<Stop>) -> anyhow::Result<ExitCode> {
    let http_cfg = ctx.file.lock().await.http.clone();
    tracing::info!(
        "restore mode: waiting for a backup to be restored; MQTT and the engine are off"
    );
    let http_task = http::serve(&http_cfg, http::setup_router(ctx)).await?;
    banner::log_restore_banner(&http_cfg.bind);
    stop.wait().await;
    tracing::info!("shutting down");
    http_task.abort();
    tracing::info!("stopped");
    Ok(ExitCode::SUCCESS)
}

/// Repair mode: the settings fail validation. Like restore mode, only HTTP, until they are fixed.
async fn run_repair(ctx: Arc<SetupCtx>, stop: Arc<Stop>) -> anyhow::Result<ExitCode> {
    for p in &ctx.problems {
        tracing::error!(section = %p.section, "{}", p.message);
    }
    let http_cfg = ctx.file.lock().await.http.clone();
    tracing::error!("repair mode: the settings are invalid; MQTT and the engine are off");
    let http_task = http::serve(&http_cfg, http::setup_router(ctx)).await?;
    banner::log_repair_banner(&http_cfg.bind);
    stop.wait().await;
    tracing::info!("shutting down");
    http_task.abort();
    tracing::info!("stopped");
    Ok(ExitCode::SUCCESS)
}

fn main() -> anyhow::Result<ExitCode> {
    // Sets an environment variable: runs before any other thread exists.
    nidoo::assist::tts::limit_threads();
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(run())
}

async fn run() -> anyhow::Result<ExitCode> {
    let cli = Cli::parse_args();
    match cli {
        Cli::Run { data_dir } => {
            let stop = listen_for_stop(data_dir.clone())?;
            logging::init(&early_log_config(&data_dir));
            let (cfg, setup_ctx) = match resolve(&data_dir).await? {
                Boot::Setup(ctx) => return run_setup(ctx, stop).await,
                Boot::Restore(ctx) => return run_restore(ctx, stop).await,
                Boot::Repair(ctx) => return run_repair(ctx, stop).await,
                Boot::Run { cfg, ctx } => (*cfg, ctx),
            };
            cfg.validate_all()
                .map_err(|p| anyhow::anyhow!("invalid config:\n{}", nidoo::config::joined(&p)))?;
            // Nothing leaves the LAN while weather is off.
            if cfg.weather.enabled && setup_ctx.file.lock().await.pending_city.is_some() {
                spawn_location_lookup(Arc::clone(&setup_ctx), Endpoints::default());
            }
            tracing::info!(host = %cfg.mqtt.host, port = cfg.mqtt.port, "starting nidoo");

            let (publish_tx, publish_rx) = mpsc::channel(PUBLISH_QUEUE);
            let hub = Hub::new(&cfg, publish_tx);
            hub.set_tts(nidoo::assist::tts::Tts::start(
                nidoo::assist::tts::TtsConfig::for_data_dir(&data_dir),
            ));
            let stt = nidoo::assist::stt::Stt::start(data_dir.join("assist").join("stt"));
            hub.set_stt(Arc::clone(&stt));
            // Not core: speech input may turn itself off.
            {
                let hub = Arc::clone(&hub);
                tokio::spawn(async move {
                    if let Err(e) = nidoo::assist::stt::service::run_voice(hub, stt).await {
                        tracing::warn!("speech input is off: {e}");
                    }
                });
            }
            hub.set_setup(Arc::clone(&setup_ctx));
            // Before the broker link, so the first (re)connect already subscribes to its log.
            if let Some(stored) = nidoo::setup::bundled::load(&data_dir)
                && cfg.mqtt.user.as_deref() == Some(stored.mqtt_user.as_str())
            {
                hub.set_broker_clients(Arc::new(nidoo::broker::BrokerClients::load(
                    &data_dir,
                    &stored.mqtt_user,
                    &cfg.mqtt.client_id,
                    nidoo::clock::now() as i64,
                )));
                nidoo::broker::rotate::resume_at_boot(&setup_ctx).await;
            }
            let mut history_tasks = Vec::new();
            if cfg.history.enabled() {
                match History::start(&cfg.history, hub.zone()) {
                    Ok(history) => {
                        history_tasks = history.take_tasks();
                        hub.set_history(history);
                        // Not core: a one-shot pass at boot.
                        tokio::spawn(nidoo::history::restore::run(Arc::clone(&hub)));
                    }
                    Err(e) => tracing::warn!(
                        error = %e,
                        "history disabled: lazy pool could not be built; the house keeps running"
                    ),
                }
            }
            let engine = hub.start_engine();
            let climate = hub.start_climate();
            let alarm = hub.start_alarm();
            let network = hub.start_network();
            let push_retry = hub.push().spawn_retry_worker();
            let acl_tail = spawn_acl_tail(&cfg, &hub);
            let (link, link_task) = mqtt::start(
                cfg.mqtt.clone(),
                cfg.topics.clone(),
                Arc::clone(&hub),
                publish_rx,
            );
            let weather = hub.start_weather();
            let solar = hub.start_solar();
            let homeassistant = hub.start_homeassistant();
            let outage_watch = hub.start_outage_watch();
            let system = hub.start_system();
            // Not core: a push when devices need attention, off with the system switch.
            hub.start_health_watch();
            let supervisor = hub.start_supervisor();
            // Not core: one-shot migrations.
            tokio::spawn(nidoo::groups::migrate::spawn(Arc::clone(&hub)));
            tokio::spawn(nidoo::shutter_mark::spawn(Arc::clone(&hub)));
            // Not core either: it idles while the switch is off and a failure only hides the
            // "update available" note.
            hub.start_update_check();
            let finished = setup_ctx.file.lock().await.finished;
            let http_task =
                http::serve(&cfg.http, http::router(Arc::clone(&hub), setup_ctx)).await?;
            banner::log_banner(&cfg.http.bind, finished);

            let mut core = vec![
                CoreTask {
                    name: MQTT_LINK,
                    handle: link_task,
                },
                CoreTask {
                    name: "http server",
                    handle: http_task,
                },
                CoreTask {
                    name: "flow engine",
                    handle: engine,
                },
                CoreTask {
                    name: "alarm",
                    handle: alarm,
                },
                CoreTask {
                    name: "push retry",
                    handle: push_retry,
                },
            ];
            let optional = [
                ("climate", climate),
                ("network", network),
                ("weather", weather),
                ("solar", solar),
                ("home assistant", homeassistant),
                ("outage watch", outage_watch),
                ("system", system),
                ("supervisor", supervisor),
            ];
            for (name, handle) in optional {
                if let Some(handle) = handle {
                    core.push(CoreTask { name, handle });
                }
            }
            for handle in acl_tail {
                core.push(CoreTask {
                    name: "acl tail",
                    handle,
                });
            }
            core.extend(history_tasks);

            if let Some(failure) = wait_core(stop.wait(), &mut core).await {
                tracing::error!(
                    task = failure.task,
                    reason = %failure.reason,
                    "a core task ended; exiting so the hub restarts"
                );
                if let Err(e) = heartbeat::write_task_failure(
                    &data_dir,
                    clock::now(),
                    failure.task,
                    &failure.reason,
                ) {
                    tracing::warn!(error = %e, "could not record the task failure");
                }
                for task in &core {
                    task.handle.abort();
                }
                return Ok(ExitCode::FAILURE);
            }
            tracing::info!("shutting down");
            hub.mark_clean_stop();
            if let Some(link_task) = core.iter_mut().find(|t| t.name == MQTT_LINK) {
                let link_task = &mut link_task.handle;
                if link.disconnect() {
                    if tokio::time::timeout(SHUTDOWN_GRACE, &mut *link_task)
                        .await
                        .is_err()
                    {
                        tracing::warn!("the broker did not take the disconnect in time");
                        link_task.abort();
                    }
                } else {
                    link_task.abort();
                }
            }
            for task in &core {
                task.handle.abort();
            }
            tracing::info!("stopped");
            Ok(ExitCode::SUCCESS)
        }
        Cli::InitBundled { data_dir } => {
            logging::init(&LogConfig::default());
            match bundled::init_bundled(&data_dir)? {
                InitOutcome::Created => println!(
                    "bundled credentials created in {}",
                    data_dir.join(bundled::BUNDLED_FILE).display()
                ),
                InitOutcome::Kept => println!("bundled credentials already exist; nothing changed"),
                InitOutcome::LoginsAdded { app } => {
                    println!(
                        "added the broker logins {} and their ACL sections; their passwords \
                         are in {}. Reload Mosquitto with `docker compose kill -s HUP \
                         mosquitto`. Each client keeps working on the hub's login until you \
                         give it its own",
                        bundled::CLIENT_LOGINS.join(", "),
                        data_dir.join(bundled::BUNDLED_FILE).display()
                    );
                    if app {
                        println!(
                            "the phone app has its own login too ({}): scan the setup QR \
                             again on each phone",
                            bundled::APP_MQTT_USER
                        );
                    }
                }
                InitOutcome::AclUpdated => println!(
                    "denied the phone app's broker login ({}) the flows in {}. Reload \
                     Mosquitto with `docker compose kill -s HUP mosquitto`",
                    bundled::APP_MQTT_USER,
                    data_dir.join("mosquitto/config/acl").display()
                ),
                InitOutcome::HubConfigured => {
                    println!("this hub is already set up; no bundled credentials created")
                }
                InitOutcome::DatabaseWithoutCredentials => {
                    eprintln!(
                        "data/timescaledb already holds a database but data/bundled.json is gone; \
                         its password may still be in data/bundled/db-password; restore \
                         bundled.json or delete data/timescaledb to start over"
                    );
                    return Ok(ExitCode::from(1));
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        Cli::McpStdio { server, data_dir } => {
            let (log, load_err) = match HubFile::load(&data_dir) {
                Ok(file) => match file.unwrap_or_default().with_bootstrap_env() {
                    Ok(file) => (file.log, None),
                    Err(e) => (LogConfig::default(), Some(e.to_string())),
                },
                Err(e) => (LogConfig::default(), Some(e.to_string())),
            };
            logging::init(&log);
            if let Some(e) = load_err {
                tracing::warn!(error = %e, "ignoring invalid hub.json, using defaults for logging");
            }
            mcp::run_stdio_proxy(server).await?;
            Ok(ExitCode::SUCCESS)
        }
    }
}
