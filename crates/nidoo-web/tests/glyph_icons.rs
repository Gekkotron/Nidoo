//! Guard: icons are SVGs from `src/icons.rs`, not text glyphs. A glyph is drawn differently by
//! each platform's font and ignores the icon stroke. Comments and test code are not scanned.
#![cfg(not(target_arch = "wasm32"))]

mod scan;

use scan::{braces, rel, rust_files, src_dir, strip_comment, test_module_files};

/// Close, check, cross, chevrons, more, settings, warning, play, move, edit, delete and menu.
const GLYPHS: &str = "✕✖✗✘✓✔‹›⋯⚙⚠▶▲▼✎✏🗑☰";

/// The glyphs of `source` with their line numbers, comments and `mod tests` blocks aside. A
/// `\u{…}` escape counts as the character it writes.
fn glyphs(source: &str) -> Vec<(usize, char)> {
    let mut out = Vec::new();
    let mut skip_depth: Option<i32> = None;
    let mut cfg_test = false;
    for (number, raw) in source.lines().enumerate() {
        let line = strip_comment(raw);
        if let Some(depth) = skip_depth.as_mut() {
            *depth += braces(&line);
            // As in `bare_text`: a test module ends at its closing brace in the first column.
            if line.trim_end() == "}" || *depth <= 0 {
                skip_depth = None;
            }
            continue;
        }
        let trimmed = line.trim();
        if trimmed == "#[cfg(test)]" {
            cfg_test = true;
            continue;
        }
        if cfg_test && trimmed.starts_with("mod ") && braces(&line) > 0 {
            skip_depth = Some(braces(&line));
            cfg_test = false;
            continue;
        }
        cfg_test = false;
        let escaped = line.split("\\u{").skip(1).filter_map(|rest| {
            let hex = rest.split('}').next()?;
            char::from_u32(u32::from_str_radix(hex, 16).ok()?)
        });
        for c in line.chars().chain(escaped) {
            if GLYPHS.contains(c) {
                out.push((number + 1, c));
            }
        }
    }
    out
}

#[test]
fn icons_are_svgs_not_text_glyphs() {
    let mut files = Vec::new();
    rust_files(&src_dir(), &mut files);
    let tests = test_module_files(&files);
    files.retain(|f| !tests.contains(f));

    let mut problems = Vec::new();
    for path in &files {
        let source = std::fs::read_to_string(path).unwrap();
        for (line, glyph) in glyphs(&source) {
            problems.push(format!(
                "{}:{line}: \"{glyph}\" is an icon: use src/icons.rs",
                rel(path)
            ));
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn flags_a_glyph_in_a_view_and_behind_an_escape() {
    assert_eq!(glyphs("view! {\n    \"✕\"\n}"), [(2, '✕')]);
    assert_eq!(glyphs(r#"let close = "\u{2715}";"#), [(1, '✕')]);
}

#[test]
fn ignores_comments_and_test_code() {
    assert!(glyphs("/// The ⚙ button.\nfn f() {} // ✓").is_empty());
    assert!(glyphs("#[cfg(test)]\nmod tests {\n    const C: &str = \"✓\";\n}").is_empty());
}
