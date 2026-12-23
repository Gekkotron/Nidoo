use leptos::prelude::*;

/// An icon of `crate::icons` set in the text: sized with the font around it, drawn in its colour
/// and hidden from readers, so an icon-only button needs its own `aria-label`.
#[component]
pub fn Glyph(svg: &'static str) -> impl IntoView {
    // A size of its own, so the icon never fills the row before (or without) the stylesheet.
    let sized = svg.replacen("<svg ", r#"<svg width="1em" height="1em" "#, 1);
    view! { <span class="glyph" aria-hidden="true" inner_html=sized></span> }
}
