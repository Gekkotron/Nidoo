//! Walking the sources, shared by the guard tests (`bare_text.rs`, `glyph_icons.rs`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The line up to a `//` that is outside a string.
pub fn strip_comment(line: &str) -> String {
    let mut in_str = false;
    let mut escaped = false;
    let bytes = line.as_bytes();
    for i in 0..bytes.len() {
        let b = bytes[i];
        if in_str {
            match (escaped, b) {
                (true, _) => escaped = false,
                (false, b'\\') => escaped = true,
                (false, b'"') => in_str = false,
                _ => {}
            }
        } else if b == b'"' {
            in_str = true;
        } else if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            return line[..i].to_owned();
        }
    }
    line.to_owned()
}

/// `{` minus `}` outside strings.
pub fn braces(line: &str) -> i32 {
    let mut n = 0;
    let mut in_str = false;
    let mut escaped = false;
    for c in line.chars() {
        if in_str {
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => in_str = false,
                _ => {}
            }
        } else {
            match c {
                '"' => in_str = true,
                '{' => n += 1,
                '}' => n -= 1,
                _ => {}
            }
        }
    }
    n
}

pub fn src_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

pub fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().collect();
    entries.sort_by_key(|e| e.path());
    for e in entries {
        let path = e.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|x| x == "rs") {
            out.push(path);
        }
    }
}

/// The files of the `#[cfg(test)] mod name;` declarations in `files`: test code, never shown.
pub fn test_module_files(files: &[PathBuf]) -> BTreeSet<PathBuf> {
    let mut out = BTreeSet::new();
    for path in files {
        let source = std::fs::read_to_string(path).unwrap();
        let mut cfg_test = false;
        for line in source.lines() {
            let trimmed = line.trim();
            if trimmed == "#[cfg(test)]" {
                cfg_test = true;
                continue;
            }
            if cfg_test
                && let Some(name) = trimmed
                    .strip_prefix("mod ")
                    .and_then(|r| r.strip_suffix(';'))
            {
                let dir = path.parent().unwrap();
                let stem = path.file_stem().unwrap();
                // `lib.rs` and `mod.rs` keep their modules beside them, `foo.rs` in `foo/`.
                let base = if stem == "lib" || stem == "mod" {
                    dir.to_path_buf()
                } else {
                    dir.join(stem)
                };
                out.insert(base.join(format!("{name}.rs")));
            }
            if !trimmed.starts_with("#[") {
                cfg_test = false;
            }
        }
    }
    out
}

/// `src/<path>` for a file under `src/`.
pub fn rel(path: &Path) -> String {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    path.strip_prefix(base)
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/")
}
