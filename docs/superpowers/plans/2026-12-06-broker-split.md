# Broker split Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One broker login per client on the bundled Mosquitto, a panel that lists the clients still on the hub's login, and a button that changes the hub's password.

**Architecture:** `init-bundled` writes the new logins and a per-user ACL (appending sections on upgrade); nidoo-sound reads its login from `bundled.json`; the hub parses the broker's connect log lines into a tracker, serves `GET /api/v1/setup/broker`, and rotates its own password through a pending password that a 10 s watcher adopts once the broker accepts it.

**Tech Stack:** Rust (axum, rumqttc, serde), Leptos web UI, Mosquitto 2.0.22.

**Spec:** `docs/superpowers/specs/2026-12-06-broker-split-design.md`

## Global Constraints

- Login names: `nidoo` (hub, `bundled.mqtt_user`), `nidoo-app`, `nidoo-z2m`, `nidoo-sound`, `nidoo-frigate`.
- No secret in any API body, log line, error or UI string; errors use fixed text.
- `init-bundled` never rewrites an ACL file a user may have edited, except the byte-identical #205 file under the rule in Task 1.
- All web strings go through `crates/nidoo-web/src/i18n` (French and English); `cargo test -p nidoo-web` (bare-text test) must pass.
- Checks: `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`, `cargo check -p {nidoo-core,nidoo-api,nidoo-web} --target wasm32-unknown-unknown`.
- Hub integration tests are modules of `crates/nidoo/tests/integration.rs`, not new binaries.
- Never `window.confirm`/`alert` in the UI.

## Review Focus

1. A second `init-bundled` run after an upgrade changes nothing (idempotent): Task 1 test `second_upgrade_changes_nothing`.
2. A hand-edited ACL that already has a `user nidoo-z2m` section keeps it untouched and gets no duplicate: Task 1 test `upgrade_keeps_an_existing_user_section`.
3. A `passwd` with a login the stack does not know (the user's own device) blocks the ACL replacement: Task 1 test `unknown_login_blocks_acl_replacement`.
4. A log line with a client id containing spaces or parentheses, or the older wording, does not mis-parse: Task 3 tests.
5. A broker restart while a rotation is pending: the watcher started at boot adopts the pending password (Task 5 test `boot_with_pending_starts_watcher` via `adopt_if_accepted` with a fake probe).

---

### Task 1: Broker files and `init-bundled`

**Files:**
- Modify: `crates/nidoo/assets/mosquitto.acl`, `crates/nidoo/assets/mosquitto.conf`
- Create: `crates/nidoo/assets/mosquitto.acl.v1` (the #205 file, byte for byte, from `git show 3c92a132:crates/nidoo/assets/mosquitto.acl`)
- Modify: `crates/nidoo/src/setup/bundled.rs`, `crates/nidoo/src/setup/bundled/tests.rs`, `crates/nidoo/src/main.rs` (CLI message), `crates/nidoo/tests/init_bundled.rs` if it asserts file contents

**Interfaces — Produces:**
- `Bundled.logins: BTreeMap<String, String>` (serde default, skip if empty), `Bundled.pending_mqtt_password: Option<String>`, `Bundled.pending_since: Option<i64>` (serde default, skip if none; Debug hides passwords).
- `pub const CLIENT_LOGINS: [&str; 3] = ["nidoo-z2m", "nidoo-sound", "nidoo-frigate"];`
- `pub fn login(&self, name: &str) -> Option<&str>` on `Bundled`.
- `InitOutcome::LoginsAdded` (an upgrade that added any client login or ACL section).
- `pub fn passwd_path(dir: &Path) -> PathBuf` (`<dir>/mosquitto/config/passwd`) and `pub fn replace_passwd_line(dir: &Path, user: &str, password: &str) -> anyhow::Result<()>` (other lines kept, private atomic write) for Task 5.
- `pub fn write_bundled(dir, &Bundled)` made `pub`.

ACL text: exactly the spec's sections, with the hub-only deny list after `nidoo-z2m` and `nidoo-sound`. Each section starts with `user <name>` and ends at the next blank line + `user`, so it can be extracted by name for appending. `mosquitto.conf` gets `log_dest topic` after `log_dest stdout`.

- [ ] **Step 1: Failing tests** in `bundled/tests.rs`:
  - `fresh_install_writes_every_login`: `passwd` has 5 lines (`nidoo:`, `nidoo-app:`, `nidoo-z2m:`, `nidoo-sound:`, `nidoo-frigate:`); `bundled.json` `logins` has the 3 client names with 24-char passwords; `acl` == `MOSQUITTO_ACL`; conf contains `log_dest topic`.
  - `upgrade_from_205_replaces_unmodified_acl`: dir with #205 bundled.json (app login set), `acl` = v1 text, passwd with `nidoo` and `nidoo-app` → outcome `LoginsAdded`, `acl` == new shipped, passwd keeps the two old lines verbatim + 3 new.
  - `unknown_login_blocks_acl_replacement`: as above plus `heater:$7$…` in passwd → acl == v1 text + appended `user nidoo-z2m`, `user nidoo-sound`, `user nidoo-frigate` sections; `heater:` line kept.
  - `upgrade_keeps_an_existing_user_section`: custom acl containing `user nidoo-z2m\ntopic readwrite zigbee2mqtt/#\n` → only sound and frigate sections appended; exactly one `user nidoo-z2m` line.
  - `upgrade_appends_log_dest_once`: conf without `log_dest topic` gets it once; a conf with `log_dest topic` unchanged.
  - `second_upgrade_changes_nothing`: run twice; second → `Kept`, every file byte-identical.
  - `replace_passwd_line_keeps_others`.
- [ ] **Step 2:** `cargo test -p nidoo --lib setup::bundled` → FAIL.
- [ ] **Step 3:** Implement. Upgrade order: app login (existing `add_app_login` when missing), then client logins, ACL rule, conf line, then `write_bundled` last.
- [ ] **Step 4:** Same command → PASS; plus `cargo test -p nidoo --test integration init_bundled`.
- [ ] **Step 5:** Manual ACL check on the local broker (`/opt/homebrew/sbin/mosquitto`, a scratch dir, port 18841): `nidoo-z2m` and `nidoo-sound` publishes to `nidoo/push/notification/x`, `nidoo/automation/f`, `nidoo/alarm/panel/set` are not delivered to a hub subscriber; `nidoo-z2m` on `nidoo/sensor/0xab/t/config` and `zigbee2mqtt/x` are. Record the result for the PR.
- [ ] **Step 6:** Commit `feat(broker): one login per client in the bundled broker`.

### Task 2: nidoo-sound uses its own login

**Files:** Modify `crates/nidoo-sound/src/config.rs` (+ its tests module), `crates/nidoo-sound/src/main.rs` (startup log) if it logs `broker_from_hub`.

**Interfaces — Consumes:** `bundled.json` at `<data_dir>/bundled.json` with `mqtt_user` and `logins["nidoo-sound"]` (Task 1). nidoo-sound does not depend on the `nidoo` crate: read the two fields with a local serde struct.
**Produces:** `SoundConfig.broker_login: BrokerLogin` (`#[serde(skip)]`, enum `None | Hub | Own`), replacing `broker_from_hub`.

- [ ] **Step 1: Failing tests** (figment `Jail`, as existing tests): `bundled_sound_login_replaces_hub_login` (hub.json user `nidoo` + bundled.json `mqtt_user: nidoo`, `logins: {"nidoo-sound": "s"}` → user `nidoo-sound`, password `s`, `Own`); `env_login_still_wins`; `other_hub_user_keeps_hub_login` (hub user `hub` ≠ bundled `nidoo` → hub login, `Hub`); `no_bundled_file_keeps_hub_login`.
- [ ] **Step 2:** `cargo test -p nidoo-sound config` → FAIL.
- [ ] **Step 3:** Implement: merge the sound login into the `mqtt` defaults layer before TOML/env.
- [ ] **Step 4:** PASS. Commit `feat(sound): use its own broker login on the bundled broker`.

### Task 3: Connect-line parser and tracker (`nidoo-watchdog`)

**Files:** Create `crates/nidoo-watchdog/src/clients.rs`; modify `crates/nidoo-watchdog/src/lib.rs` (`pub mod clients;`).

**Interfaces — Produces:**
```rust
pub struct Connect { pub client_id: String, pub address: String, pub user: Option<String> }
pub fn parse_connect(line: &str) -> Option<Connect>;
#[derive(Serialize, Deserialize, Default, Clone)]
pub struct ClientLog { pub since: i64, pub clients: BTreeMap<String, Seen> }
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Seen { pub user: Option<String>, pub address: String, pub seen: i64 }
impl ClientLog {
    pub fn new(since: i64) -> ClientLog;
    /// true when the file must be saved (new client, or user/address changed)
    pub fn record(&mut self, c: Connect, now: i64, skip: &[&str]) -> bool;
    /// clients whose latest user == `user`, newest first
    pub fn on_login(&self, user: &str) -> Vec<(String, Seen)>;
}
pub const CLIENTS_CAP: usize = 200;
```
Line format: optional `<digits>: ` prefix, then `New client connected from <addr> as <id> (<flags>, u'<user>').`; the id is everything between ` as ` and the last ` (`; `<addr>` drops the `:<port>` (IPv6 `[::1]:p` → `::1`); no `u'…'` → `user: None`.

- [ ] **Step 1: Failing tests:** the exact line from the spec (with and without the timestamp prefix) → id, `192.168.1.61`, `Some("nidoo")`; an id with spaces and `(x)` in it; a line without `u'`; a `Client X disconnected.` line → None; `record` returns false for an unchanged reconnect and true for a changed user; cap drops the oldest `seen`; `skip` ids ignored; `on_login` order.
- [ ] **Step 2:** `cargo test -p nidoo-watchdog clients` → FAIL. **Step 3:** implement. **Step 4:** PASS. **Step 5:** Commit `feat(watchdog): parse broker connect lines into a client log`.

### Task 4: Hub tracker wiring and `GET /api/v1/setup/broker`

**Files:**
- Create `crates/nidoo-api/src/broker.rs` (+ `pub mod`/re-export in `lib.rs`), `crates/nidoo/src/broker.rs` (tracker state: `BrokerClients`), `crates/nidoo/src/http/broker.rs` (routes); modify `crates/nidoo/src/hub.rs` (field, `extra_filters`, `on_message`), `crates/nidoo/src/http/mod.rs` (merge routes), `crates/nidoo/src/main.rs` (build it), `crates/nidoo/src/lib.rs`.
- Test: `crates/nidoo/tests/broker_http.rs` (module in `integration.rs`).

**Interfaces — Produces (`nidoo-api`, wasm-safe):**
```rust
pub struct BrokerView { pub bundled: bool, pub watching_since: Option<i64>, pub log_seen: bool,
    pub shared: Vec<SharedClient>, pub logins: Vec<String>, pub rotation: Option<RotationView> }
pub struct SharedClient { pub client_id: String, pub address: String, pub seen: i64 }
pub struct RotationView { pub since: i64 }
```
(`Serialize, Deserialize, Debug, Clone, PartialEq`.)
- `crates/nidoo/src/broker.rs`: `pub struct BrokerClients` holding `Mutex<ClientLog>`, the data dir, the hub user, the skip ids (`client_id`, `<client_id>-probe`), `AtomicBool log_seen`; `pub fn load(data_dir, hub_user, client_id, now) -> BrokerClients` (reads `broker-clients.json`, else `ClientLog::new(now)` saved at once); `pub fn on_line(&self, line: &str)` (sets `log_seen`, parses, records, saves with `write_private_atomic` when `record` says so); `pub fn view_parts(&self) -> (i64, bool, Vec<SharedClient>)`.
- `Hub::set_broker_clients(Arc<BrokerClients>)` (a `OnceLock`), set in `main` only when `bundled::load(data_dir)` exists and its `mqtt_user == cfg.mqtt.user`. Filter `$SYS/broker/log/N` added in `extra_filters` when set, unless the ACL watchdog filter matches that topic (`nidoo_watchdog::topic_matches`). In `on_message`, non-retained messages on a topic matching `$SYS/broker/log/N` go to `on_line`, independently of the ACL watchdog branch.
- `GET /api/v1/setup/broker` → `BrokerView`. `bundled` = tracker set; `logins` = `nidoo-app` (when set) + `bundled.logins` keys, sorted; `rotation` from `bundled.pending_since`. Without a tracker: `bundled: false`, everything empty.

- [ ] **Step 1: Failing tests:** unit tests in `broker.rs` (on_line with the hub's own id ignored; another id on `nidoo` listed; same id later on `nidoo-z2m` drops out; file survives a reload); `extra_filters` contains `$SYS/broker/log/N` only with a tracker, and not when the ACL watchdog filter is `$SYS/broker/log/#`; HTTP test: a hub with a tracker fed two lines → view lists one client, `logins` sorted, no field carries a password (assert the body has no `password`).
- [ ] **Step 2:** run → FAIL. **Step 3:** implement. **Step 4:** `cargo test -p nidoo --lib broker` and `cargo test -p nidoo --test integration broker_http` → PASS; wasm check of `nidoo-api`.
- [ ] **Step 5:** Commit `feat(hub): list the clients that still use the hub's broker login`.

### Task 5: Rotating the hub's password

**Files:** Create `crates/nidoo/src/broker/rotate.rs` (or `broker_rotate.rs`); modify `crates/nidoo/src/http/broker.rs`, `crates/nidoo/src/main.rs` (start the watcher at boot when pending), `crates/nidoo/src/setup/` write path if a helper is needed. Test: `crates/nidoo/tests/broker_http.rs`.

**Interfaces — Consumes:** Task 1 `replace_passwd_line`, `Bundled.pending_*`, `write_bundled`, `random_secret`; Task 4 routes and view; `setup::probe::mqtt(&MqttConfig) -> TestResult`; the hub.json write + restart path used by `PUT /api/v1/setup/mqtt` (`finish_write(.., true, |f| f.mqtt = Some(cfg))` or a `SetupCtx` helper extracted from it).
**Produces:**
- `pub async fn start_rotation(ctx: &SetupCtx) -> Result<(), RotateError>`; `pub async fn cancel_rotation(ctx: &SetupCtx) -> Result<(), RotateError>`;
- `pub async fn adopt_if_accepted<P, F>(ctx: &SetupCtx, probe: P) -> Result<bool, RotateError>` where `P: Fn(MqttConfig) -> F, F: Future<Output = bool>`: false while refused; on acceptance saves hub.json's password and `bundled.mqtt_password`, clears pending, triggers the restart, returns true.
- `pub fn spawn_watcher(ctx: Arc<SetupCtx>)`: every 10 s `adopt_if_accepted(.., probe::mqtt)`; ends on adoption or when nothing is pending.
- `RotateError::{NotBundled, AlreadyPending, NothingPending, NotRunning, Io}` → `409` (`Io` → `500`), fixed English messages.
- `POST /api/v1/setup/broker/rotate`, `DELETE /api/v1/setup/broker/rotate` → `BrokerView`.

- [ ] **Step 1: Failing tests:** POST without bundled login → 409; POST → passwd's `nidoo:` line changed, others identical, `bundled.json` has `pending_since`, hub.json password unchanged, view `rotation` set, body has no password; second POST → 409; DELETE → passwd line verifies against the hub's current password (`mosquitto_password_line` with the stored salt is not reproducible: assert the line differs from the pending one and that `pending_*` are cleared), DELETE again → 409; `adopt_if_accepted` with a probe returning false → `Ok(false)`, nothing changed; with true → hub.json password == pending, `bundled.mqtt_password` == pending, pending cleared, restart requested; `boot_with_pending_starts_watcher` (a pending bundled.json + fake probe true → adopted).
- [ ] **Step 2:** FAIL. **Step 3:** implement; the watcher is spawned by the POST handler and by `main` at boot (Run mode) when `pending_mqtt_password` is set. **Step 4:** PASS.
- [ ] **Step 5:** Commit `feat(hub): change the hub's broker password from Settings`.

### Task 6: Settings → System panel

**Files:** Create `crates/nidoo-web/src/screens/broker_logins.rs`, `crates/nidoo-web/src/i18n/broker.rs`; modify `crates/nidoo-web/src/screens/system_settings.rs` (render it), `crates/nidoo-web/src/screens/mod.rs`, `crates/nidoo-web/src/i18n/mod.rs`, `crates/nidoo-web/src/api/setup.rs` (`get_broker`, `rotate_broker`, `cancel_rotation`), the stylesheet the system page uses. Test: `crates/nidoo-web/tests/broker_logins.rs` (browser test, run in CI).

**Interfaces — Consumes:** Task 4/5 `BrokerView` and routes.

States and copy (EN; FR alongside):
- Title "Broker logins". Not `bundled` → panel hidden.
- `!log_seen` → "The broker sends the hub no log. Add `log_dest topic` to mosquitto.conf, then restart the broker."
- `shared` empty → "No other client uses the hub's login."; else "These clients still connect with the hub's own login:" + rows `client_id · address · <relative time>`.
- Always: "Clients connected before <date> show up once they reconnect: `docker compose restart mosquitto` makes them all reconnect." and "Each client's own login and password are in data/bundled.json on the host: <logins>."
- Button "Change the hub's password" → inline confirm "Every client still listed loses the broker at its next reload. Change the password?" [Change] [Keep].
- `rotation` set → "Reload the broker on the host: docker compose kill -s HUP mosquitto. The hub switches to the new password by itself and restarts." + [Cancel]; poll `get_broker` every 5 s while pending (stop on unmount, `try_*` after await).
- Errors shown in a `role="alert"` line.

- [ ] **Step 1: Failing browser test** with a stubbed fetch (follow an existing test in `crates/nidoo-web/tests` that stubs `/api/v1/...`): list state shows two rows; empty state text; pending state shows Cancel; set `localStorage nidoo.lang=en` first.
- [ ] **Step 2–4:** implement; `cargo test -p nidoo-web` (native, bare text) PASS; `cargo check -p nidoo-web --target wasm32-unknown-unknown`. The browser test runs in CI (one file locally only if the cached runner exists).
- [ ] **Step 5:** Commit `feat(web): broker logins panel in Settings → System`.

### Task 7: Docs and TODOS

**Files:** `docs/users/security.md`, `mobile-app.md`, `install-on-linux.md`, `zigbee2mqtt.md`, `cameras.md`, `sound.md`, `system-health.md`; `docs/reference/http-api.md`, `mqtt-topics.md`, `configuration.md` (if it lists bundled.json); `TODOS.md`.

- [ ] TODOS: mark the broker split `[x]` with what shipped and the PR; update push (P2), flows (P2), panel (P2) items to say only the hub and the app can write there now; add `- [ ] **P2** TLS on the bundled broker (8883, a self-signed CA in data/, clients pinned): the logins still travel in clear on 1883.`
- [ ] Docs follow the repo's plain style; no music server name (brand check).
- [ ] Commit `docs: one broker login per client`.
