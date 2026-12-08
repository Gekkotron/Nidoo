//! Which clients still use the hub's broker login, and the state of a password change.

use serde::{Deserialize, Serialize};

/// `GET /api/v1/setup/broker`: the bundled broker's logins as the hub sees them. Never carries
/// a password.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrokerView {
    /// The broker is the bundled one and the hub is watching its connect log.
    pub bundled: bool,
    /// Unix seconds the hub started watching; `None` when it is not.
    pub watching_since: Option<i64>,
    /// At least one broker log line has reached the hub.
    pub log_seen: bool,
    /// Clients last seen connecting with the hub's login, newest first.
    pub shared: Vec<SharedClient>,
    /// The other broker logins the stack hands out, sorted.
    pub logins: Vec<String>,
    /// A hub password change waiting for the broker to accept it.
    pub rotation: Option<RotationView>,
}

/// A client last seen connecting with the hub's login.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SharedClient {
    pub client_id: String,
    pub address: String,
    /// Unix seconds of its latest connection.
    pub seen: i64,
}

/// A pending hub password change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RotationView {
    /// Unix seconds the change started.
    pub since: i64,
}
