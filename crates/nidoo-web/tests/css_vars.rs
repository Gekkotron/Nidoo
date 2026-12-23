//! Guard: every `var(--name)` in `styles/*.css` must be defined by a stylesheet, or be one of
//! the custom properties Rust sets at runtime (`ALLOWED_RUNTIME`). A typo or a token that was
//! removed fails here instead of silently falling back to a hard-coded colour.
#![cfg(not(target_arch = "wasm32"))]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

/// Custom properties set from Rust (`--name:` in `src/`), so no stylesheet defines them.
const ALLOWED_RUNTIME: &[&str] = &[
    "col",
    "row",
    "w",
    "h",
    "flow-top",
    "flow-left",
    "flow-zoom",
    "media-tint",
];

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

/// The names `css` defines (`--name:`) and the names it reads (`var(--name`).
fn scan(css: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut defined = BTreeSet::new();
    let mut used = BTreeSet::new();
    let mut i = 0;
    while let Some(pos) = css[i..].find("--") {
        let start = i + pos;
        let after = start + 2;
        let end = css[after..]
            .find(|c: char| !is_ident(c))
            .map_or(css.len(), |n| after + n);
        i = after;
        if end == after || css[..start].chars().next_back().is_some_and(is_ident) {
            continue;
        }
        let name = css[after..end].to_string();
        let head: String = css[..start]
            .chars()
            .rev()
            .filter(|c| !c.is_whitespace())
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        if head == "var(" {
            used.insert(name);
        } else if css[end..].trim_start().starts_with(':') {
            defined.insert(name);
        }
        i = end;
    }
    (defined, used)
}

/// Undefined, non-runtime variable name → the sheets that read it.
fn find_undefined(sheets: &[(String, String)]) -> BTreeMap<String, BTreeSet<String>> {
    let mut defined = BTreeSet::new();
    let mut used: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (file, css) in sheets {
        let (d, u) = scan(css);
        defined.extend(d);
        for name in u {
            used.entry(name).or_default().insert(file.clone());
        }
    }
    used.retain(|name, _| !defined.contains(name) && !ALLOWED_RUNTIME.contains(&name.as_str()));
    used
}

/// Every `styles/*.css` file, as (file name, text), in name order.
fn stylesheets() -> Vec<(String, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("styles");
    let mut out: Vec<(String, String)> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
        .map(|entry| entry.expect("dir entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "css"))
        .map(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            let text = fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {name}: {e}"));
            (name, text)
        })
        .collect();
    out.sort();
    out
}

/// All Rust source under `src/`, concatenated.
fn rust_sources(dir: &Path, out: &mut String) {
    for entry in fs::read_dir(dir).expect("read src dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push_str(&fs::read_to_string(&path).expect("read rust source"));
        }
    }
}

#[test]
fn every_css_variable_is_defined_or_set_from_rust() {
    let sheets = stylesheets();
    assert!(!sheets.is_empty(), "no stylesheets found");
    let undefined = find_undefined(&sheets);
    let report: Vec<String> = undefined
        .iter()
        .map(|(name, files)| {
            let files: Vec<&str> = files.iter().map(String::as_str).collect();
            format!("  var(--{name}) in {}", files.join(", "))
        })
        .collect();
    assert!(
        undefined.is_empty(),
        "CSS variables read but never defined. Map them to a token in styles/tokens.css, \
         or allow-list them in ALLOWED_RUNTIME if Rust sets them:\n{}",
        report.join("\n")
    );
}

#[test]
fn runtime_allow_list_names_are_really_set_from_rust() {
    let mut src = String::new();
    rust_sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut src);
    for name in ALLOWED_RUNTIME {
        assert!(
            src.contains(&format!("--{name}:")),
            "--{name} is on ALLOWED_RUNTIME but no Rust source under src/ sets it"
        );
    }
}

#[test]
fn a_planted_undefined_variable_is_caught() {
    let sheets = vec![(
        "planted.css".to_string(),
        ":root { --ok: #fff; }\n\
         .a { color: var(--ok); color: var(--nope, red); background: var(--ok, var(--col)); }\n\
         .b { border: 1px solid var( --spaced ); }"
            .to_string(),
    )];
    let undefined: Vec<String> = find_undefined(&sheets).into_keys().collect();
    assert_eq!(undefined, vec!["nope".to_string(), "spaced".to_string()]);
}
