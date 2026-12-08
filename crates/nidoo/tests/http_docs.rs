//! Keeps `docs/reference/http-api.md` in step with the axum routes: every route the hub
//! registers has a row, and every row names a route that exists.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

type Routes = BTreeSet<(String, String)>;

const SRC: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
const DOC: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../docs/reference/http-api.md"
);

/// Routes that exist on purpose without a row; the JSON 404 is described in prose.
const ALLOWED_UNDOCUMENTED: &[(&str, &str)] = &[("ANY", "/api/{*rest}")];

/// Path prefix of each file that registers routes, relative to `src`.
fn prefix_for(rel: &str) -> Option<&'static str> {
    match rel {
        "http/api.rs" | "http/tts.rs" | "http/sound.rs" | "http/stt.rs" | "http/backup.rs"
        | "http/broker.rs" => Some("/api/v1"),
        "http/mod.rs" | "setup/routes.rs" | "setup/settings.rs" | "setup/restore_routes.rs" => {
            Some("")
        }
        _ => None,
    }
}

/// Paths mounted with `nest_service` or `route_service` on purpose; they are not documented as
/// HTTP routes (`/mcp` is the MCP endpoint, described in `mcp-tools.md`).
const ALLOWED_SERVICE_MOUNTS: &[&str] = &["/mcp"];

/// The source without its test module: cut where a line that is exactly `#[cfg(test)]` is
/// followed by a line starting a `mod`. A `#[cfg(test)]` helper or a comment naming it does not cut.
fn production(source: &str) -> &str {
    let mut offset = 0;
    let mut lines = source.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        if line.trim() == "#[cfg(test)]"
            && let Some(next) = lines.peek()
        {
            let next = next.trim_start();
            if next.starts_with("mod ") || next.starts_with("pub mod ") {
                return &source[..offset];
            }
        }
        offset += line.len();
    }
    source
}

/// The string literal that opens `args` (after whitespace), if any.
fn leading_literal(args: &str) -> Option<&str> {
    let args = args.trim_start().strip_prefix('"')?;
    Some(&args[..args.find('"')?])
}

/// Every `(METHOD, path)` registered by the `.route(` calls in `source`, with `prefix` on the path.
/// `strict` is for files that register axum routes (`file` names it in the panics): a route with
/// no method, a path that is not a literal, or a `nest_service` / `route_service` mount outside
/// `ALLOWED_SERVICE_MOUNTS` panics instead of being dropped. Other files skip `.route(` calls
/// that do not start with a path literal (the MQTT registry's `reg.route(topic, ..)`).
fn scan_source(source: &str, prefix: &str, file: &str, strict: bool) -> Routes {
    let source = production(source);
    if strict {
        for call in [".nest_service(", ".route_service("] {
            for (at, _) in source.match_indices(call) {
                let args = &source[at + call.len()..];
                match leading_literal(args) {
                    Some(path) if ALLOWED_SERVICE_MOUNTS.contains(&path) => {}
                    Some(path) => panic!(
                        "{file}: `{call}` mounts {path}, which is not in ALLOWED_SERVICE_MOUNTS"
                    ),
                    None => panic!("{file}: `{call}` has a path that is not a string literal"),
                }
            }
        }
    }
    let mut routes = Routes::new();
    let mut rest = source;
    while let Some(at) = rest.find(".route(") {
        let args_start = at + ".route(".len();
        let args = &rest[args_start..];
        let Some(path) = leading_literal(args) else {
            if strict {
                panic!("{file}: a `.route(` whose path is not a string literal");
            }
            rest = args;
            continue;
        };
        let open = args.find('"').expect("literal opens with a quote");
        let close = path.len();
        // The arguments run to the matching closing parenthesis.
        let mut depth = 1usize;
        let mut end = args.len();
        for (i, c) in args.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = i;
                        break;
                    }
                }
                _ => {}
            }
        }
        let body = &args[(open + 1 + close + 1).min(end)..end];
        let mut found = false;
        for (name, method) in [
            ("get", "GET"),
            ("put", "PUT"),
            ("post", "POST"),
            ("patch", "PATCH"),
            ("delete", "DELETE"),
            ("any", "ANY"),
        ] {
            let needle = format!("{name}(");
            for (i, _) in body.match_indices(&needle) {
                let before = body[..i].chars().next_back();
                if matches!(before, Some('(' | '.' | ' ' | '\n' | '\t' | ',' | ':')) {
                    routes.insert((method.to_string(), format!("{prefix}{path}")));
                    found = true;
                }
            }
        }
        assert!(
            found,
            "{file}: route {path} has no method the scanner recognises"
        );
        rest = &args[end.min(args.len())..];
    }
    routes
}

fn rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(dir).expect("read dir") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "tests") {
                continue;
            }
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs")
            && path.file_name().is_some_and(|n| n != "tests.rs")
        {
            out.push(path);
        }
    }
}

fn code_routes() -> Routes {
    let root = Path::new(SRC);
    let mut files = Vec::new();
    rust_files(root, &mut files);
    let mut routes = Routes::new();
    for file in files {
        let source = fs::read_to_string(&file).expect("read source");
        let rel = file
            .strip_prefix(root)
            .expect("under src")
            .to_string_lossy()
            .replace('\\', "/");
        match prefix_for(&rel) {
            Some(prefix) => routes.extend(scan_source(&source, prefix, &rel, true)),
            None => assert!(
                scan_source(&source, "", &rel, false).is_empty(),
                "{rel} registers routes but has no prefix in prefix_for"
            ),
        }
    }
    routes
}

fn doc_routes() -> Routes {
    let doc = fs::read_to_string(DOC).expect("read http-api.md");
    let mut routes = Routes::new();
    for line in doc.lines() {
        let Some(cell) = line.strip_prefix("| `") else {
            continue;
        };
        for method in ["GET", "PUT", "POST", "PATCH", "DELETE"] {
            let Some(path) = cell.strip_prefix(method).and_then(|r| r.strip_prefix(' ')) else {
                continue;
            };
            if !path.starts_with('/') {
                continue;
            }
            let end = path.find(['`', '?']).unwrap_or(path.len());
            routes.insert((method.to_string(), path[..end].to_string()));
        }
    }
    routes
}

/// A row for one settings section (`PUT /api/v1/settings/mobile`) is served by the generic
/// `{section}` route; it exists when that route does.
fn is_section_row(code: &Routes, (method, path): &(String, String)) -> bool {
    let Some(name) = path.strip_prefix("/api/v1/settings/") else {
        return false;
    };
    // The names the generic handler accepts (`setup::sections::SECTION_KEYS`, see
    // `setup/settings.rs`), so a removed section's row fails the test.
    nidoo::setup::sections::SECTION_KEYS.contains(&name)
        && code.contains(&(method.clone(), "/api/v1/settings/{section}".to_string()))
}

fn show(routes: &[&(String, String)]) -> String {
    routes
        .iter()
        .map(|(m, p)| format!("{m} {p}"))
        .collect::<Vec<_>>()
        .join("\n  ")
}

#[test]
fn scanner_reads_methods_and_multiline_routes() {
    let source = "Router::new()\n    .route(\"/a\", get(x).put(y).delete(z))\n    .route(\n    \"/b\",\n    post(w),\n)";
    let found = scan_source(source, "", "inline.rs", true);
    let want: Routes = [
        ("GET", "/a"),
        ("PUT", "/a"),
        ("DELETE", "/a"),
        ("POST", "/b"),
    ]
    .into_iter()
    .map(|(m, p)| (m.to_string(), p.to_string()))
    .collect();
    assert_eq!(found, want);
}

fn pair(m: &str, p: &str) -> (String, String) {
    (m.to_string(), p.to_string())
}

#[test]
fn scanner_keeps_routes_after_an_early_cfg_test_helper() {
    let source = "// see #[cfg(test)] below\n#[cfg(test)]\nfn helper() {}\n\nfn r() { Router::new().route(\"/a\", axum::routing::get(x)) }\n\n#[cfg(test)]\nmod tests {\n    fn t() { Router::new().route(\"/hidden\", get(x)); }\n}\n";
    let found = scan_source(source, "/p", "inline.rs", true);
    assert_eq!(found, Routes::from([pair("GET", "/p/a")]));
}

#[test]
#[should_panic(expected = "no method")]
fn scanner_panics_on_a_literal_route_without_a_method() {
    scan_source(".route(\"/x\", handler)", "", "inline.rs", true);
}

#[test]
#[should_panic(expected = "not a string literal")]
fn scanner_panics_on_a_computed_path_in_a_listed_file() {
    scan_source(".route(path, get(x))", "", "inline.rs", true);
}

#[test]
fn scanner_skips_a_computed_path_in_an_unlisted_file() {
    assert!(scan_source("reg.route(topic, handler)", "", "hub.rs", false).is_empty());
}

#[test]
fn scanner_allows_only_known_service_mounts() {
    assert!(scan_source(".nest_service(\"/mcp\", svc)", "", "inline.rs", true).is_empty());
}

#[test]
#[should_panic(expected = "ALLOWED_SERVICE_MOUNTS")]
fn scanner_panics_on_an_unknown_service_mount() {
    scan_source(".route_service(\"/other\", svc)", "", "inline.rs", true);
}

#[test]
fn every_route_is_documented() {
    let code = code_routes();
    for (m, p) in ALLOWED_UNDOCUMENTED {
        assert!(
            code.contains(&(m.to_string(), p.to_string())),
            "allowed-undocumented route {m} {p} no longer exists; drop it from the list"
        );
    }
    let docs = doc_routes();
    let missing: Vec<_> = code
        .iter()
        .filter(|r| !docs.contains(*r))
        .filter(|(m, p)| !ALLOWED_UNDOCUMENTED.contains(&(m.as_str(), p.as_str())))
        .collect();
    assert!(
        missing.is_empty(),
        "routes with no row in docs/reference/http-api.md:\n  {}",
        show(&missing)
    );
}

#[test]
fn every_documented_route_exists() {
    let code = code_routes();
    let stale: Vec<_> = doc_routes()
        .into_iter()
        .filter(|r| !code.contains(r) && !is_section_row(&code, r))
        .collect();
    let stale: Vec<_> = stale.iter().collect();
    assert!(
        stale.is_empty(),
        "rows in docs/reference/http-api.md with no route:\n  {}",
        show(&stale)
    );
}
