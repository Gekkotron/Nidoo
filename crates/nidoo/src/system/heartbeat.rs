//! Heartbeat file: tells the next boot whether this run ended on purpose.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use nidoo_api::StopKind;
use serde::{Deserialize, Serialize};

use crate::setup::fs::write_private_atomic;

/// File name inside the data directory.
pub const FILE: &str = "system-heartbeat.json";

/// What the file holds: the last sign of life and, on a clean stop, when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heartbeat {
    pub heartbeat: u64,
    pub clean_stop: Option<u64>,
    /// Set when a core task ended and the hub is exiting to be restarted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_task: Option<FailedTask>,
}

/// A core task that ended: which one, why (cut to [`REASON_MAX`] characters) and when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedTask {
    pub task: String,
    pub reason: String,
    pub at: u64,
}

/// File name of the last task-failure push, inside the data directory.
pub const TASK_PUSH_FILE: &str = "system-task-push.json";

/// How long a task-failure push silences the next one for the same task, in seconds.
pub const TASK_PUSH_GAP: u64 = 3600;

/// The last task-failure push: which task and when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskPush {
    pub task: String,
    pub at: u64,
}

/// The last task-failure push. Missing or corrupt reads as none.
pub fn read_task_push(dir: &Path) -> Option<TaskPush> {
    let bytes = std::fs::read(dir.join(TASK_PUSH_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Remember that a task-failure push for `task` went out at `now`.
pub fn write_task_push(dir: &Path, task: &str, now: u64) -> io::Result<()> {
    let value = TaskPush {
        task: task.to_owned(),
        at: now,
    };
    let bytes = serde_json::to_vec(&value).map_err(io::Error::other)?;
    write_private_atomic(&dir.join(TASK_PUSH_FILE), &bytes)
}

/// Whether a task-failure push for `task` is due: not when the same task already got one in
/// the last [`TASK_PUSH_GAP`] seconds, so a restart loop does not push all night.
pub fn task_push_due(prev: Option<&TaskPush>, task: &str, now: u64) -> bool {
    match prev {
        Some(p) if p.task == task => now.saturating_sub(p.at) >= TASK_PUSH_GAP,
        _ => true,
    }
}

/// The longest failure reason kept in the file.
const REASON_MAX: usize = 200;

/// What the previous run left behind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Previous {
    None,
    Corrupt,
    Found(Heartbeat),
}

/// Read the previous run's file. Missing is `None`; unreadable or invalid is `Corrupt`.
pub fn read(dir: &Path) -> Previous {
    match std::fs::read(dir.join(FILE)) {
        Ok(bytes) => match serde_json::from_slice::<Heartbeat>(&bytes) {
            Ok(h) => Previous::Found(h),
            Err(_) => Previous::Corrupt,
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Previous::None,
        Err(_) => Previous::Corrupt,
    }
}

/// How the previous run ended and how long the hub was down (seconds, if known).
/// The third value is the failed task's name, for a task failure.
pub fn classify(prev: &Previous, boot: u64) -> (StopKind, Option<u64>, Option<String>) {
    match prev {
        Previous::None => (StopKind::First, Some(0), None),
        Previous::Corrupt => (StopKind::Unexpected, None, None),
        Previous::Found(h) => match (&h.failed_task, h.clean_stop) {
            (Some(f), _) => (
                StopKind::TaskFailed,
                Some(boot.saturating_sub(f.at)),
                Some(f.task.clone()),
            ),
            (None, Some(t)) => (StopKind::Clean, Some(boot.saturating_sub(t)), None),
            (None, None) => (
                StopKind::Unexpected,
                Some(boot.saturating_sub(h.heartbeat)),
                None,
            ),
        },
    }
}

/// The directories whose run wrote its clean-stop marker. Held while any heartbeat file is
/// written, so a heartbeat cannot land after (and erase) the marker: the signal listener and
/// the system task write from different threads.
static STOPPED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn stopped() -> MutexGuard<'static, Vec<PathBuf>> {
    STOPPED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn write(dir: &Path, value: &Heartbeat) -> io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    write_private_atomic(&dir.join(FILE), &bytes)
}

/// Record a sign of life (the run is still going). Once this process wrote the clean-stop
/// marker into `dir`, it does nothing.
pub fn write_heartbeat(dir: &Path, now: u64) -> io::Result<()> {
    let stopped = stopped();
    if stopped.iter().any(|d| d == dir) {
        return Ok(());
    }
    write(
        dir,
        &Heartbeat {
            heartbeat: now,
            clean_stop: None,
            failed_task: None,
        },
    )
}

/// Record a deliberate stop, keeping the previous heartbeat value. Later heartbeats of this
/// process into `dir` are skipped, so the marker stays. Without a heartbeat file (a first
/// start, setup mode) nothing is written: the next boot stays a first start.
pub fn write_clean_stop(dir: &Path, now: u64) -> io::Result<()> {
    let mut stopped = stopped();
    if !stopped.iter().any(|d| d == dir) {
        stopped.push(dir.to_path_buf());
    }
    let heartbeat = match read(dir) {
        Previous::None => return Ok(()),
        Previous::Found(h) => h.heartbeat,
        Previous::Corrupt => now,
    };
    write(
        dir,
        &Heartbeat {
            heartbeat,
            clean_stop: Some(now),
            failed_task: None,
        },
    )
}

/// Record that a core task ended, keeping the previous heartbeat value. Like a clean stop,
/// later heartbeats of this process into `dir` are skipped so the marker stays; unlike it,
/// a clean stop already written wins (a deliberate stop is never a failure). Without a
/// heartbeat file nothing is written.
pub fn write_task_failure(dir: &Path, now: u64, task: &str, reason: &str) -> io::Result<()> {
    let mut stopped = stopped();
    if stopped.iter().any(|d| d == dir) {
        return Ok(());
    }
    stopped.push(dir.to_path_buf());
    let heartbeat = match read(dir) {
        Previous::None => return Ok(()),
        Previous::Found(h) => h.heartbeat,
        Previous::Corrupt => now,
    };
    write(
        dir,
        &Heartbeat {
            heartbeat,
            clean_stop: None,
            failed_task: Some(FailedTask {
                task: task.to_owned(),
                reason: reason.chars().take(REASON_MAX).collect(),
                at: now,
            }),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(heartbeat: u64, clean_stop: Option<u64>) -> Previous {
        Previous::Found(Heartbeat {
            heartbeat,
            clean_stop,
            failed_task: None,
        })
    }

    #[test]
    fn first_boot_is_first() {
        assert_eq!(
            classify(&Previous::None, 500),
            (StopKind::First, Some(0), None)
        );
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path()), Previous::None);
    }

    #[test]
    fn clean_stop_counts_from_stop_time() {
        assert_eq!(
            classify(&found(90, Some(100)), 160),
            (StopKind::Clean, Some(60), None)
        );
    }

    #[test]
    fn missing_marker_is_unexpected() {
        assert_eq!(
            classify(&found(100, None), 400),
            (StopKind::Unexpected, Some(300), None)
        );
    }

    #[test]
    fn clock_backwards_saturates() {
        assert_eq!(
            classify(&found(500, None), 400),
            (StopKind::Unexpected, Some(0), None)
        );
    }

    #[test]
    fn corrupt_file_is_unexpected_unknown() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), b"{\"heart").unwrap();
        let prev = read(dir.path());
        assert_eq!(prev, Previous::Corrupt);
        assert_eq!(classify(&prev, 400), (StopKind::Unexpected, None, None));
    }

    #[test]
    fn heartbeat_then_clean_stop_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        write_heartbeat(dir.path(), 10).unwrap();
        assert_eq!(read(dir.path()), found(10, None));
        write_clean_stop(dir.path(), 20).unwrap();
        assert_eq!(read(dir.path()), found(10, Some(20)));
    }

    #[test]
    fn heartbeat_after_clean_stop_keeps_the_marker() {
        let dir = tempfile::tempdir().unwrap();
        write_heartbeat(dir.path(), 10).unwrap();
        write_clean_stop(dir.path(), 20).unwrap();
        write_heartbeat(dir.path(), 30).unwrap();
        assert_eq!(read(dir.path()), found(10, Some(20)));
    }

    #[test]
    fn clean_stop_without_a_heartbeat_writes_nothing() {
        // First start or setup mode: no run left a heartbeat, so the next boot stays "first".
        let dir = tempfile::tempdir().unwrap();
        write_clean_stop(dir.path(), 20).unwrap();
        assert_eq!(read(dir.path()), Previous::None);
        write_heartbeat(dir.path(), 30).unwrap();
        assert_eq!(read(dir.path()), Previous::None);
    }

    #[test]
    fn task_failure_is_classified_with_its_task() {
        let dir = tempfile::tempdir().unwrap();
        write_heartbeat(dir.path(), 100).unwrap();
        write_task_failure(dir.path(), 130, "flow engine", "boom").unwrap();
        assert_eq!(
            classify(&read(dir.path()), 160),
            (StopKind::TaskFailed, Some(30), Some("flow engine".into()))
        );
    }

    #[test]
    fn task_failure_after_clean_stop_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        write_heartbeat(dir.path(), 100).unwrap();
        write_clean_stop(dir.path(), 120).unwrap();
        write_task_failure(dir.path(), 130, "x", "y").unwrap();
        assert_eq!(classify(&read(dir.path()), 160).0, StopKind::Clean);
    }

    #[test]
    fn heartbeat_after_task_failure_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        write_heartbeat(dir.path(), 100).unwrap();
        write_task_failure(dir.path(), 130, "x", "y").unwrap();
        write_heartbeat(dir.path(), 200).unwrap();
        let Previous::Found(h) = read(dir.path()) else {
            panic!("no heartbeat file");
        };
        assert_eq!(h.heartbeat, 100);
        assert!(h.failed_task.is_some());
    }

    #[test]
    fn old_heartbeat_without_failed_task_parses() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE),
            br#"{"heartbeat":100,"clean_stop":null}"#,
        )
        .unwrap();
        assert_eq!(read(dir.path()), found(100, None));
    }

    #[test]
    fn reason_is_cut_to_200_chars() {
        let dir = tempfile::tempdir().unwrap();
        write_heartbeat(dir.path(), 100).unwrap();
        write_task_failure(dir.path(), 130, "x", &"é".repeat(500)).unwrap();
        let Previous::Found(h) = read(dir.path()) else {
            panic!("no heartbeat file");
        };
        assert_eq!(h.failed_task.unwrap().reason.chars().count(), 200);
    }

    #[test]
    fn task_push_is_due_without_a_previous_one() {
        assert!(task_push_due(None, "flow engine", 5_000));
    }

    #[test]
    fn task_push_waits_an_hour_for_the_same_task() {
        let prev = TaskPush {
            task: "flow engine".to_owned(),
            at: 1_000,
        };
        assert!(!task_push_due(Some(&prev), "flow engine", 1_000 + 3_599));
        assert!(task_push_due(Some(&prev), "flow engine", 1_000 + 3_600));
    }

    #[test]
    fn task_push_is_due_for_another_task() {
        let prev = TaskPush {
            task: "flow engine".to_owned(),
            at: 1_000,
        };
        assert!(task_push_due(Some(&prev), "alarm", 1_010));
    }

    #[test]
    fn task_push_file_round_trips_and_corrupt_reads_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_task_push(dir.path()), None);
        write_task_push(dir.path(), "alarm", 42).unwrap();
        assert_eq!(
            read_task_push(dir.path()),
            Some(TaskPush {
                task: "alarm".to_owned(),
                at: 42
            })
        );
        std::fs::write(dir.path().join(TASK_PUSH_FILE), b"{\"task").unwrap();
        assert_eq!(read_task_push(dir.path()), None);
    }
}
