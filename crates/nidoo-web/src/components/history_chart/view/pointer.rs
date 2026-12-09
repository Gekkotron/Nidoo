//! The pointer position across a plot, and the percentage a fraction is written as.

use leptos::html;
use leptos::prelude::*;

/// The pointer's x across `plot`, as a fraction of its width, and that width in pixels.
pub(super) fn pointer_frac_width(
    plot: &NodeRef<html::Div>,
    ev: &web_sys::PointerEvent,
) -> Option<(f64, f64)> {
    let rect = plot.get()?.get_bounding_client_rect();
    (rect.width() > 0.0).then(|| {
        (
            ((f64::from(ev.client_x()) - rect.left()) / rect.width()).clamp(0.0, 1.0),
            rect.width(),
        )
    })
}

/// The pointer's x across `plot`, as a fraction of its width.
pub(crate) fn pointer_frac(plot: &NodeRef<html::Div>, ev: &web_sys::PointerEvent) -> Option<f64> {
    pointer_frac_width(plot, ev).map(|(f, _)| f)
}

/// How far from a period, in pixels, the pointer still counts as on it: periods are drawn at
/// least 3 px wide, however briefly they lasted.
pub(super) const HOVER_SLACK_PX: f64 = 1.5;

/// A fraction as a CSS percentage.
pub(crate) fn pct(frac: f64) -> String {
    format!("{:.2}%", frac * 100.0)
}
