//! Which clients connect to the broker, and as whom, read from Mosquitto's connect log lines.
//!
//! [`parse_connect`] turns one log line into a [`Connect`]; [`ClientLog`] keeps the latest login
//! seen per client id so the hub can list who still uses a given login.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Most client ids kept; past it the least recently seen one is dropped.
pub const CLIENTS_CAP: usize = 200;

/// A client connection announced in the broker log.
#[derive(Debug, Clone, PartialEq)]
pub struct Connect {
    pub client_id: String,
    /// Peer address without the port.
    pub address: String,
    pub user: Option<String>,
}

/// Parse a `New client connected from <addr> as <id> (<flags>, u'<user>').` line, with or
/// without the `<digits>: ` timestamp prefix. Any other line gives `None`.
pub fn parse_connect(line: &str) -> Option<Connect> {
    let line = line.trim();
    let line = match line.split_once(": ") {
        Some((prefix, rest))
            if !prefix.is_empty() && prefix.bytes().all(|b| b.is_ascii_digit()) =>
        {
            rest
        }
        _ => line,
    };
    let rest = line.strip_prefix("New client connected from ")?;
    let rest = rest.strip_suffix(").")?;
    let (address, rest) = rest.split_once(" as ")?;
    let (client_id, flags) = rest.rsplit_once(" (")?;
    if client_id.is_empty() {
        return None;
    }
    let user = flags
        .split_once("u'")
        .and_then(|(_, tail)| tail.strip_suffix('\'').map(str::to_owned));
    Some(Connect {
        client_id: client_id.to_owned(),
        address: strip_port(address).to_owned(),
        user,
    })
}

fn strip_port(address: &str) -> &str {
    if let Some(rest) = address.strip_prefix('[') {
        return rest.split_once("]:").map_or(address, |(host, _)| host);
    }
    match address.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') && port.bytes().all(|b| b.is_ascii_digit()) => {
            host
        }
        _ => address,
    }
}

/// The latest login and address seen for one client id.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Seen {
    pub user: Option<String>,
    pub address: String,
    pub seen: i64,
}

/// Clients seen on the broker since `since`, by client id.
#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ClientLog {
    pub since: i64,
    pub clients: BTreeMap<String, Seen>,
}

impl ClientLog {
    pub fn new(since: i64) -> ClientLog {
        ClientLog {
            since,
            clients: BTreeMap::new(),
        }
    }

    /// Note a connection at `now`, ignoring the client ids in `skip`. Returns true when the
    /// file must be saved: a new client id, or a changed user or address.
    pub fn record(&mut self, c: Connect, now: i64, skip: &[&str]) -> bool {
        if skip.contains(&c.client_id.as_str()) {
            return false;
        }
        let seen = Seen {
            user: c.user,
            address: c.address,
            seen: now,
        };
        let changed = match self.clients.get(&c.client_id) {
            Some(old) => old.user != seen.user || old.address != seen.address,
            None => true,
        };
        self.clients.insert(c.client_id, seen);
        if self.clients.len() > CLIENTS_CAP {
            let oldest = self
                .clients
                .iter()
                .min_by_key(|(_, s)| s.seen)
                .map(|(id, _)| id.clone());
            if let Some(id) = oldest {
                self.clients.remove(&id);
            }
        }
        changed
    }

    /// Clients whose latest user is `user`, newest first.
    pub fn on_login(&self, user: &str) -> Vec<(String, Seen)> {
        let mut found: Vec<(String, Seen)> = self
            .clients
            .iter()
            .filter(|(_, s)| s.user.as_deref() == Some(user))
            .map(|(id, s)| (id.clone(), s.clone()))
            .collect();
        found.sort_by_key(|a| std::cmp::Reverse(a.1.seen));
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connect(id: &str, user: Option<&str>) -> Connect {
        Connect {
            client_id: id.to_owned(),
            address: "10.0.0.2".to_owned(),
            user: user.map(str::to_owned),
        }
    }

    #[test]
    fn parses_a_line_with_the_timestamp_prefix() {
        let line = "1796579775: New client connected from 127.0.0.1:52518 as auto-0AFF80CB-F157-744E-11EC-2079E2B0CED8 (p2, c1, k60, u'nidoo').";
        let c = parse_connect(line).unwrap();
        assert_eq!(c.client_id, "auto-0AFF80CB-F157-744E-11EC-2079E2B0CED8");
        assert_eq!(c.address, "127.0.0.1");
        assert_eq!(c.user.as_deref(), Some("nidoo"));
    }

    #[test]
    fn parses_a_line_without_the_prefix() {
        let line =
            "New client connected from 192.168.1.61:51234 as water-heater (p2, c1, k15, u'nidoo').";
        let c = parse_connect(line).unwrap();
        assert_eq!(c.client_id, "water-heater");
        assert_eq!(c.address, "192.168.1.61");
        assert_eq!(c.user.as_deref(), Some("nidoo"));
    }

    #[test]
    fn parses_the_older_wording_without_the_protocol_flag() {
        let line = "New client connected from 10.0.0.9:5 as x (c1, k60, u'nidoo-z2m').";
        let c = parse_connect(line).unwrap();
        assert_eq!(c.client_id, "x");
        assert_eq!(c.user.as_deref(), Some("nidoo-z2m"));
    }

    #[test]
    fn an_id_with_spaces_and_parentheses_is_kept_whole() {
        let line =
            "New client connected from 10.0.0.2:1 as my client (x) v2 (p2, c1, k60, u'nidoo').";
        let c = parse_connect(line).unwrap();
        assert_eq!(c.client_id, "my client (x) v2");
        assert_eq!(c.user.as_deref(), Some("nidoo"));
    }

    #[test]
    fn a_line_without_a_username_has_no_user() {
        let c = parse_connect("New client connected from 10.0.0.2:1 as x (p2, c1, k60).").unwrap();
        assert_eq!(c.client_id, "x");
        assert_eq!(c.user, None);
    }

    #[test]
    fn an_ipv6_address_drops_brackets_and_port() {
        let c = parse_connect("New client connected from [::1]:5000 as x (p2, c1, k60, u'a').")
            .unwrap();
        assert_eq!(c.address, "::1");
    }

    #[test]
    fn other_lines_are_not_connects() {
        assert_eq!(
            parse_connect("Client auto-0AFF80CB-F157-744E-11EC-2079E2B0CED8 disconnected."),
            None
        );
        assert_eq!(
            parse_connect("1796579775: mosquitto version 2.0.22 starting"),
            None
        );
        assert_eq!(parse_connect(""), None);
    }

    #[test]
    fn an_unchanged_reconnect_needs_no_save() {
        let mut log = ClientLog::new(0);
        assert!(log.record(connect("a", Some("nidoo")), 10, &[]));
        assert!(!log.record(connect("a", Some("nidoo")), 20, &[]));
        assert_eq!(log.clients["a"].seen, 20);
    }

    #[test]
    fn a_changed_user_or_address_needs_a_save() {
        let mut log = ClientLog::new(0);
        log.record(connect("a", Some("nidoo")), 10, &[]);
        assert!(log.record(connect("a", Some("nidoo-z2m")), 20, &[]));
        let mut moved = connect("a", Some("nidoo-z2m"));
        moved.address = "10.0.0.3".to_owned();
        assert!(log.record(moved, 30, &[]));
    }

    #[test]
    fn skipped_ids_are_ignored() {
        let mut log = ClientLog::new(0);
        assert!(!log.record(connect("hub", Some("nidoo")), 10, &["hub", "hub-probe"]));
        assert!(log.clients.is_empty());
    }

    #[test]
    fn the_cap_drops_the_oldest_seen() {
        let mut log = ClientLog::new(0);
        for i in 0..CLIENTS_CAP {
            log.record(connect(&format!("c{i}"), None), 100 + i as i64, &[]);
        }
        log.record(connect("new", None), 1000, &[]);
        assert_eq!(log.clients.len(), CLIENTS_CAP);
        assert!(!log.clients.contains_key("c0"));
        assert!(log.clients.contains_key("new"));
    }

    #[test]
    fn on_login_lists_newest_first() {
        let mut log = ClientLog::new(0);
        log.record(connect("old", Some("nidoo")), 10, &[]);
        log.record(connect("new", Some("nidoo")), 30, &[]);
        log.record(connect("mid", Some("nidoo")), 20, &[]);
        log.record(connect("other", Some("nidoo-z2m")), 40, &[]);
        let ids: Vec<String> = log
            .on_login("nidoo")
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert_eq!(ids, ["new", "mid", "old"]);
    }
}
