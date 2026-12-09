# Prebuilt images and "update available" Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Publish amd64/arm64 images of the hub and nidoo-sound to ghcr on every release, make
compose and `tools/update.sh` pull them, and show "update available" in Settings → About.

**Architecture:** A new `images.yml` workflow builds per-arch on native runners, merges the
manifests and creates the GitHub Release. The hub reads `releases/latest` from GitHub every 6 h
(switchable, on by default, saved live like `system.notify`) and serves it at
`/api/v1/system/update`; the web About page shows it.

**Tech Stack:** GitHub Actions (docker/build-push-action, buildx imagetools), Docker Compose,
bash, Rust (axum, reqwest, tokio), Leptos.

**Spec:** `docs/superpowers/specs/2026-12-06-prebuilt-images-design.md`

## Global Constraints

- Never run Docker on the Mac: workflow, Dockerfile, compose and script changes are checked by
  reading, `shellcheck`, a YAML parse, and CI.
- Image names: `ghcr.io/<owner lowercased>/nidoo`, `ghcr.io/<owner lowercased>/nidoo-sound`; tags
  `X.Y.Z` (no `v`) and `latest`.
- Compose image refs: `ghcr.io/gekkotron/nidoo:${NIDOO_VERSION:-latest}` (hub, init) and
  `ghcr.io/gekkotron/nidoo-sound:${NIDOO_VERSION:-latest}` (sound).
- Update check: `https://api.github.com/repos/Gekkotron/Nidoo/releases/latest`, first check 60 s
  after start, then every 6 h (21 600 s); on by default; nothing sent while off.
- Every web string goes through `src/i18n` (en + fr); run `cargo test -p nidoo-web`, not `--lib`.
- No Postgres on the Mac: DB tests skip themselves; that is expected.

## Review Focus

- GitHub answers 403 (rate limit) or 404 (no release yet): the view keeps `available: false`,
  stores the error, and the next check is still 6 h later (test in Task 2).
- A tag like `v0.2.0-rc1` or `nightly`: never "newer" (test in Task 2).
- The switch turned off while a newer version is known: the view shows `available: false`
  (test in Task 2).
- A `NIDOO_VERSION` in `.env` reaches the hub container as an env var: the hub must still start
  (test in Task 2, `with_bootstrap_env`).
- `docker compose pull` fails (offline, image not public yet): `update.sh` falls back to a build
  instead of leaving the old container (Task 5, by reading + shellcheck).

---

### Task 1: API types

**Files:** Modify `crates/nidoo-api/src/system.rs` (types + its tests module).

**Interfaces — Produces:**
- `ReleaseView { current: String, enabled: bool, latest: Option<String>, available: bool,
  url: Option<String>, checked_at: Option<u64>, error: Option<String> }`, camelCase,
  `Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq`.
- `ReleaseCheckInput { enabled: bool }`, `deny_unknown_fields`.

- [ ] Test `update_check_input_rejects_unknown_fields` (`{"enabled":true,"x":1}` errs) and
  `update_view_is_camel_case` (`checkedAt` key present). Run `cargo test -p nidoo-api system` → fail.
- [ ] Add the types (re-exported like `NotifyInput`). Run → pass.

### Task 2: Hub update check

**Files:**
- Create `crates/nidoo/src/system/update.rs` (version compare, fetch, state, task, `Hub` methods).
- Modify `crates/nidoo/src/system/mod.rs` (`pub mod update;`), `crates/nidoo/src/setup/sections.rs`
  (`SystemSection.update_check`), `crates/nidoo/src/config.rs` (`SystemConfig.update_check`),
  `crates/nidoo/src/hub.rs` (fields), `crates/nidoo/src/main.rs` (start the task),
  `crates/nidoo/src/http/api.rs` (routes).
- Test: unit tests in `update.rs`; `crates/nidoo/tests/update_check.rs` (stub GitHub);
  `crates/nidoo/tests/http.rs` (PUT 422); `crates/nidoo/src/setup/hub_file/tests.rs`
  (`NIDOO_VERSION` ignored).

**Interfaces — Produces:**
- `pub fn is_newer(current: &str, latest: &str) -> bool` — both stripped of a leading `v`, parsed
  as exactly three `u64` parts; anything else is `false`.
- `pub struct Endpoints { pub latest_release: String }`, `Default` = the GitHub URL.
- `Hub::update_check() -> bool`, `Hub::set_update_check(bool) -> Result<bool, HubError>` (same
  shape and errors as `set_system_notify`), `Hub::release_view() -> ReleaseView`,
  `Hub::start_update_check(self: &Arc<Self>) -> JoinHandle<()>`,
  `pub fn spawn_with(hub: &Arc<Hub>, endpoints: Endpoints, first: Duration, period: Duration)`.
- Routes: `GET /api/v1/system/update` → `ReleaseView`; `PUT /api/v1/system/update`
  (`ReleaseCheckInput`) → `ReleaseView`.

- [ ] Unit tests: `is_newer("0.1.25","v0.1.26")`, `("0.1.25","0.2.0")`, `("0.1.25","1.0.0")` true;
  `("0.1.25","v0.1.25")`, `("0.1.26","0.1.25")`, `("0.1.25","v0.2.0-rc1")`, `("0.1.25","nightly")`
  false. Defaults: `SystemSection::default().update_check` and `SystemConfig::default().update_check`
  are `true`; a stored `{"notify":true}` system row deserializes with `update_check == true`.
- [ ] Integration (`tests/update_check.rs`, axum stub like `weather_poller.rs`): stub answers
  `{"tag_name":"v99.0.0","html_url":"https://example/r"}` → after the first check the view has
  `latest: Some("99.0.0")`, `available: true`, `url`, `checked_at`, no error. Stub answers 403 →
  `available: false`, `error` set, `latest: None`. Switch off (hub built from a config with
  `update_check: false`) → the stub is never asked within 300 ms and the view is `enabled: false,
  available: false`.
- [ ] `tests/http.rs`: `put_system_update_rejects_unknown_fields` (422) and
  `get_system_update_reports_current_version` (`current == CARGO_PKG_VERSION`, `enabled == true`).
- [ ] `hub_file` test: with `NIDOO_VERSION=0.1.9` in a figment `Jail`, `with_bootstrap_env` is Ok.
- [ ] Implement. Task loop: sleep `first`; then loop { if on → fetch and store; wait for
  `period` or a `tokio::sync::Notify` poked by `set_update_check(true)` }. The client: 5 s connect,
  15 s total, UA `nidoo/<version>`, header `Accept: application/vnd.github+json`. The view
  reports `available = enabled && latest is newer`.
- [ ] `cargo test -p nidoo --lib system::update`, `--test update_check`, `--test http system_update`
  → pass. Commit.

### Task 3: Web About page

**Files:** Modify `crates/nidoo-web/src/api/core.rs` (`get_system_update`, `set_update_check`),
`crates/nidoo-web/src/screens/settings.rs` (About page + list status),
`crates/nidoo-web/src/i18n/settings.rs` (words), the About page's CSS if needed.
Test: `crates/nidoo-web/tests/about_update.rs` (browser test, stubbed API like
`tests/system_page.rs`).

- [ ] Words: `CheckUpdates` ("Check for updates" / "Rechercher les mises à jour"), `CheckUpdatesHint`
  ("Asks GitHub every 6 hours for the latest release. Nothing about your home is sent." / fr),
  `UpdateAvailable` ("available" note: fn `update_available(lang, v) -> String` →
  "v0.1.30 is available" / "La v0.1.30 est disponible"), `UpdateHow` ("On the hub's host, run"
  / "Sur la machine du hub, lancez"), `ReleaseNotes` ("Release notes" / "Notes de version"),
  `UpToDate` ("Up to date" / "À jour"), `LatestRelease` ("Latest release" / "Dernière version").
- [ ] Browser test: stub `GET /api/v1/system/update` with `available: true, latest: "0.1.30"` →
  About page shows `v0.1.30` and `tools/update.sh`; toggling the switch sends
  `PUT /api/v1/system/update` `{"enabled":false}`.
- [ ] Implement: About page fetches the view on mount; switch like the System page's notify
  (optimistic, reverts on error). Settings list About status: `"v0.1.25 · <UpdateAvailable short>"`
  only when `available`.
- [ ] `cargo test -p nidoo-web --lib` and the one browser test file → pass. Commit.

### Task 4: Image workflow

**Files:** Create `.github/workflows/images.yml`.

- [ ] Jobs `tag` → `build` (matrix image × platform) → `merge` (per image) → `release`, as the
  spec says. PR runs (paths `Dockerfile`, `.github/workflows/images.yml`) build only.
- [ ] Check: parse the YAML (`python3 -c 'import yaml…'`), read it against the spec. Commit.

### Task 5: Compose and update script

**Files:** Modify `compose.yml`, `tools/update.sh`; `tools/tests/` if a script test exists there.

- [ ] compose image refs per Global Constraints; header comment explains pull vs `--build`.
- [ ] `update.sh`: `--build` flag; default `docker compose pull <services>` then `up -d`;
  pull failure → message + `up -d --build`; version-label warning; sound pulled the same way.
- [ ] `shellcheck tools/update.sh`, existing `tools/tests` pass. Commit.

### Task 6: Docs and TODOS

**Files:** `docs/users/install-on-linux.md`, `docs/reference/http-api.md`,
`docs/users/web-ui.md` (About), `TODOS.md`.

- [ ] Install: pulls images; build from source with `docker compose up -d --build`; pin with
  `NIDOO_VERSION=0.1.30` in `.env`. Upgrade: `tools/update.sh` pulls; `--build`. HTTP API: the two
  routes. Web UI: the switch and the note. TODOS: tick the P1 item with "Done on branch
  feat/prebuilt-ghcr-images (2026-12-06)". Commit.
