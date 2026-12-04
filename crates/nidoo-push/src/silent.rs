//! Silent commands: FCM data messages that the phone app acts on without showing anything (not
//! to be confused with a `silent` alert, which is shown without sound). They carry
//! `{"v": "1", "cmd": <name>}` and no alert fields, so the app never stores them as alerts.

use std::collections::BTreeMap;

/// A command the hub can send to the phones silently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SilentCommand {
    /// Take a fresh location fix and republish the `device_tracker` state.
    PresenceRefresh,
}

impl SilentCommand {
    /// The `cmd` value the app dispatches on.
    pub fn cmd(self) -> &'static str {
        match self {
            SilentCommand::PresenceRefresh => "presence_refresh",
        }
    }

    /// The FCM data map.
    pub fn data(self) -> BTreeMap<String, String> {
        BTreeMap::from([
            ("v".to_owned(), "1".to_owned()),
            ("cmd".to_owned(), self.cmd().to_owned()),
        ])
    }
}

/// What `PushService::send_silent` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SilentSend {
    /// Handed to FCM for this many phones.
    Sending(usize),
    /// No FCM transport: push sending is off.
    Off,
    /// The token map is not rebuilt yet after a (re)connect.
    Syncing,
    /// No phone is registered.
    NoTokens,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presence_refresh_payload() {
        let data = SilentCommand::PresenceRefresh.data();
        assert_eq!(
            serde_json::to_string(&data).unwrap(),
            r#"{"cmd":"presence_refresh","v":"1"}"#
        );
    }
}
