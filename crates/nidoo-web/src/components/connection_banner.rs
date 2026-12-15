//! The banner over the screen while the link to the hub is down. The sidebar pill says the same,
//! but on a phone the sidebar is a drawer, out of sight.

use leptos::prelude::*;
use nidoo_api::ConnectionStatus;

use crate::i18n::{Key, use_text};

/// Whether the banner shows: the link is down, or is being retaken. Only the very first connect is
/// not a loss: the page has only just opened. `first_connect_settled` turns true once the link has
/// left that first `Connecting`, up or down, so a retry after a failed first connect still shows.
pub fn banner_visible(status: &ConnectionStatus, first_connect_settled: bool) -> bool {
    match status {
        ConnectionStatus::Online => false,
        ConnectionStatus::Connecting => first_connect_settled,
        ConnectionStatus::Offline { .. } => true,
    }
}

/// Whether the page's link to the hub is down, as the banner shows it. The shell provides it, so
/// the dashboard grid can make its widgets inert meanwhile, and a camera widget closes its modal
/// viewer, which sits inside the inert tile.
#[derive(Clone, Copy)]
pub struct LinkDown(pub Signal<bool>);

#[component]
pub fn ConnectionBanner(#[prop(into)] visible: Signal<bool>) -> impl IntoView {
    let t = use_text();
    view! {
        // Never `hidden`: a live region that enters the accessibility tree and gets its text in
        // the same update is often not announced. Only the text toggles; the idle box is visually
        // hidden (`.connection-banner--idle`) but stays in the tree.
        <div
            class="connection-banner"
            class:connection-banner--idle=move || !visible.get()
            role="status"
            aria-live="polite"
        >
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
    fn a_retry_after_the_first_connect_shows() {
        // Whether the first connect came up or failed, a later Connecting is a retry.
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
