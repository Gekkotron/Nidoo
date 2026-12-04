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
        "http/api.rs" | "http/tts.rs" | "http/sound.rs" | "http/stt.rs" | "http/backup.rs" => {
            Some("/api/v1")
        }
        "http/mod.rs" | "setup/routes.rs" | "setup/settings.rs" | "setup/restore_routes.rs" => {
            Some("")
        }
        _ => None,
    }
}

/// Every `(METHOD, path)` registered by the `.route(` calls in `source`, with `prefix` on the path.
fn scan_source(source: &str, prefix: &str) -> Routes {
    let source = source.split("#[cfg(test)]").next().unwrap_or(source);
    let mut routes = Routes::new();
    let mut rest = source;
    while let Some(at) = rest.find(".route(") {
        let args_start = at + ".route(".len();
        let args = &rest[args_start..];
        // An axum route starts with a path literal; other `.route(` calls (the MQTT registry's
        // `reg.route(topic, ..)`) do not.
        if !args.trim_start().starts_with('"') {
            rest = args;
            continue;
        }
        let Some(open) = args.find('"') else { break };
        let after = &args[open + 1..];
        let Some(close) = after.find('"') else { break };
        let path = &after[..close];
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
        let body = &args[open + 1 + close + 1..end];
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
                if matches!(before, Some('(' | '.' | ' ' | '\n' | '\t' | ',')) {
                    routes.insert((method.to_string(), format!("{prefix}{path}")));
                }
            }
        }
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
        let production = source.split("#[cfg(test)]").next().unwrap_or(&source);
        if scan_source(production, "").is_empty() {
            continue;
        }
        let prefix = prefix_for(&rel)
            .unwrap_or_else(|| panic!("{rel} registers routes but has no prefix in prefix_for"));
        routes.extend(scan_source(&source, prefix));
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
    let found = scan_source(source, "");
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
