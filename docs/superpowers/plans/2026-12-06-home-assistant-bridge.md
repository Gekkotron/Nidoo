# Home Assistant bridge Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An in-hub bridge that publishes Home Assistant entities as MQTT discovery and turns Nidoo commands into HA service calls.

**Architecture:** A pure crate `nidoo-ha` holds the HA WebSocket messages, the entity filter, the HA-state → discovery translation and the command → service-call mapping. The hub module `crates/nidoo/src/homeassistant/` owns the WebSocket link and publishes through `Hub::publish`, under the reserved `ha` sub-tree. A `homeassistant` settings section configures it, and the web Settings page edits it.

**Tech Stack:** Rust, tokio, tokio-tungstenite 0.30 (rustls with aws-lc-rs, webpki roots), serde_json, axum, Leptos.

**Spec:** `docs/superpowers/specs/2026-12-06-home-assistant-bridge-design.md`

## Global Constraints

- Off by default. With the bridge off, no connection to HA is opened.
- The token appears in no read (`{"set": bool}` only), log line, error message or topic.
- Topics: config `P/<component>/ha/<o>/config`, state `P/ha/<o>/<field>`, commands `P/ha/<o>/set` and `P/ha/<o>/<field>/set`, entity availability `P/ha/<o>/availability`, bridge availability `P/ha/bridge/availability`. `<o>` = `ha_` + `entity_id` with `.` → `_`.
- v1 domains: `light`, `switch`, `input_boolean`, `cover`, `climate`, `sensor`, `binary_sensor`, `lock`, `fan`, `media_player`, `scene`, `button`.
- Skip entities whose registry row is disabled, hidden or on platform `mqtt`.
- Reconnect backoff: 1 s, doubling, capped at 60 s. After `auth_invalid`, wait 10 min. Ping every 30 s; a missing pong within 10 s drops the link.
- Every user-facing web word goes through `src/i18n/` (FR/EN); run `cargo test -p nidoo-web` for the bare-text check.
- Commit as Gekkotron.

## Review Focus

- An HA entity whose `friendly_name` is missing and that has no registry row: it must still get a name (its `entity_id` object part). Test in Task 2.
- HA `unknown` and `unavailable` states on every domain: an unknown state must never publish a bogus value (for example `OFF` for an unknown switch). Test in Task 2.
- A command payload the bridge cannot map (bad JSON, unknown word, a position out of 0–100) is dropped with a debug log, never a panic and never a service call. Test in Task 3.
- A retained HA config left on the broker while the bridge is off is cleared, but configs under `P/<component>/<other node>/…` are never touched. Test in Task 5.
- An HA event for an entity that is filtered out (an excluded pattern, a disabled entity) publishes nothing. Test in Task 5.

---

### Task 1: `nidoo-ha` crate: protocol, registry rows, filter

**Files:**
- Create: `crates/nidoo-ha/Cargo.toml`, `crates/nidoo-ha/src/lib.rs`, `src/protocol.rs`, `src/registry.rs`, `src/filter.rs` (tests inline as `#[cfg(test)] mod tests`)
- Modify: root `Cargo.toml` only if the workspace does not glob `crates/*`

**Interfaces (produces):**
- `protocol::auth(token: &str) -> String`; `protocol::request(id: u64, kind: Request) -> String` where `enum Request { SubscribeEvents(&'static str), GetStates, EntityRegistry, DeviceRegistry, AreaRegistry, CallService(ServiceCall), Ping }`
- `protocol::parse(text: &str) -> Option<Incoming>` where `enum Incoming { AuthRequired, AuthOk { version: Option<String> }, AuthInvalid, Result { id: u64, success: bool, result: Value }, Event { event_type: String, data: Value }, Pong { id: u64 } }`
- `pub struct HaState { entity_id: String, state: String, attributes: Map<String, Value> }` with `HaState::from_value(&Value) -> Option<HaState>`
- `registry::{EntityRow, DeviceRow, AreaRow}` (serde, unknown fields ignored) and `pub struct Registries { entities: HashMap<String, EntityRow>, devices: HashMap<String, DeviceRow>, areas: HashMap<String, AreaRow> }`
- `filter::Filter { include: Vec<String>, exclude: Vec<String> }`, `Filter::bridged(&self, entity_id: &str, row: Option<&EntityRow>) -> bool`, `filter::glob(pattern: &str, text: &str) -> bool`, `pub const DOMAINS: [&str; 12]`

- [ ] **Step 1: Write the failing tests:** `auth_message_carries_the_token`, `call_service_targets_the_entity` (asserts `{"id":7,"type":"call_service","domain":"light","service":"turn_on","service_data":{"brightness":120},"target":{"entity_id":"light.k"}}`), `parses_auth_ok_result_event_pong`, `glob_matches_star_and_question_mark` (`light.*` ⊇ `light.k`; `*.garage_?` ⊇ `cover.garage_1`, not `cover.garage_12`), `filter_skips_disabled_hidden_mqtt_and_other_domains`, `include_then_exclude`.
- [ ] **Step 2:** `cargo test -p nidoo-ha` fails (crate missing).
- [ ] **Step 3:** Implement. Iterative glob (no regex).
- [ ] **Step 4:** `cargo test -p nidoo-ha` passes; `cargo check -p nidoo-ha --target wasm32-unknown-unknown` is not required (hub-only crate).
- [ ] **Step 5:** Commit `feat(ha): protocol, registry rows and the entity filter`.

### Task 2: `nidoo-ha` translate: HA entity → discovery config + state publishes

**Files:** Create `crates/nidoo-ha/src/translate.rs` (+ `src/translate/tests.rs`)

**Interfaces:**
- Consumes: `HaState`, `Registries` (Task 1).
- Produces: `object_id(entity_id: &str) -> String`; `pub struct Discovery { component: &'static str, object_id: String, config: Value }`; `discovery(prefix: &str, state: &HaState, reg: &Registries) -> Option<Discovery>`; `states(state: &HaState) -> Vec<(String /*suffix: "state", "position", …*/, String /*payload*/)>`; `available(state: &HaState) -> bool`; `config_topic(prefix, component, object_id)`, `state_topic(prefix, object_id, suffix)`, `bridge_availability_topic(prefix)`.

- [ ] **Step 1: Write failing tests**, one per domain row of the spec table, asserting the exact config keys and the exact state payloads. Also: `name_strips_the_device_prefix`, `label_equal_to_device_is_null`, `room_from_entity_area_then_device_area`, `no_registry_row_uses_friendly_name_then_object_part`, `unknown_publishes_nothing_except_sensor_none`, `unavailable_is_not_available`, `mdi_icons_are_dropped`, `cover_without_set_position_has_no_set_position_topic`, `media_relative_picture_is_dropped`, `light_kelvin_bounds_become_mireds` (`min_color_temp_kelvin: 2000, max: 6500` → `min_mireds: 153, max_mireds: 500`).
- [ ] **Step 2:** Tests fail.
- [ ] **Step 3:** Implement. Every config carries `unique_id`, `object_id`, `name`, the `availability` list (`[{topic: bridge}, {topic: entity}]`) with `availability_mode: "all"`, and the domain's topics. Light: `schema: "json"`, `brightness: true`, `brightness_scale: 255`, `supported_color_modes` (HA's list without `onoff`/`brightness`/`unknown`).
- [ ] **Step 4:** Tests pass. A test in `crates/nidoo/tests/` is not needed: Task 5's integration test feeds these configs to the real registry.
- [ ] **Step 5:** Commit `feat(ha): HA entities as discovery configs and state`.

### Task 3: `nidoo-ha` command mapping

**Files:** Create `crates/nidoo-ha/src/command.rs`

**Interfaces:**
- Produces: `pub struct ServiceCall { domain: String, service: String, entity_id: String, data: Map<String, Value> }`; `command(prefix: &str, topic: &str, payload: &str, domain_of: impl Fn(&str /*object id*/) -> Option<String /*entity_id*/>) -> Option<ServiceCall>`; `is_command_topic(prefix, topic) -> bool`.

- [ ] **Step 1: Write failing tests** for every row of the spec table's command column: `light_json_on_with_brightness_and_hs` (`{"state":"ON","brightness":120,"color":{"h":30,"s":80}}` → `light.turn_on {brightness:120, hs_color:[30,80]}`), `light_off`, `switch_and_input_boolean`, `cover_open_close_stop_position`, `climate_mode_and_temperature`, `lock_lock_unlock_open`, `fan_power_percentage_preset`, `media_play_pause_next_previous`, `scene_on`, `button_press`, plus `garbage_is_dropped` (bad JSON, unknown word, position 140, unknown object id).
- [ ] **Step 2:** Fail. **Step 3:** Implement. **Step 4:** Pass.
- [ ] **Step 5:** Commit `feat(ha): commands as HA service calls`.

### Task 4: Settings section, routes and test probe

**Files:**
- Modify: `crates/nidoo/src/config.rs` (`HomeAssistantConfig {enabled, url, token, include, exclude}` with a redacting `Debug`; `Config.homeassistant`; `STRING_ENV_KEYS` += `homeassistant.url`, `homeassistant.token`), `crates/nidoo/src/setup/sections.rs` (`SECTION_KEYS` += `"homeassistant"`, row, assemble), `crates/nidoo/src/setup/settings.rs` (view, merge with `require_for_new_address` and the no-userinfo rule, `POST /api/v1/setup/test/homeassistant`), `crates/nidoo/src/setup/probe.rs` (`homeassistant(cfg) -> TestResult`, 10 s), `crates/nidoo-api/src/setup.rs` + `lib.rs` (`HomeAssistantView`, `HomeAssistantInput`), `crates/nidoo/src/mcp/params.rs` (section list in the doc strings), `crates/nidoo-core/src/registry/mod.rs` (`default_reserved` += `"ha"`)
- Test: `crates/nidoo/tests/setup_http.rs` (or a new `homeassistant_settings.rs` if it is cleaner)

- [ ] **Step 1: Write failing tests:** `ha_section_reads_token_as_set_flag`, `ha_new_address_needs_the_token`, `ha_url_with_login_is_refused`, `ha_test_refused_token` (fake server answers `auth_invalid` → `ok: false`, message `The token was refused`), `ha_test_counts_bridged_entities`, `ha_topics_are_reserved` (core: `nidoo/ha/x/state` is not discovery).
- [ ] **Step 2:** Fail. **Step 3:** Implement. The probe shares the connect + auth code with Task 5 (`homeassistant::link::connect(url, token) -> Result<(Socket, version), LinkError>`); write it here.
- [ ] **Step 4:** `cargo test -p nidoo --test setup_http` (or the new file) and `cargo test -p nidoo-core registry` pass.
- [ ] **Step 5:** Commit `feat(ha): the homeassistant settings section`.

### Task 5: The link task in the hub

**Files:**
- Create: `crates/nidoo/src/homeassistant/mod.rs` (Hub methods: `start_homeassistant`, `clear_disabled_homeassistant`, `route_homeassistant_command`), `homeassistant/link.rs` (connect, auth, TLS connector), `homeassistant/bridge.rs` (the session loop: fetch, publish, events, pings, commands)
- Modify: `crates/nidoo/src/hub.rs` (fields: the config, a `mpsc::UnboundedSender<(String, String)>` for commands; `ingest_message` routes `P/ha/<o>/…/set` to it and runs the clear-when-off check), `crates/nidoo/src/main.rs` (`("home assistant", hub.start_homeassistant())` in `optional`), `crates/nidoo/src/lib.rs`, `crates/nidoo/Cargo.toml` (`nidoo-ha`, `tokio-tungstenite` with `rustls-tls-webpki-roots`, `rustls` with `aws_lc_rs` only, `webpki-roots`)
- Test: `crates/nidoo/tests/homeassistant.rs` with a fake HA server (tokio-tungstenite `accept_async` on `127.0.0.1:0`) and the hub test publish channel

**Interfaces:**
- Consumes: Tasks 1 to 4.
- Produces: `Hub::start_homeassistant(self: &Arc<Self>) -> Option<JoinHandle<()>>`; `homeassistant::spawn_with(hub, Timing)` where `Timing { ping: Duration, pong: Duration, backoff_max: Duration, refused_wait: Duration }` so tests run fast.

- [ ] **Step 1: Write failing tests** (each reads the hub's publish channel and the fake server's received frames): `publishes_configs_states_and_bridge_online`, `live_state_change_is_republished`, `command_topic_becomes_call_service`, `removed_entity_config_is_cleared`, `registry_update_renames`, `link_drop_sets_bridge_offline_then_reconnects`, `refused_token_waits`, `filtered_entity_publishes_nothing`, `disabled_bridge_clears_retained_ha_configs_only`, `stale_entity_from_last_run_is_cleared`.
- [ ] **Step 2:** Fail. **Step 3:** Implement. Publish with `Hub::publish` (retained for configs, states, availability). Skip a config publish whose JSON is unchanged since the last on this run.
- [ ] **Step 4:** `cargo test -p nidoo --test homeassistant` passes.
- [ ] **Step 5:** Commit `feat(ha): the Home Assistant link`.

### Task 6: Web Settings page

**Files:**
- Modify: `crates/nidoo-web/src/setup/services/keys.rs` (`HomeAssistantForm`), `crates/nidoo-web/src/screens/settings.rs` (`SettingsPage::HomeAssistant`, slug `home-assistant`, after Cameras), `crates/nidoo-web/src/i18n/setup.rs` and `i18n/settings.rs` (FR/EN), `crates/nidoo-web/src/icons.rs` if a glyph is needed
- Test: `crates/nidoo-web/tests/setup_keys.rs` (a case for the form) or a new `settings_home_assistant.rs`

- [ ] **Step 1:** Failing headless test: the page shows the address, the token field with the "saved" placeholder when `token.set`, the switch, and Save sends `{"enabled", "url", "token": "", "include", "exclude"}`.
- [ ] **Step 2:** Fail (run that one file only). **Step 3:** Implement, mirroring `FrigateFields`. **Step 4:** Pass, plus `cargo test -p nidoo-web --lib` and the `bare_text` test.
- [ ] **Step 5:** Commit `feat(web): Home Assistant settings page`.

### Task 7: Docs and TODOS

- [ ] `docs/users/home-assistant.md` (the spec's Docs list), `docs/reference/configuration.md`, `docs/reference/mqtt-topics.md`, `docs/contributors/architecture.md` (the crate row), TODOS.md item ticked with the PR reference as the done items there are written.
- [ ] Commit `docs(ha): the Home Assistant bridge`.
