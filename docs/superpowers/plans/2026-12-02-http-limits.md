# Generic HTTP limits Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every `/api/v1` route gets a 30 s time limit and a 64-request concurrency cap by default (JSON 503 over either), a few long routes are exempt, and the 2 MiB body cap is explicit.

**Architecture:** One `axum::middleware::from_fn_with_state` guard in a new `crates/nidoo/src/http/limits.rs` (a `tokio::sync::Semaphore` plus `tokio::time::timeout` around `next.run`). `api::routes()` builds a short group wrapped in the guard and merges an unguarded long group; a `DefaultBodyLimit::max` sits on the whole API router.

**Tech Stack:** Rust, axum 0.8, tokio. No new crate.

**Spec:** `docs/superpowers/specs/2026-12-02-http-limits-design.md`

## Global Constraints

- Defaults: time limit **30 s**, **64** concurrent short requests, body cap **2 MiB** (`2 * 1024 * 1024`).
- Over the cap: `503` `{"error": "the hub is busy, try again"}`, at once (no queue). Over the time limit: `503` `{"error": "the request took too long"}`. Same JSON shape as every other API error (`HttpError`, `crates/nidoo/src/http/api.rs:190`).
- One `tracing::warn!` per rejection, with the request path and which limit.
- Long group (no time limit, no cap): `GET /cameras/{id}/stream`, `GET /backup/download`, `POST /backup/restored-z2m/download`, `PUT /assist/tts/uploads/{id}/files/{name}`. Everything else under `/api/v1` is short.
- `/ws`, `/mcp`, the setup routes (merged outside the `/api/v1` nest, `setup::routes` and `setup/restore_routes.rs`), `/health` and the web UI are untouched. The setup router (`setup_router*`) is untouched.
- Limits are constants, not config keys. No new dependency.
- Commits as Gekkotron: `git -c user.name=Gekkotron -c user.email=60887050+Gekkotron@users.noreply.github.com commit …`, message ending with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Web string literals rule does not apply (hub crate only).

## Review Focus

- A client that disconnects mid-request must give its permit back (the dropped handler future drops the permit) → test in Task 1.
- A timed-out request must give its permit back → test in Task 1.
- A streamed response body that never ends must not hold a permit (the guard only covers the time until the response starts) → test in Task 1.
- A slow upload on the exempt TTS route must not be cut by the time limit → test in Task 2.
- A long route must stay reachable while every permit is taken → test in Task 2 (zero permits).

---

### Task 1: The limits guard

**Files:**
- Create: `crates/nidoo/src/http/limits.rs` (with its `#[cfg(test)] mod tests`)
- Modify: `crates/nidoo/src/http/mod.rs` (add `mod limits;` and `pub use limits::Limits;`)

**Interfaces:**
- Produces:
  - `pub struct Limits { pub time: Duration, pub concurrent: usize }`, `#[derive(Clone, Copy, Debug)]`, `impl Default` = 30 s / 64.
  - `pub(super) const BODY_LIMIT: usize = 2 * 1024 * 1024;`
  - `pub(super) fn guard<S: Clone + Send + Sync + 'static>(router: Router<S>, limits: Limits) -> Router<S>`: returns `router.layer(from_fn_with_state(...))` with one shared semaphore of `limits.concurrent` permits.
  - `pub(super) const BUSY: &str = "the hub is busy, try again";`, `pub(super) const TOO_LONG: &str = "the request took too long";`
- Consumes: `super::api::HttpError::new(StatusCode, impl Into<String>)` (already `pub(super)`).

The middleware: `try_acquire` the permit (none → warn + 503 `BUSY`), then `tokio::time::timeout(limits.time, next.run(req))` (elapsed → warn + 503 `TOO_LONG`), drop the permit when it returns. Read the path for the log line before `next.run` consumes the request.

Tests build a tiny `Router` (routes `/fast` → `"ok"`, `/slow` → sleeps 5 s, `/block` → awaits a shared `tokio::sync::Notify`, `/endless` → `Body::from_stream` of a stream that yields one chunk then stays pending), wrap it with `guard`, serve it with `axum::serve` on `127.0.0.1:0` and call it with `reqwest` (already a dependency).

- [ ] **Step 1: Write the failing tests** in `limits.rs`:
  - `over_the_time_limit_is_503_json`: `Limits { time: 100ms, concurrent: 4 }`, `GET /slow` → status 503, body JSON `{"error": "the request took too long"}`, content-type starts with `application/json`, and it answers in under 2 s.
  - `over_the_cap_is_503_at_once`: `concurrent: 1`, spawn `GET /block`; once the handler is in (signal via a second `Notify` or a `oneshot` the handler fires), `GET /fast` → 503 `{"error": "the hub is busy, try again"}` within 1 s; then `notify_one()` releases `/block`, and `GET /fast` → 200.
  - `a_timed_out_request_frees_its_permit`: `time: 100ms, concurrent: 1`, `GET /slow` → 503, then `GET /fast` → 200.
  - `a_dropped_client_frees_its_permit`: `concurrent: 1`, spawn `GET /block`, wait until the handler is in, abort that client task, then poll `GET /fast` (up to ~2 s, 50 ms apart) until it answers 200.
  - `a_streamed_body_holds_no_permit`: `concurrent: 1`, `GET /endless` → 200 and read its first chunk (keep the response alive), then `GET /fast` → 200.
  - `the_defaults`: `Limits::default()` is 30 s / 64 and `BODY_LIMIT == 2 * 1024 * 1024`.

- [ ] **Step 2: Run, expect failure** (does not compile: `guard`, `Limits` missing)
  Run: `cargo test -p nidoo --lib http::limits`

- [ ] **Step 3: Implement** `Limits`, the constants and `guard` in `limits.rs`; add the module lines to `http/mod.rs`.

- [ ] **Step 4: Run, expect pass**
  Run: `cargo test -p nidoo --lib http::limits` → 6 passed. Then `cargo clippy -p nidoo --all-targets -- -D warnings` clean.

- [ ] **Step 5: Commit** `feat(http): a time limit and a concurrency cap guard`

---

### Task 2: Wire the guard into the API router

**Files:**
- Modify: `crates/nidoo/src/http/api.rs` (`routes()` at line 44: take `limits: Limits`, split short/long, body cap; the `camera_stream` route moves to the long group)
- Modify: `crates/nidoo/src/http/tts.rs` (move `PUT /assist/tts/uploads/{id}/files/{name}` with its `DefaultBodyLimit::disable()` into a new `pub(super) fn long_routes() -> Router<Arc<Hub>>`)
- Modify: `crates/nidoo/src/http/backup.rs` (move `GET /backup/download` and `POST /backup/restored-z2m/download` into `pub(super) fn long_routes()`)
- Modify: `crates/nidoo/src/http/mod.rs` (a private `build(hub, ctx, geocoding, solcast_base, limits)` that today's `router_with_solcast` body becomes; `router_with_solcast` calls it with `Limits::default()`; new `pub fn router_with_limits(hub: Arc<Hub>, ctx: Arc<SetupCtx>, limits: Limits) -> Router` with the default geocoding and Solcast base)
- Modify: `crates/nidoo/tests/http.rs` (`Server::start_with_limits(cfg: Config, limits: Limits)`; `start_with` calls it with the default) and its tests
- Modify: `crates/nidoo/tests/tts_http.rs` (a rig variant taking `Limits`) and its test
- Modify: `docs/reference/http-api.md` (a short "Limits" paragraph after the intro, before `## Health and snapshot`)
- Modify: `TODOS.md` (tick the P3 "Generic HTTP limits" item, line 123, with a one-line note of what was done)

**Interfaces:**
- Consumes from Task 1: `Limits`, `guard`, `BODY_LIMIT`, `BUSY`.
- Produces: `nidoo::http::Limits`, `nidoo::http::router_with_limits`; `api::routes(limits: Limits) -> Router<Arc<Hub>>`.

`api::routes(limits)` = `guard(short, limits).merge(long).layer(DefaultBodyLimit::max(BODY_LIMIT))`, where `short` is today's route list (minus the camera stream) merged with `tts::routes()`, `sound::routes()`, `stt::routes()`, `backup::routes()`, and `long` is the camera stream route merged with `tts::long_routes()` and `backup::long_routes()`. The TTS upload route keeps its own `DefaultBodyLimit::disable()` (innermost wins).

- [ ] **Step 1: Write the failing tests**
  - `tests/http.rs` `long_routes_skip_the_cap`: a fake Frigate (`fake_frigate::Fake::start(false)`, `live_config(&fake)`) and `Limits { time: 30s, concurrent: 0 }`. `GET /api/v1/snapshot` → 503 with `error == "the hub is busy, try again"`. Each of `GET /api/v1/cameras/front_door/stream`, `GET /api/v1/backup/download`, `POST /api/v1/backup/restored-z2m/download`, `PUT /api/v1/assist/tts/uploads/x/files/y` (empty body) → a reply whose JSON `error` (if any) is not the busy message; the camera stream is 200.
  - `tests/http.rs` `a_body_over_two_mib_is_413`: `PUT /api/v1/areas` with a JSON body of `2 * 1024 * 1024 + 1` bytes → 413 (retry the send up to 5 times as `other_routes_keep_the_default_body_limit` in `tts_http.rs` does, since the server may close before the body is out).
  - `tests/tts_http.rs` `a_slow_upload_outlives_the_time_limit`: rig with `Limits { time: 200ms, concurrent: 64 }`, open an upload, then over a raw `TcpStream` (pattern at `tts_http.rs:542`) send the `PUT …/uploads/{id}/files/model.q8.gguf` headers with a `Content-Length`, half the body, sleep 500 ms, the other half → `204`.

- [ ] **Step 2: Run, expect failure** (`router_with_limits` missing)
  Run: `cargo test -p nidoo --test integration -- long_routes_skip_the_cap a_body_over_two_mib_is_413 a_slow_upload_outlives_the_time_limit`

- [ ] **Step 3: Implement** the split in `api.rs`, `tts.rs`, `backup.rs` and the constructors in `mod.rs` as listed above.

- [ ] **Step 4: Run, expect pass**, then the whole HTTP suite to catch a route lost in the split:
  Run: `cargo test -p nidoo --test integration -- http tts_http sound_http stt_http setup_http mcp` → all pass (DB-backed tests skip on the Mac, see memory `local-test-gaps`; workspace tests need an empty `crates/nidoo-web/dist`).
  Run: `cargo clippy -p nidoo --all-targets -- -D warnings` and `cargo fmt --check` → clean.

- [ ] **Step 5: Docs.** In `docs/reference/http-api.md`, one paragraph: every `/api/v1` route answers `503` `{"error": "the hub is busy, try again"}` when 64 requests are already being handled and `503` `{"error": "the request took too long"}` when it has not started answering after 30 s; the camera stream, the backup downloads and the TTS file upload are exempt; request bodies are capped at 2 MiB (`413`) except the TTS and restore uploads. Tick the TODOS.md item.

- [ ] **Step 6: Commit** `feat(http): time limit, concurrency cap and explicit body cap on /api/v1`

---

Notes for the executor: PRs #255 (`feat/hub-internals`) and #256 (`feat/history-pools`) are open and not merged; this branch starts from `origin/main` (`cfb6ecd0`). If #255 merges first and touches `api.rs`'s route list, merge `origin/main` in and keep its new routes in the short group.
