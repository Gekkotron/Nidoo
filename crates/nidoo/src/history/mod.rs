//! Hub-side history: the Postgres pool and schema (`db`), the bounded writer task that
//! feeds it without blocking the ingest path (`writer`), and the hourly rollup task that
//! fills `history_hourly` (`rollup`). `restore` puts the last recorded value back on an entity
//! that has not spoken since boot.

pub mod climate;
pub mod cost;
pub mod db;
pub mod fields;
pub mod query;
pub mod restore;
pub mod rollup;
pub mod solar;
pub mod window;
pub mod writer;

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use chrono_tz::Tz;
use tokio::sync::mpsc;

use nidoo_core::history::Incoming;

use self::db::Db;
use crate::config::HistoryConfig;
use crate::system::core::CoreTask;

/// The channel the ingest path hands [`Incoming`]s to. The writer task drains it; a full
/// channel drops the state via `try_send` so `Hub::ingest` never blocks.
const CHANNEL_CAPACITY: usize = 4096;

/// Why a history read failed.
#[derive(Debug, thiserror::Error)]
pub enum HistoryError {
    #[error("history unavailable: {0}")]
    Unavailable(String),
    #[error("not recorded")]
    NotRecorded,
    #[error("bad request: {0}")]
    BadRequest(String),
    #[error("no grid meter")]
    NoGridMeter,
}

impl HistoryError {
    /// The wire code used in HTTP and MCP error bodies.
    pub fn code(&self) -> &'static str {
        match self {
            HistoryError::Unavailable(_) => "history_unavailable",
            HistoryError::NotRecorded => "not_recorded",
            HistoryError::BadRequest(_) => "bad_request",
            HistoryError::NoGridMeter => "no_grid_meter",
        }
    }
}

/// States dropped in one stretch, in unix seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DropBatch {
    pub count: u64,
    pub first_at: u64,
    pub last_at: u64,
}

#[derive(Default)]
struct DropLog {
    total: u64,
    last_at: Option<u64>,
    pending: Option<DropBatch>,
}

/// Shared history handle: the sender into the writer, the pool (`None` for test-only
/// instances), the house zone and the rollup watermark.
pub struct History {
    sender: mpsc::Sender<Incoming>,
    db: Option<Db>,
    zone: Tz,
    drop_count: AtomicU64,
    drops: Mutex<DropLog>,
    /// Lowest hour (in microseconds) whose rollup may now be stale. The rollup task reads
    /// this and resets it to `i64::MAX` after a successful pass.
    pub(crate) dirty_from: AtomicI64,
    /// The writer and rollup tasks, until [`History::take_tasks`] hands them out.
    tasks: Mutex<Vec<CoreTask>>,
}

impl History {
    /// Starts the writer and rollup tasks on a lazy pool. The pool connects on the first
    /// query, so the hub boots whether the database is up or not.
    pub fn start(cfg: &HistoryConfig, zone: Tz) -> Result<Arc<Self>, sqlx::Error> {
        let db = Db::connect_lazy(&cfg.url)?;
        let (tx, rx) = mpsc::channel(CHANNEL_CAPACITY);
        let history = Arc::new(Self {
            sender: tx,
            db: Some(db.clone()),
            zone,
            drop_count: AtomicU64::new(0),
            drops: Mutex::new(DropLog::default()),
            dirty_from: AtomicI64::new(i64::MAX),
            tasks: Mutex::new(Vec::new()),
        });
        // The writer and the rollup run on the background pool: a slow page or MCP read on
        // the read pool never holds the connection they need.
        let writer = tokio::spawn(writer::run(
            db.background(),
            history.clone(),
            rx,
            cfg.buffer_rows,
        ));
        let rollup = tokio::spawn(rollup::run(db.background(), history.clone()));
        *history.tasks.lock().unwrap_or_else(|e| e.into_inner()) = vec![
            CoreTask {
                name: "history writer",
                handle: writer,
            },
            CoreTask {
                name: "history rollup",
                handle: rollup,
            },
        ];
        Ok(history)
    }

    /// Hands out the writer and rollup tasks so the caller can watch them. The first call
    /// gets both; later calls, and instances built without tasks, get none.
    pub fn take_tasks(&self) -> Vec<CoreTask> {
        std::mem::take(&mut *self.tasks.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Builds a History wrapping an existing [`Db`] with no spawned tasks — the caller
    /// drives the recorder loop. Mostly used by tests on a per-test database.
    #[doc(hidden)]
    pub fn with_db(db: Db, zone: Tz) -> Arc<Self> {
        let (tx, _rx) = mpsc::channel(16);
        Arc::new(Self {
            sender: tx,
            db: Some(db),
            zone,
            drop_count: AtomicU64::new(0),
            drops: Mutex::new(DropLog::default()),
            dirty_from: AtomicI64::new(i64::MAX),
            tasks: Mutex::new(Vec::new()),
        })
    }

    /// Starts just the writer task against the given config, returning the handle so a
    /// test can observe whether the writer survives a database that is down at boot.
    #[doc(hidden)]
    pub fn spawn_writer_for_tests(
        cfg: &HistoryConfig,
        zone: Tz,
    ) -> Result<(Arc<Self>, tokio::task::JoinHandle<()>), sqlx::Error> {
        let db = Db::connect_lazy(&cfg.url)?;
        let (tx, rx) = mpsc::channel(CHANNEL_CAPACITY);
        let history = Arc::new(Self {
            sender: tx,
            db: Some(db.clone()),
            zone,
            drop_count: AtomicU64::new(0),
            drops: Mutex::new(DropLog::default()),
            dirty_from: AtomicI64::new(i64::MAX),
            tasks: Mutex::new(Vec::new()),
        });
        let handle = tokio::spawn(writer::run(
            db.background(),
            history.clone(),
            rx,
            cfg.buffer_rows,
        ));
        Ok((history, handle))
    }

    /// Builds a History backed by nothing but a channel of `capacity`, for tests.
    pub fn detached(capacity: usize, zone: Tz) -> (Arc<Self>, mpsc::Receiver<Incoming>) {
        let (tx, rx) = mpsc::channel(capacity.max(1));
        let h = Arc::new(Self {
            sender: tx,
            db: None,
            zone,
            drop_count: AtomicU64::new(0),
            drops: Mutex::new(DropLog::default()),
            dirty_from: AtomicI64::new(i64::MAX),
            tasks: Mutex::new(Vec::new()),
        });
        (h, rx)
    }

    /// Hands an incoming state to the writer. Never blocks; a full channel drops it and
    /// counts the drop. The first drop of each outage logs a warning; the next success
    /// logs a short "resumed" line.
    pub fn offer(&self, incoming: Incoming) {
        match self.sender.try_send(incoming) {
            Ok(()) => {
                let prior = self.drop_count.swap(0, Ordering::Relaxed);
                if prior > 0 {
                    tracing::info!(dropped = prior, "history writer resumed");
                }
            }
            Err(_) => {
                self.note_drop(crate::clock::now());
                let n = self.drop_count.fetch_add(1, Ordering::Relaxed);
                if n == 0 {
                    tracing::warn!("history channel full; dropping incoming state(s)");
                }
            }
        }
    }

    /// Counts one dropped state at `now`, in the total and in the pending batch.
    pub fn note_drop(&self, now: u64) {
        let mut log = self.drops.lock().unwrap_or_else(|e| e.into_inner());
        log.total += 1;
        log.last_at = Some(now);
        let batch = log.pending.get_or_insert(DropBatch {
            count: 0,
            first_at: now,
            last_at: now,
        });
        batch.count += 1;
        batch.last_at = now;
    }

    /// States dropped since boot.
    pub fn dropped_total(&self) -> u64 {
        self.drops.lock().unwrap_or_else(|e| e.into_inner()).total
    }

    /// When a state was last dropped.
    pub fn last_drop_at(&self) -> Option<u64> {
        self.drops.lock().unwrap_or_else(|e| e.into_inner()).last_at
    }

    /// Returns and clears the drops noted since the last call.
    pub fn take_drops(&self) -> Option<DropBatch> {
        self.drops
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending
            .take()
    }

    pub fn db(&self) -> Result<&Db, HistoryError> {
        self.db
            .as_ref()
            .ok_or_else(|| HistoryError::Unavailable("history not configured".into()))
    }

    pub fn zone(&self) -> Tz {
        self.zone
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nidoo_core::model::{Availability, EntityState, StateValue};

    fn incoming(id: &str) -> Incoming {
        Incoming {
            at: 1_000_000,
            id: id.into(),
            state: EntityState {
                value: StateValue::OnOff(true),
                attributes: serde_json::Map::new(),
                availability: Availability::Online,
                last_update: Some(1),
            },
            num: None,
        }
    }

    #[tokio::test]
    async fn channel_drops_are_counted_and_taken() {
        let (h, _rx) = History::detached(1, chrono_tz::Europe::Paris);
        h.offer(incoming("a")); // fills the channel
        h.offer(incoming("b")); // dropped
        h.offer(incoming("c")); // dropped
        assert_eq!(h.dropped_total(), 2);
        let batch = h.take_drops().unwrap();
        assert_eq!(batch.count, 2);
        assert!(h.take_drops().is_none());
        assert_eq!(h.dropped_total(), 2);
    }
}
