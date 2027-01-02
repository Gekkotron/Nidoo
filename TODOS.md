# TODOS

Running backlog of ideas and deferred follow-ups. Priority: **P1** = correctness or user-visible safety (do next), **P2** = polish or test coverage, **P3** = cosmetic or opportunistic.

## Climate engine v1 (landed on sc-critical-meissner-823c, 2026-10-22)

Spec: `docs/superpowers/specs/2026-10-22-climate-engine-design.md`. Plan: `docs/superpowers/plans/2026-10-22-climate-engine.md`.

- Follow-up designs, each its own brainstorm: shutters, comfort ↔ cost slider with prices, ML layers.

### Deferred follow-ups (from the SDD reviews; none blocks enabling the feature)

- **T8** unconfirmed entry expiry 120 s can turn a late-applied engine command into a hand change — Ruling: real but rare; holds the engine's own value (safe) — deferred.
- **T9** autumn repeated hour merges samples in micros_local (learning.rs:68) — Ruling: real, ≤1 h/year of evidence — deferred.
- **Final** overlapping learning sequences / manual learn_climate_zone bypasses claim_run — Ruling: practically unreachable, conclude is serialised — deferred.
- **Final** one failed re-assert right after reconnect turns drift into a hold after ~121 s — Ruling: never fights the user; frost overrides — deferred.

## Assistant v1 (branch feat/audio-assistant-mcp-tools, 2026-11-02)

Spec: `docs/superpowers/specs/2026-11-02-assist-design.md`. Plan: `docs/superpowers/plans/2026-11-02-assist.md`. Typed French sentences only; the items below are the direction, each its own brainstorm.

- [x] **P2** Speech in: "Hey Jarvis" on a satellite, Parakeet TDT 0.6B v3 + Silero VAD on the hub (sherpa-onnx), real turns, the reply spoken on that satellite with the room's music held. Spec: `docs/superpowers/specs/2026-11-04-speech-in-design.md`. Later: snapping misheard names to the house's names, a custom wake word.
- [x] **P2** Voice and security: before adding an alarm, lock, garage or entrance door intent, refuse it from a `satellite:` client (speech input) unless that intent is enabled for voice. Spec: `docs/superpowers/specs/2026-11-04-speech-in-design.md`. Decided 2026-11-09: shutters and windows are not part of this rule; voice opens them exactly like a typed sentence (garage, gate and door covers stay excluded from the Assistant everywhere). Done 2026-12-06: the voice gate (`nidoo-assist` `voice`) refuses, from a satellite, any plan that touches an alarm panel or siren, a lock, a garage, gate or door cover or a door switch; nothing is enabled for voice yet.
- [x] **P3** Speech out: Phonon (weights CC BY-NC: download, never bundle). Spec: `docs/superpowers/specs/2026-11-03-assist-tts-design.md`. The hub speaks on request; Assist does not speak its replies until the satellites exist.
- [ ] **P3** Satellites: ESP32-S3 boards streaming 16 kHz audio over MQTT.
- [ ] **P3** LLM fallback behind the same plan and safety layer, with tiny tools (the spike: 15/16 with three purpose-built tools, 0/3 with the raw MCP tools).
- [x] **P3** Learned shortcuts shared with the Android app; English sentences. Spec: `docs/superpowers/specs/2026-12-07-assist-learned-shortcuts-design.md`. Shortcuts live on the hub, so the phone (which sends its text to the hub) shares them; English sentences had already shipped.
- [ ] **P3** The floating button opens the conversation as a panel over the page instead of navigating.

## Sound (`nidoo-sound`): future ideas

What `nidoo-sound` does not support yet (see Supported features in `crates/nidoo-sound/README.md`). Each is its own brainstorm.

- [ ] **P3** Music per room: several inputs, each played on a chosen set of rooms (Sendspin groups), instead of one source in every room; pick the rooms from Nidoo.
- [x] **P3** Compressed audio to the satellites (FLAC, which the Sendspin spec asks servers to offer): less Wi-Fi than raw PCM (about 1.5 Mbit/s per satellite today). Done 2026-12-08: `nidoo-sound` sends FLAC (48 kHz, stereo, 16 bit, one frame per 20 ms chunk) to players that list it before PCM; the satellite configs list `codecs: [flac, pcm]`, so satellites need a reflash to get it. The Mac satellite keeps PCM.
- [ ] **P3** Pairing: pair each player instead of the shared unpaired-access key, so only paired players can play and a man in the middle on the LAN is shut out.
- [ ] **P3** Advertise `_sendspin-server._tcp`, so players that only dial advertised servers find the service, without giving two connections to a player that both advertises and dials.
- [ ] **P3** Controller and metadata roles, and `group/update`: now-playing title and artwork on the players, play, pause and next from them.

## Other backlog ideas (unrelated to dashboards)

### Homey-gap features

- [ ] Category views — the Home grouped by what a device *does*, not just by room. Not started (the `feat/category-views` branch is gone).

### Hub & web polish

- [x] Dashboard-wide search bar — the current search is only on the Z2M diagnostics screen (`screens/devices.rs`); add an equivalent on the dashboard/Home so any entity can be found by name across rooms. Done on branch feat/dashboard-search (2026-11-02).
- [ ] Address the ~47 deferred minors from the flow-canvas redesign SDD ledger (`.superpowers/sdd/2026-10-20-flow-canvas-redesign/`).
- [ ] Housekeeping: cap/clean `target/` so it stops filling the disk.

### Flows

- [x] Bulk actions on the Flows page — replaced by flow labels and choices: tag flows, then turn a label's flows on or off, or pick a label in a choice (winter/summer). Spec: `docs/superpowers/specs/2026-11-10-flow-labels-design.md`. Done on branch feat/flow-labels (2026-11-10).
- [ ] Switch a flow label by voice — "passe en mode été" through the Assistant; the hub and MCP already switch labels (`switch_flow_label`). Out of scope of the labels spec; needs its own brainstorm.
- [ ] Android app support for flow labels — the app does not read or write a flow's `labels`, the label catalog or the label switch yet; the hub contract is additive.
- [ ] Automatic room detection for flows — suggest a flow's `area` from its trigger and action entities instead of leaving it unassigned; today the room is set by hand only.
- [ ] Android app support for a flow's `area` — the app does not read or write it yet; the hub and web UI do.
- [ ] Android app: localise `hub.restarted_unexpectedly` and the `service.unreachable` / `service.reachable_again` texts for the new services `broker`, `zigbee2mqtt` and `database` (the hub sends the keys with their arguments; see [System health](docs/users/system-health.md)).

## Backup and restore v1 (branch feat/backup, 2026-11-11)

Spec: `docs/superpowers/specs/2026-11-11-backup-design.md`. User docs: `docs/users/backup.md`. Each item below is its own brainstorm.

- [ ] **P2** More destinations: SFTP, FTPS, SMB, S3-compatible storage, a folder on the hub host. Each is a new way to send, list and fetch a file, not a new format.
- [ ] **P3** MCP tools `run_backup` and `get_last_backup`.

## Security audit (2026-11-17)

Found by a read-only audit of `main` (31134e23). The documented v1 posture (no login on HTTP, WebSocket and MCP; see [Security](docs/users/security.md)) is not repeated here: these go beyond it. Most broker items share one fix, an ACL with one user per client. Line numbers are as of that commit.

- [x] **P1** `GET /api/v1/setup/mobile-code` returned the broker, Frigate and gateway passwords to any web page open in a LAN browser (CORS `*`). It now answers `403` to a cross-origin page (`Sec-Fetch-Site`, else `Origin` vs `Host`); curl and scripts still get it (#204).
- [ ] **P2** The phone setup code still carries the secrets in clear: a DNS-rebinding page and any non-browser LAN client can read it. Swap them for a one-time, short-lived token the app exchanges; refusing rebinding needs the list of names the hub is reached by (plan with auth).
- [x] **P1** The bundled Mosquitto ships an ACL and the phone app gets its own `nidoo-app` login, denied the push notification topics, `nidoo/alarm/settings`, `nidoo/flow_labels` and `$SYS`; the setup QR carries it (#205).
- [x] **P1** The rest of the broker split: the bundled broker now has one login per client (`nidoo-z2m`, `nidoo-sound`, `nidoo-frigate` next to the hub's and the app's), each limited to its own trees and discovery, kept off the push, flow, alarm and climate trees. An upgrade adds them without cutting anyone off and moves nidoo-sound by itself; Settings → System lists the clients still on the hub's login and changes its password once they have moved. The satellites never logged into the broker.
- [ ] **P2** TLS on the bundled broker: the logins still travel in clear on 1883. A listener on 8883 with a CA generated into `data/`, clients pinned to it (Zigbee2MQTT, Frigate, the ESP devices), then 1883 on localhost only.
- [x] **P1** A forged push reply disarmed the alarm: any `alarm-` id was accepted while armed. Only ids of open alerts disarm now, and an old notification no longer disarms an alarm armed again since (#206).
- [ ] **P2** The panel command topic (`<alarm prefix>/panel/set`) disarms with no source check (`alarm/hub.rs:326`), and the app login needs it, so the ACL cannot deny it. Since the broker split only the hub's and the app's logins can publish there. Documented in `security.md` (#206). Options: move the app to another path, or a hub-checked / signed disarm.
- [x] **P1** SSRF with read-back on `GET /entities/{id}/picture`: the fetch now refuses loopback, link-local, unspecified, multicast and broadcast addresses after resolving, pins the checked IPs, exempts only the Frigate origin, serves `image/*` replies only, and every picture reply carries `Content-Security-Policy: sandbox` (#207).
- [x] **P3** Picture fetch leftovers (#207 review): the 10 s deadline now covers the DNS lookup too; NAT64 / 6to4 / Teredo addresses are judged by the IPv4 address they carry (and `64:ff9b:1::/48` is refused); the hub's own HTTP port is refused on any local address. Private ranges stay reachable for a blind GET on purpose (LAN cameras need them).
- [x] **P2** Covers with no `device_class` count as shutters for the Assistant, so "ouvre les volets" opens a garage door discovered without a class (`nidoo-api/src/ambiances.rs:319`). Fixed in #209: an unclassed cover is a shutter only once marked as one; the covers already in the house were marked once by a migration.
- [ ] **P2** Push: any broker publisher can register its own FCM token (and receive every alarm and camera alert), send any push, or delete real tokens (`nidoo-push/src/tokens.rs:45`, `service.rs:144-205`). The token list is capped at 32 installs and broker alerts are rate-limited per source. Since the broker split only the hub's and the app's logins can write `nidoo/push/#`; the app login (in the setup QR) still can register tokens and send replies.
- [x] **P2** minijinja templates from discovery run with no fuel: a retained `value_template` with nested loops spins a thread on every message and survives restarts (`nidoo-core/src/template.rs:61`). Each render now gets 50 000 instructions of fuel, templates are capped at 16 KiB and output at 64 KiB.
- [x] **P2** nidoo-sound PCM input (4953), HTTP API (4954) and the satellites' Sendspin socket took any LAN peer; a newer connection replaced the live one, so anyone played audio in every room or set volume 100. Now a different device cannot take over a stream that is playing, the HTTP API listens on `127.0.0.1` unless `http_bind` opens it, and the Mac satellite pins the first server that completes the Noise handshake and replaces its connection only after a full handshake. WebSocket messages are capped at 128 KiB and pending handshakes are capped too (#212).
- [ ] **P3** Sound leftovers: the PCM input still plays from any LAN device when nothing is playing (the casting app cannot send a key), and the ESP32 satellites use Sendspin's unpaired (Sentinel) key, so any LAN peer can be their server. Real Sendspin pairing on both ends would close both.
- [x] **P2** `POST /api/v1/assist/stt/key` minted a new satellite key for any caller: it cut every real satellite off and handed out a key to forge speech. Replacing a key now needs the current one (`{"current": …}`, else `403` and the key stays); only the first key needs nothing, made under a lock so two cannot race. **Replace key** asks for it.
- [x] **P2** Flows are retained on the broker: any publisher can add or replace flows with `command`, `speak` and `notify` nodes; entries and payloads are unbounded (`flows/store.rs:61-100`). The app's login is now denied `nidoo/automation/#`: the bundled ACL has it, and `init-bundled` adds it once to the `nidoo-app` section of an upgraded install's ACL, edited or not (a reload of the broker applies it), a flow payload is capped at 256 KiB (a bigger one is kept as an invalid entry, unparsed) and the store at 500 flows (a new id past that is refused; saving through the API says so).
- [ ] **P3** The hub container runs as root with host networking (no `USER` in the Dockerfile). Add a non-root user and `chown` `./data` in `init-bundled`.
- [ ] **P3** FCM `token_uri` comes from the uploaded service-account JSON with no host check (`nidoo-push/src/fcm.rs:40`): pin `https://oauth2.googleapis.com/token`.
- [x] **P3** `POST /setup/test/{mqtt,database,frigate}` worked as an unauthenticated LAN port scanner, and `test/database` ran migrations on any database given. The connection tests (and the probe of `PUT /setup/{mqtt,database}`) now share a rate limit, 10 in a row then one every 6 s (`429` with `Retry-After`), and `test/database` only reads; the migrations run when the database is saved. Auth for them is in the "When auth lands" line below. Left: `POST /backup/test` and `POST /setup/restore/ftp/list` still connect to any FTP address unlimited.
- [x] **P3** `/ws`: no `Origin` check, no connection cap, axum's default message size. The in-memory picture store has no total cap (5 MiB per entity, any number of entities): use an LRU by bytes. Done 2026-12-17: `/ws` refuses an `Origin` whose host is not the `Host` (403), caps open sockets at 64 (`Limits::ws_clients`, 503) and frames at 64 KiB; the picture store is an LRU capped at 64 MiB (`pictures.rs`).
- [ ] **P3** Alerts carry attacker-chosen `image_url` / `video_url` that the browser loads when not on the Frigate origin (`alert_detail.rs:64-72`): allow http(s) on the hub or Frigate origin only.
- [ ] **P3** One `voice_key` is shared by every satellite, and `last_hub_ctr` is memory-only, so a reboot reopens a short replay window (`nidoo-satellite/src/voice.rs:70-85`). Per-satellite keys.
- [ ] **P3** Backup routes have no login: anyone on the LAN can start a restore or change the FTP target; plain FTP sends the FTP login in clear (the backup file itself is encrypted).
- [ ] When auth lands: put `/setup/*`, `/settings/*`, `/backup/*`, `/assist/stt/key` behind it; restore MCP's Host allowlist (`disable_allowed_hosts()` in `mcp/mod.rs`); replace `CorsLayer::permissive()`; CSRF tokens if the session is a cookie.
- [x] Run `cargo audit` in CI (no dependency scan was done). The `dependency advisories` job runs `cargo deny check advisories` on both workspaces; updates fixed the open advisories (suppaftp 13 for the FTP command injection, rumqttc without its unused TLS), and `deny.toml` lists the three left with their reasons.
- [ ] **P3** Move off `chrono` and `chrono-tz`, unmaintained (RUSTSEC-2026-0543, RUSTSEC-2026-0555, ignored in `deny.toml`); `jiff` is the suggested replacement. sqlx, rmcp, schemars and croner still pull in chrono, so the ignore stays until they move too.

## Home Assistant gaps (2026-11-17)

What a Home Assistant user misses in the first week. Each is its own brainstorm.

- [x] **P1** Prebuilt images: CI only tests and builds the docs, so every install and update compiles the workspace on the home server. Publish multi-arch images to `ghcr.io` on release, let `compose.yml` pull them, and show "update available" in the web UI. Spec: `docs/superpowers/specs/2026-12-06-prebuilt-images-design.md`. Done on branch feat/prebuilt-ghcr-images (2026-12-06).
- [x] **P1** A Home Assistant bridge: read entities and send commands over HA's WebSocket API, so Z-Wave JS, Matter, Hue, Shelly, Sonos and cloud integrations show up. Lets HA users run Nidoo beside HA instead of migrating. Spec: `docs/superpowers/specs/2026-12-06-home-assistant-bridge-design.md`. Done on branch feat/home-assistant-websocket-bridge (2026-12-06).
- [x] **P2** Flow triggers: a `for` duration on `trigger.state` ("no motion for 5 min") and numeric above/below crossings. Spec: `docs/superpowers/specs/2026-11-20-state-trigger-hold-crossing-design.md`. Done on branch feat/state-trigger-hold-crossing (2026-11-20).
- [ ] **P2** Flow triggers: a webhook trigger, a raw MQTT topic trigger.
- [ ] **P2** Flow actions: an HTTP request, reusable scripts (a flow called from flows, with parameters). The MQTT publish (`action.mqtt_publish`) is done 2026-12-23 (T-803).
- [ ] **P2** Notification channels beyond Android/FCM: ntfy, Telegram, email (SMTP). Also an iOS answer (ntfy covers it). ntfy done 2026-12-23 (T-802): a second channel beside FCM, set up under Settings → Notifications. Telegram and SMTP are still to do.
- [ ] **P2** Users and login, with long-lived tokens for MCP and scripts (the fix behind most of the security list).
- [x] **P3** Flows as files: export and import a flow (or all) as JSON, so they live in git like HA's YAML. Done 2026-12-17 (T-043): `GET /api/v1/flow-files/export`, `POST /api/v1/flow-files/import`, Export and Import on the Flows page. A shared catalogue (HA blueprints) is still to do.
- [x] **P3** English sentences for the Assistant (French only today). Done 2026-12-10 (T-460): English sentences had shipped with the screen's language; now a sentence is read and answered in the language it is written in, whatever the screen's (`nidoo-assist` `sentence_lang`), and a satellite speaks an English answer with the English voice when there is one.
- [ ] **P3** A documented Grafana setup on the TimescaleDB history (a ready dashboard JSON).

## Project review (2026-11-27)

Found by a read-only review of the hub, the web UI and CI at v0.1.12, filtered against the lists above. Items marked *(unchecked)* come from a grep only: confirm in the code before starting. Each feature is its own brainstorm.

### Hub robustness

- [x] ~~**P1** History retention~~: declined 2026-11-27. Real growth is about 22 MB a week (1.1 GB a year), and every raw row is kept on purpose: no `keep_days`, no `drop_chunks`. The 8.9 GB live database is mostly index bloat: about 40 compressed chunks (2026-01-15 to 10-15) each keep a ~200 MB index on their empty uncompressed heap, about 7 GB in all, likely left by the history backfill. Rebuilt on 2026-12-02 with `REINDEX TABLE` on those 40 chunks (no data lost): the database went from 9.3 GB to 2.3 GB. A future backfill into compressed chunks can leave the same bloat; the same `REINDEX` fixes it.
- [x] ~~**P1** A real readiness check~~: done differently, see `docs/superpowers/specs/2026-12-01-hub-internals-design.md` (internals tiles in System health; no `/health/ready` or `/metrics`).
- [x] ~~**P1** Bounded engine and push queues~~: already bounded, see the Non-goals of `docs/superpowers/specs/2026-12-01-hub-internals-design.md`.
- [x] ~~**P2** Supervised background tasks~~: done, a failed core task restarts the hub and shows in the restart list, see `docs/superpowers/specs/2026-12-01-hub-internals-design.md`.
- [x] **P2** A separate pool for the history writer and a `statement_timeout` on reads (done 2026-12-02): every `Db` now has a read pool (4 connections, statements cut at 30 s) and a background pool (2, no limit) for the writer, the rollup, migrations, backup and restore. The drop risk was smaller than stated: the writer re-queues a batch it cannot write and drops only past its 100,000-row buffer (about 11 hours at the live rate).
- [x] **P3** Generic HTTP limits: only the restore and TTS upload routes capped the body; no global timeout, concurrency limit or default body cap on `/api/v1`. Done on branch feat/http-limits (2026-12-02): a 30 s time limit and a 64-request cap on every `/api/v1` route except the camera stream, the backup downloads and the TTS upload, and an explicit 2 MiB body cap. Spec: `docs/superpowers/specs/2026-12-02-http-limits-design.md`.
- [x] ~~**P3** Pagination on `/alerts`, `/assist/turns`, `/flows` and the MCP `list_entities` and `list_alerts`~~: done 2026-12-04. The MCP `list_entities` was already paged and `list_alerts` already had a `limit`; `/alerts` and `/flows` got an optional `limit`; `/assist/turns` got `before` (a turn id) and `more`, and the chat got a "Load older turns" button. Spec: `docs/superpowers/specs/2026-12-04-assist-turn-pagination-design.md`.
- [x] ~~**P3** Config validation reports one problem at a time~~: done 2026-12-04. Every problem is reported with the settings section that fixes it, and a hub whose settings fail validation starts in repair mode instead of exiting, with the web UI listing the problems, see `docs/superpowers/specs/2026-12-04-config-repair-mode-design.md`. `nidoo check-config` was dropped: the config lives in the database and is edited in the web UI, and every save is already checked, so there is no file to check.
- [x] ~~**P3** MCP and REST parity~~: done 2026-12-04. The history and settings gaps were already closed. Added 8 MCP tools (dashboards, assist turns, `preview_schedule`), a "REST only on purpose" list in `mcp-tools.md`, and tests that `mcp-tools.md` lists every tool and `http-api.md` lists every route. No OpenAPI document was made. Spec: `docs/superpowers/specs/2026-12-04-mcp-rest-parity-design.md`.

### Code structure

- [x] **P3** Split the largest hub files: `crates/nidoo/src/hub.rs` (2,500 lines), `flows/engine.rs` (2,528, with a `run_node` of about 400 lines: one handler per node kind), `http/api.rs` (1,415: one file per domain), `crates/nidoo-assist/src/plan.rs` (2,282). Done 2026-12-08: each is now under 720 lines, the rest moved unchanged into submodules: `hub/` (ingest, connection, views, commands, group_ops, areas, stores), `flows/engine/` (timers, off_peak, events, nodes, triggers, logic, actions, climate; `run_node` dispatches to one handler per node kind), `http/api/` (one file per domain) and `nidoo-assist/src/plan/` (lights, covers, switches, media, vacuum, speaker, reading, setpoint).
- [x] **P3** Split the largest web files: `screens/flow_canvas/settings.rs` (3,091 lines, continue the split by node type), `screens/settings.rs` (1,237), `screens/alarm_settings.rs` (1,213), `components/history_chart/view.rs` (1,157). Done 2026-12-09: each is now under 800 lines, the rest moved unchanged into submodules: `flow_canvas/settings/` (fields, trigger, if_node, switch, ask, notify, flow_ops, command; `kind_fields` dispatches to one function per node kind), `screens/settings/` (page, pages, snippets, widgets), `screens/alarm_settings/` (one file per section) and `history_chart/view/` (overlay, series, bars, pointer).
- [x] **P3** One dialog and confirm primitive in the web UI *(unchecked)*: the same confirm is hand-built in `screens/group_sheet_v2.rs:333`, `screens/flows/label_manager.rs:266` and `screens/flows/room_menu.rs:367` beside `components/confirm.rs`; `role="dialog"`, `aria-modal` and `aria-labelledby` are set in some places only. Done 2026-12-16: `components/confirm.rs` `ConfirmDialog` (an `alertdialog` named by its prompt through a unique `aria-labelledby` id) replaces the three hand-built confirms; `Popup` names its `<dialog>` by its title.
- [ ] **P3** A shared fetch helper for the web UI *(unchecked)*: 245 `spawn_local` calls and no `Resource`; loading and error states are rebuilt per screen. A `use_fetch` giving loading, ready or error with a retry.
- [ ] **P3** i18n structure: `enum Lang { En, Fr }` with `("en", "fr")` tuples (`crates/nidoo-web/src/i18n/mod.rs:81`), so a third language touches 30+ files. Per-language tables or a generated catalogue.

### Web UI

- [x] **P2** An "offline, reconnecting" banner *(unchecked)*: the connection state shows only in the sidebar badge (`crates/nidoo-web/src/ws.rs:26-76`), hidden in the drawer on a phone. Disable the dashboard cards while offline. Done 2026-12-13: a banner over the screen (`components/connection_banner.rs`, in the shell so a phone sees it) while the link is down or being retaken after it was up; the dashboard widgets grey out and stop taking taps meanwhile.
- [x] **P2** Release profile for size: `[profile.release]` only sets `incremental = true` (`Cargo.toml:67`); try `lto`, `opt-level = "s"` and `codegen-units = 1` for the wasm bundle. Measure the bundle first. Done 2026-12-13: a `wasm-release` profile (fat LTO, `codegen-units = 1`, `opt-level = "s"`) that `trunk build --release` selects (`data-cargo-profile-release` in `index.html`, so `trunk serve` stays on the dev profile); the wasm went from 19.8 MB to 13.6 MB (brotli 4.08 to 3.09 MB, gzip 6.02 to 4.22 MB). The native hub keeps `release`.
- [x] **P3** The devices page renders every row *(unchecked)*: add a render cap or windowing for houses with 300+ devices. Done 2026-12-16: the list shows 60 rows, with a "Show 60 more" button; a new search starts over at 60.
- [x] **P3** A test that the docs list every dashboard widget kind and span (`nidoo_core::dashboard::WidgetKind` against `docs/users/web-ui.md`). Done 2026-12-09: `web-ui.md` has a widget table (kind, sizes) that `nidoo-core/tests/dashboard_docs.rs` checks against `WidgetKind::ALL` and `allowed_spans`; it added the missing media player row.

### CI and release

- [x] Dependabot for Cargo (hub and `satellite/mac`), GitHub Actions and `website/` npm: `.github/dependabot.yml`, weekly, minor and patch bumps grouped; `tools/ci/dependabot-check.sh` keeps every lock file covered.
- [x] **P2** Fix the known flakes instead of re-running them: `engine_catch_up::link_back_catches_up_skipped_tick` (clock), the `tts_speech` 404 test. Done 2026-12-13: the catch-up test uses an hourly cron 3 min ahead of the clock (a `*/5` one collided with its own boundary); the 404 test no longer pauses tokio's clock over real sockets (expiry is a paused-clock unit test on `Clips`); `ambiances_page::pin_and_move_write_through_put` polls for the PUTs instead of a fixed 50 ms settle (it failed in job "web UI browser tests (1/3)" while `ambiances_page.rs` was the second test file; the file has run in (2/3) since `about_update.rs` arrived in #268).
- [ ] **P2** The "web UI browser tests (1/3)" ~10 min renderer timeout: split from the flake item above, which did not fix it. Not reproduced locally (2026-12-13); the ambiances PUT fix does not explain it. The one captured log (2026-11-20) hung in `--test ambiances_page`, back when that file ran in (1/3); it runs in (2/3) now, so a (1/3) timeout now would come from another file. Capture which test is running when the renderer times out, then fix that test.
- [x] **P3** A GitHub release with generated notes for each `v*` tag: the version bump tags every merge but nothing lists what changed. Already done: the `release` job of `images.yml` runs `gh release create <tag> --verify-tag --generate-notes --title "Nidoo <tag>"` once that tag's images are on ghcr.io (releases "Nidoo v0.1.86" onward). It must stay there, not in `version.yml`: `images.yml` skips a tag that already has a release, and the hub's update check reads releases/latest, so a release has to mean the images can be pulled.
- [x] **P3** `cargo check` the `satellite/mac` workspace in CI: it is its own workspace and breaks silently on a `nidoo-satellite` API change. Done 2026-12-16: the `satellite-mac` job in `ci.yml` runs `cargo check --locked --all-targets` on it from a macOS runner.
- [x] The "cap/clean `target/`" item above is obsolete: builds go to the shared scratch folder.

### New features

- [ ] **P2** Energy cost in currency: tariffs are modelled (`crates/nidoo-core/src/energy/tariff`) but nothing has a price. A peak, off-peak and export price setting, cost per day and month, savings from solar. The prerequisite of the comfort ↔ cost slider.
- [x] **P2** Device health digest *(unchecked)*: low battery, silent for N days, weak link, as a report, an MCP tool, a flow trigger and a push. The devices page already shows battery and link quality; "last seen" is missing. Done 2026-12-17 (T-061) except the flow trigger: `nidoo_api::health` judges the devices (battery ≤ 20 %, silent ≥ 3 days, link < 30, offline); `GET /api/v1/devices/health` and the MCP tool `device_health` are the report; the device sheet shows **Last seen** (`DeviceView.last_seen`); with **Notify me** on, an hourly watch (`health_watch.rs`) pushes one replaceable alert when the set of unhealthy devices changes.
- [ ] Android app: localise `devices.need_attention`, the device health push (arguments `n`, `names`, `more`, `low_battery`, `silent`, `weak_link`, `offline`; see [Push notifications](docs/users/push-notifications.md#device-health-pushes)).
- [x] **P3** `trigger.device_health` flow node: fire when a device enters the health digest (low battery, silent, weak link, offline). Split from the device health digest; a trigger touches the model, validator, engine and the web flow editor (see #219). Done 2026-12-23 (T-801): the hourly health watch tells the flow engine what entered, with `reasons`, `device` and `area` filters and `{trigger.name}` / `{trigger.reason}` placeholders.
- [x] **P2** Installable PWA: no manifest or service worker in `crates/nidoo-web/index.html`. A manifest and a service worker caching the hashed assets, `index.html` network-first. Opens web push, an iOS answer without a native app. Done 2026-12-14: `manifest.webmanifest` + `sw.js` (hashed assets cache-first, the page network-first, API/WS/MCP untouched) copied by Trunk and registered from `index.html`.
- [x] **P2** CSV export from the history page, the energy day chart and the daily bars (the only download today is the backup file). Done 2026-12-13 (T-063): an **Export CSV** button under the history page chart (lines and daily/monthly bars) and under the Energy tab's grid day chart; built in the browser from the data on screen (`crates/nidoo-web/src/csv.rs`).
- [ ] **P2** Persisted flow runs and a dry run: runs are kept in memory only (`crates/nidoo/src/flows/store.rs:42`) and a restart loses them; nothing simulates a flow against a given state without sending commands.
- [ ] **P2** Flow nodes: write a virtual entity (variable, counter), an on-error output; check whether `limit` covers debounce and throttle.
- [ ] **P3** Person and presence model *(unchecked)*: presence is the ping-based network watch only. A "who is home" entity from the phone ping and the app, and a `trigger.presence`.
- [ ] **P3** Calendar trigger *(unchecked)*: ICS import (school holidays, bin collection), a `trigger.calendar` and an "is a holiday" condition for wake-up and heating.
- [ ] **P3** More widgets: alarm panel, ambiance button, weather, solar, media player, vacuum, note, clock, gauge. Done: media player; vacuum and switch 2026-12-23.
- [ ] **P3** Flow canvas *(unchecked)*: multi-select (shift-click or marquee), copy and paste of a group of nodes into another flow, find a node, filter runs (failed only, by node).
- [x] **P3** Dashboards: duplicate, export and import as JSON, undo while editing. Done 2026-12-17 (T-070): the settings sheet has **Duplicate** and **Export as JSON**, the sidebar **Import a dashboard**, and the edit toolbar undo and redo (`nidoo_core::dashboard::share`, `dashboards/edit.rs`).
- [ ] **P3** History chart: drag to zoom and pan; event markers (flow runs, door opens, restarts) over a sensor line.
- [ ] **P3** Entity management at scale *(unchecked)*: multi-select on devices and entities to move room, hide or rename; a list of stale entities.
- [x] **P3** In-app log viewer (level filter, copy) on the System page. Done 2026-12-18: Settings → System → Logs shows the last 1000 lines the hub logged (`GET /api/v1/system/logs`), with a level filter, refresh and copy.
- [x] **P3** Search beyond devices: flows, ambiances, dashboards and settings pages. Done 2026-12-18: `/search` lists the matching dashboards, flows, ambiances and Settings pages as a "Pages" section of links under the device cards (10 per kind).
- [ ] **P3** Config export as one plain JSON for git, beside the encrypted backup *(unchecked)*.
