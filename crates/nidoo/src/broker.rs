//! The hub's view of the bundled broker: which clients still connect with the hub's own login,
//! read from Mosquitto's connect log lines, kept in `broker-clients.json`.

pub mod rotate;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use nidoo_api::{BrokerView, RotationView, SharedClient};
use nidoo_watchdog::clients::{ClientLog, parse_connect};

use crate::setup::bundled;
use crate::setup::fs::write_private_atomic;

const CLIENTS_FILE: &str = "broker-clients.json";

/// The connect-log tracker of the bundled broker.
pub struct BrokerClients {
    log: Mutex<ClientLog>,
    data_dir: PathBuf,
    hub_user: String,
    /// Every client id the hub itself connects with (see [`hub_client_ids`]).
    skip: Vec<String>,
    log_seen: AtomicBool,
}

/// The client ids the hub's own connections use, all on the hub's login: the main link, the
/// setup probe (`setup/probe.rs`) and the two backup readers (`backup/retained.rs`,
/// `backup/z2m.rs`). Named one by one: another client's id may start with the hub's
/// (`nidoo-sound` next to `nidoo`).
fn hub_client_ids(client_id: &str) -> Vec<String> {
    let mut ids = vec![client_id.to_owned()];
    ids.extend(
        ["probe", "backup", "z2m-backup"]
            .iter()
            .map(|suffix| format!("{client_id}-{suffix}")),
    );
    ids
}

impl BrokerClients {
    /// Reads `<data_dir>/broker-clients.json`; a missing or unreadable file starts a fresh log
    /// at `now`, saved at once.
    pub fn load(data_dir: &Path, hub_user: &str, client_id: &str, now: i64) -> BrokerClients {
        let stored = std::fs::read_to_string(data_dir.join(CLIENTS_FILE))
            .ok()
            .and_then(|text| serde_json::from_str::<ClientLog>(&text).ok());
        let fresh = stored.is_none();
        let tracker = BrokerClients {
            log: Mutex::new(stored.unwrap_or_else(|| ClientLog::new(now))),
            data_dir: data_dir.to_owned(),
            hub_user: hub_user.to_owned(),
            skip: hub_client_ids(client_id),
            log_seen: AtomicBool::new(false),
        };
        if fresh {
            tracker.save(&tracker.lock());
        }
        tracker
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ClientLog> {
        self.log
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn save(&self, log: &ClientLog) {
        let result = serde_json::to_vec(log)
            .map_err(std::io::Error::other)
            .and_then(|bytes| write_private_atomic(&self.data_dir.join(CLIENTS_FILE), &bytes));
        if let Err(e) = result {
            tracing::warn!(error = %e, "could not save the broker client log");
        }
    }

    /// One broker log line: noted as proof the log reaches the hub, then recorded when it is a
    /// connection of a client other than the hub itself.
    pub fn on_line(&self, line: &str) {
        self.log_seen.store(true, Ordering::Relaxed);
        let Some(connect) = parse_connect(line) else {
            return;
        };
        let now = crate::clock::now() as i64;
        let skip: Vec<&str> = self.skip.iter().map(String::as_str).collect();
        let mut log = self.lock();
        if log.record(connect, now, &skip) {
            self.save(&log);
        }
    }

    /// `(watching since, log seen, clients on the hub's login newest first)`.
    pub fn view_parts(&self) -> (i64, bool, Vec<SharedClient>) {
        let log = self.lock();
        let shared = log
            .on_login(&self.hub_user)
            .into_iter()
            // A file written before these ids were skipped may still hold them.
            .filter(|(client_id, _)| !self.skip.contains(client_id))
            .map(|(client_id, seen)| SharedClient {
                client_id,
                address: seen.address,
                seen: seen.seen,
            })
            .collect();
        (log.since, self.log_seen.load(Ordering::Relaxed), shared)
    }

    /// The whole `GET /api/v1/setup/broker` body; `bundled.json` is read afresh.
    pub fn view(&self) -> BrokerView {
        let (since, log_seen, shared) = self.view_parts();
        let stored = bundled::load(&self.data_dir);
        let mut logins: Vec<String> = Vec::new();
        let mut rotation = None;
        if let Some(b) = stored {
            logins.extend(b.app_mqtt_user.clone());
            logins.extend(b.logins.keys().cloned());
            logins.sort();
            rotation = b.pending_since.map(|since| RotationView { since });
        }
        BrokerView {
            bundled: true,
            watching_since: Some(since),
            log_seen,
            shared,
            logins,
            rotation,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HUB_LINE: &str =
        "1791743566: New client connected from 10.0.0.9:5000 as nidoo (p2, c1, k60, u'nidoo').";

    fn line(id: &str, user: &str) -> String {
        format!("New client connected from 10.0.0.2:4000 as {id} (p2, c1, k60, u'{user}').")
    }

    fn tracker(dir: &Path) -> BrokerClients {
        BrokerClients::load(dir, "nidoo", "nidoo", 100)
    }

    #[test]
    fn the_hubs_own_ids_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let t = tracker(dir.path());
        t.on_line(HUB_LINE);
        t.on_line(&line("nidoo-probe", "nidoo"));
        t.on_line(&line("nidoo-backup", "nidoo"));
        t.on_line(&line("nidoo-z2m-backup", "nidoo"));
        assert!(t.view_parts().2.is_empty());
        assert!(t.view_parts().1);
    }

    #[test]
    fn a_hub_id_recorded_by_an_older_build_is_not_listed() {
        let dir = tempfile::tempdir().unwrap();
        let stored = r#"{"since":5,"clients":{"nidoo-backup":{"user":"nidoo","address":"10.0.0.9","seen":6}}}"#;
        std::fs::write(dir.path().join(CLIENTS_FILE), stored).unwrap();
        let t = tracker(dir.path());
        assert_eq!(t.view_parts().0, 5);
        assert!(t.view_parts().2.is_empty());
    }

    #[test]
    fn another_client_whose_id_starts_with_the_hubs_is_listed() {
        let dir = tempfile::tempdir().unwrap();
        let t = tracker(dir.path());
        t.on_line(&line("nidoo-sound", "nidoo"));
        assert_eq!(t.view_parts().2.len(), 1);
    }

    #[test]
    fn another_id_on_the_hub_login_is_listed() {
        let dir = tempfile::tempdir().unwrap();
        let t = tracker(dir.path());
        t.on_line(&line("zigbee2mqtt", "nidoo"));
        let shared = t.view_parts().2;
        assert_eq!(shared.len(), 1);
        assert_eq!(shared[0].client_id, "zigbee2mqtt");
        assert_eq!(shared[0].address, "10.0.0.2");
    }

    #[test]
    fn the_same_id_on_its_own_login_drops_out() {
        let dir = tempfile::tempdir().unwrap();
        let t = tracker(dir.path());
        t.on_line(&line("zigbee2mqtt", "nidoo"));
        t.on_line(&line("zigbee2mqtt", "nidoo-z2m"));
        assert!(t.view_parts().2.is_empty());
    }

    #[test]
    fn a_non_connect_line_still_marks_the_log_seen() {
        let dir = tempfile::tempdir().unwrap();
        let t = tracker(dir.path());
        assert!(!t.view_parts().1);
        t.on_line("1791743566: Sending PINGRESP to x");
        assert!(t.view_parts().1);
    }

    #[test]
    fn the_file_survives_a_reload() {
        let dir = tempfile::tempdir().unwrap();
        let t = tracker(dir.path());
        t.on_line(&line("zigbee2mqtt", "nidoo"));
        let again = BrokerClients::load(dir.path(), "nidoo", "nidoo", 999);
        let (since, _, shared) = again.view_parts();
        assert_eq!(since, 100);
        assert_eq!(shared.len(), 1);
    }

    #[test]
    fn a_corrupt_file_starts_fresh_and_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(CLIENTS_FILE), "{nope").unwrap();
        let t = tracker(dir.path());
        assert_eq!(t.view_parts().0, 100);
        let text = std::fs::read_to_string(dir.path().join(CLIENTS_FILE)).unwrap();
        assert!(serde_json::from_str::<ClientLog>(&text).is_ok());
    }
}
