//! The banner over the screen while the link to the hub is down. The sidebar pill says the same,
//! but on a phone the sidebar is a drawer, out of sight.

use leptos::prelude::*;
use nidoo_api::ConnectionStatus;

use crate::i18n::{Key, use_text};

/// Whether the banner shows: the link is down, or is being retaken after having been up. The very
/// first connect is not a loss: the page has only just opened.
pub fn banner_visible(status: &ConnectionStatus, seen_online: bool) -> bool {
    match status {
        ConnectionStatus::Online => false,
        ConnectionStatus::Connecting => seen_online,
        ConnectionStatus::Offline { .. } => true,
    }
}

#[component]
pub fn ConnectionBanner(#[prop(into)] visible: Signal<bool>) -> impl IntoView {
    let t = use_text();
    view! {
        // The live region stays in the page, so a screen reader announces the text as it appears.
        <div class="connection-banner" role="status" aria-live="polite" hidden=move || !visible.get()>
            {move || visible.get().then(|| t(Key::ConnectionLost))}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::banner_visible;
    use nidoo_api::ConnectionStatus::{Connecting, Offline, Online};

    #[test]
    fn first_connect_is_not_a_loss() {
        assert!(!banner_visible(&Connecting, false));
    }

    #[test]
    fn online_never_shows() {
        assert!(!banner_visible(&Online, true));
        assert!(!banner_visible(&Online, false));
    }

    #[test]
    fn reconnecting_after_being_up_shows() {
        assert!(banner_visible(&Connecting, true));
    }

    #[test]
    fn offline_always_shows() {
        let down = Offline {
            reason: "closed".into(),
        };
        assert!(banner_visible(&down, false));
        assert!(banner_visible(&down, true));
    }
}
