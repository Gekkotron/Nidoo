//! The installable-PWA source files in `crates/nidoo-web`: manifest, icons, service worker and
//! the links in `index.html`. Reads the sources, so it needs no `trunk build`.

use std::path::{Path, PathBuf};

fn web(file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../nidoo-web")
        .join(file)
}

fn read(file: &str) -> String {
    std::fs::read_to_string(web(file)).unwrap_or_else(|e| panic!("{file}: {e}"))
}

#[test]
fn manifest_makes_the_app_installable() {
    let manifest: serde_json::Value =
        serde_json::from_str(&read("manifest.webmanifest")).expect("manifest is JSON");
    assert_eq!(manifest["name"], "Nidoo");
    assert_eq!(manifest["display"], "standalone");
    assert_eq!(manifest["start_url"], "/");
    assert_eq!(manifest["scope"], "/");
    assert_eq!(manifest["theme_color"], "#0b1020");
    assert_eq!(manifest["background_color"], "#0b1020");
    let icons = manifest["icons"].as_array().expect("icons");
    for size in ["192x192", "512x512"] {
        let icon = icons
            .iter()
            .find(|i| i["sizes"] == size && i["type"] == "image/png")
            .unwrap_or_else(|| panic!("a {size} png icon"));
        let src = icon["src"].as_str().expect("src").trim_start_matches('/');
        assert!(web(src).is_file(), "{src} exists");
    }
    assert!(
        icons.iter().any(|i| i["purpose"] == "maskable"),
        "a maskable icon"
    );
}

#[test]
fn index_links_the_manifest_and_registers_the_worker() {
    let index = read("index.html");
    assert!(index.contains(r#"rel="manifest""#));
    assert!(index.contains(r#"data-trunk rel="copy-file" href="manifest.webmanifest""#));
    assert!(index.contains(r#"data-trunk rel="copy-file" href="sw.js""#));
    assert!(index.contains("serviceWorker.register(\"/sw.js\""));
}

#[test]
fn worker_never_touches_the_live_endpoints() {
    let sw = read("sw.js");
    for prefix in ["/api/", "/ws", "/mcp/"] {
        assert!(sw.contains(&format!("\"{prefix}\"")), "{prefix} bypassed");
    }
    assert!(sw.contains("skipWaiting") && sw.contains("clients.claim"));
    assert!(sw.contains("caches.delete"), "old caches are dropped");
}
