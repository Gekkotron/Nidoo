//! Ivoire (light) contrast and touch targets, read from the stylesheets themselves: text tokens
//! reach WCAG AA (4.5:1), UI parts 3:1, and the small controls get a 48px hit area on a coarse
//! pointer. Native, so it runs in `cargo test -p nidoo-web` without a browser.

const TOKENS: &str = include_str!("../styles/tokens.css");
const MAIN: &str = include_str!("../styles/main.css");

/// The `--name: value;` declarations of the first block that starts with `selector`.
fn block_vars(css: &str, selector: &str) -> Vec<(String, String)> {
    let start = css
        .find(selector)
        .unwrap_or_else(|| panic!("no `{selector}` block in tokens.css"));
    let open = start + css[start..].find('{').expect("block opens");
    let close = open + css[open..].find('}').expect("block closes");
    css[open + 1..close]
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let (name, value) = line.strip_prefix("--")?.split_once(':')?;
            Some((
                format!("--{name}"),
                value.trim().trim_end_matches(';').trim().to_string(),
            ))
        })
        .collect()
}

fn var<'a>(vars: &'a [(String, String)], name: &str) -> &'a str {
    vars.iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
        .unwrap_or_else(|| panic!("{name} is not declared in this block"))
}

fn hex(value: &str) -> (f64, f64, f64) {
    assert!(
        value.starts_with('#') && value.len() == 7,
        "expected #rrggbb, got {value}"
    );
    let c = |i: usize| f64::from(u8::from_str_radix(&value[i..i + 2], 16).unwrap()) / 255.0;
    (c(1), c(3), c(5))
}

/// WCAG relative luminance of an sRGB colour.
fn luminance(value: &str) -> f64 {
    let lin = |c: f64| {
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = hex(value);
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

fn contrast(a: &str, b: &str) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[test]
fn light_text_tokens_reach_aa_on_page_and_card() {
    let light = block_vars(TOKENS, ":root[data-theme=\"light\"]");
    let page = var(&light, "--bg");
    let card = var(&light, "--card-bg");
    let text = [
        "--ink",
        "--muted",
        "--accent-mint",
        "--accent-amber",
        "--accent-cyan",
        "--accent-rose",
        "--accent-violet",
        "--solar-ink",
        "--danger",
        "--offline",
        "--connected",
        "--warning",
        "--select",
        "--nav-active-ink",
        "--compare",
    ];
    for name in text {
        let colour = var(&light, name);
        for (surface, label) in [(page, "page"), (card, "card")] {
            let ratio = contrast(colour, surface);
            assert!(
                ratio >= 4.5,
                "light {name} {colour} is {ratio:.2}:1 on the {label} ({surface}), needs 4.5:1"
            );
        }
    }
}

#[test]
fn light_ui_parts_reach_3_to_1_on_page_and_card() {
    let light = block_vars(TOKENS, ":root[data-theme=\"light\"]");
    let page = var(&light, "--bg");
    let card = var(&light, "--card-bg");
    for name in ["--toggle-on", "--ring-heat", "--solar"] {
        let colour = var(&light, name);
        for (surface, label) in [(page, "page"), (card, "card")] {
            let ratio = contrast(colour, surface);
            assert!(
                ratio >= 3.0,
                "light {name} {colour} is {ratio:.2}:1 on the {label} ({surface}), needs 3:1"
            );
        }
    }
}

#[test]
fn dark_solar_ink_is_the_solar_fill_so_dark_stays_unchanged() {
    let dark = block_vars(TOKENS, ":root {");
    assert_eq!(var(&dark, "--solar-ink"), "var(--solar)");
    assert_eq!(var(&dark, "--solar"), "#ffc457");
}

/// The body of the `@media (pointer: coarse)` block that holds the hit-area rules.
fn coarse_block() -> &'static str {
    let start = MAIN
        .find("@media (pointer: coarse) {")
        .expect("main.css has a `@media (pointer: coarse)` block for the hit areas");
    let open = start + MAIN[start..].find('{').unwrap();
    // Walk braces: the block holds nested rules.
    let mut depth = 0;
    for (i, ch) in MAIN[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &MAIN[open + 1..open + i];
                }
            }
            _ => {}
        }
    }
    panic!("unclosed coarse-pointer block");
}

#[test]
fn touch_min_is_48px() {
    let root = block_vars(TOKENS, ":root {");
    assert_eq!(var(&root, "--touch-min"), "48px");
}

#[test]
fn small_controls_get_a_48px_hit_area_on_a_coarse_pointer() {
    let block = coarse_block();
    for selector in [
        ".widget__tools button",
        ".seg__btn",
        ".popup__close",
        ".btn--round",
    ] {
        let rule = format!("{selector}::before");
        let at = block
            .find(&rule)
            .unwrap_or_else(|| panic!("coarse-pointer block has no `{rule}` hit area"));
        let body_start = at + block[at..].find('{').unwrap();
        let body = &block[body_start..body_start + block[body_start..].find('}').unwrap()];
        assert!(
            body.contains("height: var(--touch-min)")
                && body.contains("width: max(100%, var(--touch-min))")
                && body.contains("position: absolute"),
            "{rule} must be a 48px absolute hit area, got: {body}"
        );
    }
}

/// The hit areas must not undo what a control already has: the alert clip's centred play button
/// (`position: absolute`) and the unsaved-draft dot (the dashboard pencil's `::after`).
#[test]
fn hit_areas_leave_positioned_controls_and_the_draft_dot_alone() {
    let block = coarse_block();
    let at = block
        .find("position: relative")
        .expect("the hit areas need a positioned control");
    let selector = block[..at].rsplit('}').next().unwrap().trim();
    assert!(
        selector.starts_with(":where("),
        "`position: relative` must have zero specificity, got: {selector}"
    );
    assert!(
        !block.contains("::after"),
        "`::after` draws the unsaved-draft dot; hit areas use `::before`"
    );
}
