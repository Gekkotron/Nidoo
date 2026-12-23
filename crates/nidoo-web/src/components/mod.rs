pub mod alarm_hero;
pub mod alert_row;
pub mod assist_fab;
pub mod back_close;
pub mod camera_viewer;
pub mod card_frame;
pub mod card_place;
pub mod confirm;
pub mod connection_banner;
pub mod csv_button;
pub mod curve;
pub mod dial;
pub mod flow_switch;
pub mod history_chart;
pub mod hs_wheel;
pub mod new_room;
pub mod now;
pub mod overlay_chart;
pub mod period_bar;
pub mod period_picker;
pub mod popup;
pub mod room_title;
pub mod sparkline;
pub mod state;
pub mod status_pill;
pub mod system_chart;
pub mod toast;

/// A fresh DOM id that starts with `prefix` (`popup-title-3`), so `aria-labelledby` never
/// points at a twin and the id still says what it names.
pub fn dom_id(prefix: &str) -> String {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    format!("{prefix}-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::dom_id;

    #[test]
    fn dom_ids_keep_their_prefix_and_never_repeat() {
        let a = dom_id("popup-title");
        let b = dom_id("popup-title");
        assert!(a.starts_with("popup-title-"), "{a}");
        assert_ne!(a, b);
    }
}
