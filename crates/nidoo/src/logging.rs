use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use nidoo_api::{LogEntry, LogLevel};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::Layer;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

use crate::config::LogConfig;

/// The filter for `level` (a `[log] level`): an invalid level falls back to `info`. `rmcp` is
/// held at `info`, because its `debug` line for a received request prints the tool arguments,
/// which can carry a secret (a `set_settings` value).
fn filter_for_level(level: &str) -> EnvFilter {
    let base = EnvFilter::try_new(level).unwrap_or_else(|_| EnvFilter::new("info"));
    base.add_directive("rmcp=info".parse().expect("a valid directive"))
}

/// How many log lines the in-app viewer keeps.
pub const BUFFER_LINES: usize = 1000;

/// The last log lines, for the System page. A ring: the oldest line goes when it is full.
pub struct LogBuffer {
    cap: usize,
    lines: Mutex<VecDeque<LogEntry>>,
}

impl LogBuffer {
    pub fn new(cap: usize) -> Self {
        Self {
            cap,
            lines: Mutex::new(VecDeque::with_capacity(cap)),
        }
    }

    pub fn push(&self, entry: LogEntry) {
        let mut lines = self.lines.lock().unwrap_or_else(|e| e.into_inner());
        if lines.len() >= self.cap {
            lines.pop_front();
        }
        lines.push_back(entry);
    }

    /// The newest `limit` lines at `floor` or more severe, oldest first.
    pub fn recent(&self, floor: LogLevel, limit: usize) -> Vec<LogEntry> {
        let lines = self.lines.lock().unwrap_or_else(|e| e.into_inner());
        let mut out: Vec<_> = lines
            .iter()
            .rev()
            .filter(|e| e.level.passes(floor))
            .take(limit)
            .cloned()
            .collect();
        out.reverse();
        out
    }
}

/// The hub's buffer, set by [`init`].
static BUFFER: OnceLock<LogBuffer> = OnceLock::new();

/// The newest `limit` log lines at `floor` or more severe; empty before [`init`] ran.
pub fn recent(floor: LogLevel, limit: usize) -> Vec<LogEntry> {
    BUFFER
        .get()
        .map_or_else(Vec::new, |b| b.recent(floor, limit))
}

fn level_of(level: tracing::Level) -> LogLevel {
    match level {
        tracing::Level::ERROR => LogLevel::Error,
        tracing::Level::WARN => LogLevel::Warn,
        tracing::Level::INFO => LogLevel::Info,
        tracing::Level::DEBUG => LogLevel::Debug,
        tracing::Level::TRACE => LogLevel::Trace,
    }
}

/// Collects an event's message, then its other fields as ` key=value`.
#[derive(Default)]
struct Fields {
    message: String,
    rest: String,
}

impl tracing::field::Visit for Fields {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            let _ = write!(self.message, "{value:?}");
        } else {
            let _ = write!(self.rest, " {}={value:?}", field.name());
        }
    }

    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        if field.name() == "message" {
            self.message.push_str(value);
        } else {
            let _ = write!(self.rest, " {}={value}", field.name());
        }
    }
}

/// A layer that copies each event into the [`LogBuffer`].
struct BufferLayer(&'static LogBuffer);

impl<S: tracing::Subscriber> Layer<S> for BufferLayer {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        let mut fields = Fields::default();
        event.record(&mut fields);
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        self.0.push(LogEntry {
            at,
            level: level_of(*event.metadata().level()),
            target: event.metadata().target().to_owned(),
            message: format!("{}{}", fields.message, fields.rest),
        });
    }
}

/// Installs the global subscriber. `RUST_LOG` wins over `cfg.level` (the operator's explicit
/// choice, used as given). Output goes to stderr.
pub fn init(cfg: &LogConfig) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| filter_for_level(&cfg.level));
    let buffer = BUFFER.get_or_init(|| LogBuffer::new(BUFFER_LINES));
    // The buffer takes what the filter lets through, like stderr does.
    let out: Box<dyn Layer<tracing_subscriber::Registry> + Send + Sync> = if cfg.json {
        tracing_subscriber::fmt::layer()
            .json()
            .with_writer(std::io::stderr)
            .boxed()
    } else {
        tracing_subscriber::fmt::layer()
            .pretty()
            .with_writer(std::io::stderr)
            .boxed()
    };
    let _ = tracing_subscriber::registry()
        .with(out)
        .with(BufferLayer(buffer))
        .with(filter)
        .try_init();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    struct Seen(Arc<Mutex<Vec<String>>>);

    impl<S: tracing::Subscriber> Layer<S> for Seen {
        fn on_event(&self, e: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
            self.0
                .lock()
                .unwrap()
                .push(e.metadata().target().to_owned());
        }
    }

    /// The targets of the `debug` events (one per target) that get through `filter`.
    fn debug_targets(filter: EnvFilter) -> Vec<String> {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let subscriber =
            tracing_subscriber::registry().with(Seen(Arc::clone(&seen)).with_filter(filter));
        tracing::subscriber::with_default(subscriber, || {
            tracing::debug!(target: "rmcp", "received request");
            tracing::debug!(target: "rmcp::service", "received request");
            tracing::debug!(target: "nidoo", "own");
        });
        let all = seen.lock().unwrap();
        all.clone()
    }

    fn entry(level: LogLevel, message: &str) -> LogEntry {
        LogEntry {
            at: 0,
            level,
            target: "t".into(),
            message: message.into(),
        }
    }

    #[test]
    fn the_buffer_drops_its_oldest_line_when_full() {
        let b = LogBuffer::new(2);
        for m in ["a", "b", "c"] {
            b.push(entry(LogLevel::Info, m));
        }
        let got: Vec<_> = b
            .recent(LogLevel::Trace, 10)
            .into_iter()
            .map(|e| e.message)
            .collect();
        assert_eq!(got, ["b", "c"]);
    }

    #[test]
    fn recent_filters_by_level_and_keeps_the_newest_in_order() {
        let b = LogBuffer::new(10);
        b.push(entry(LogLevel::Info, "i1"));
        b.push(entry(LogLevel::Error, "e1"));
        b.push(entry(LogLevel::Warn, "w1"));
        b.push(entry(LogLevel::Error, "e2"));
        let msgs = |floor, n| -> Vec<String> {
            b.recent(floor, n).into_iter().map(|e| e.message).collect()
        };
        assert_eq!(msgs(LogLevel::Warn, 10), ["e1", "w1", "e2"]);
        assert_eq!(msgs(LogLevel::Error, 10), ["e1", "e2"]);
        assert_eq!(msgs(LogLevel::Info, 2), ["w1", "e2"]);
    }

    #[test]
    fn the_layer_records_message_and_fields() {
        let buffer: &'static LogBuffer = Box::leak(Box::new(LogBuffer::new(10)));
        let subscriber = tracing_subscriber::registry().with(BufferLayer(buffer));
        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!(topic = "a/b", "link lost");
        });
        let got = buffer.recent(LogLevel::Trace, 10);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].level, LogLevel::Warn);
        assert_eq!(got[0].message, "link lost topic=a/b");
    }

    #[test]
    fn debug_level_keeps_rmcp_at_info() {
        assert_eq!(debug_targets(filter_for_level("debug")), ["nidoo"]);
    }

    #[test]
    fn an_invalid_level_falls_back_to_info() {
        assert!(debug_targets(filter_for_level("%%%")).is_empty());
    }

    #[test]
    fn an_explicit_filter_is_left_alone() {
        // `RUST_LOG` is used as given, so an operator can still ask for rmcp debug.
        assert_eq!(debug_targets(EnvFilter::new("debug")).len(), 3);
    }
}
