# Home Assistant bridge (design)

TODOS.md, "Home Assistant gaps (2026-11-17)", P1 "A Home Assistant bridge". Kanban card T-038.

## Intent

A Home Assistant (HA) user should be able to run Nidoo beside HA instead of migrating. Their Z-Wave JS,
Matter, Hue, Shelly, Sonos and cloud devices live in HA integrations that Nidoo cannot read. The bridge
reads those entities from HA's WebSocket API and sends Nidoo's commands back to HA. Rooms, flows,
history, the assistant, MCP and the apps then work with them like any other device.

## Goals

- Turn it on from Settings with HA's address and a long-lived access token. It is off by default and
  nothing leaves the LAN while it is off.
- Every HA entity in the thirteen bridged domains (`vacuum` was added after v1) appears in Nidoo with its HA name and room. Its state follows
  HA live, and Nidoo's commands reach the device through HA.
- When HA or the link goes away, its entities show offline, never stale. The link comes back on its own.
- Turning the bridge off, or removing an entity in HA, removes the entity from Nidoo.

## Non-goals

- Domains outside the thirteen below (`alarm_control_panel`, `water_heater`, `number`, `select`,
  `input_number`, `input_select`, `humidifier`, `valve`, `siren`, `event`, `update`, and so on). They are
  follow-ups, one domain at a time.
- Vacuum room or segment cleaning: the services are vendor specific.
- HA automations, scripts, history, energy dashboards or users.
- Writing to HA's registries (renaming, moving rooms). A Nidoo override renames or moves the entity on
  the Nidoo side only.
- More than one HA instance.

## Anti-goals

- **A second entity path in the hub.** The hub has no code for specific devices, and every entity
  arrives as MQTT discovery. The bridge must keep it that way.
- **Duplicates.** A Zigbee2MQTT device that HA also reads from the same broker must not appear twice.
- **A leaked token.** It never appears in a read, a log line, an error or a topic.

## Approaches

- **A. In-hub bridge that publishes discovery** (picked by the human, 2026-12-06): one hub task holds
  the HA WebSocket. It publishes each HA entity as retained MQTT discovery plus state under a reserved
  sub-tree of the first discovery prefix, and turns the command topics back into HA service calls. This
  is the Solcast pattern (`crates/nidoo/src/solar/entities.rs`). Commands, confirm, history, flows, MCP
  and the assistant work unchanged. It is set up from Settings.
- B. Separate bridge process in its own repository, like Roborock2Mqtt. Keeps the hub lean, but HA users
  must run another container and configure it outside Nidoo.
- C. Feed HA states straight into the registry, skipping the broker. Dropped: it is the second entity
  path the anti-goals rule out.

## Design

### Crates

- **`nidoo-ha`** (new, pure, no I/O, no async; like `nidoo-frigate`):
  - `protocol`: the HA WebSocket messages the bridge sends (`auth`, `subscribe_events`, `get_states`,
    the three registry lists, `call_service`, `ping`) and a parser for those it receives (`auth_ok`,
    `auth_invalid`, `result`, `event`, `pong`).
  - `registry`: the entity, device and area registry rows the bridge reads.
  - `filter`: which entities are bridged.
  - `translate`: one HA entity (state + registry rows) → its discovery config (component, object id,
    config JSON) and its state publishes (topic suffix, payload).
  - `command`: one command message on a bridge topic → one HA service call (domain, service, data).
- **`nidoo`** (hub), module `homeassistant/`: the config, the link task (connect, auth, fetch,
  subscribe, reconnect), the publishing, the command routing and the clean-up.
- **`nidoo-api`**: `HomeAssistantView` and `HomeAssistantInput` for the settings section.
- **`nidoo-web`**: a Settings page, "Home Assistant", with the form.

### Topics

`P` is the first discovery prefix (normally `nidoo`). `<o>` is the object id: `ha_` followed by the
HA `entity_id` with `.` replaced by `_` (`light.kitchen` → `ha_light_kitchen`). `ha` becomes a reserved
sub-tree (added to `RegistryConfig::default_reserved`), so its topics are never read as discovery.

| What | Topic | Retained |
|---|---|---|
| Config | `P/<component>/ha/<o>/config` | yes |
| Main state | `P/ha/<o>/state` | yes |
| Other state (cover position, climate mode, …) | `P/ha/<o>/<field>` | yes |
| Commands | `P/ha/<o>/set` and `P/ha/<o>/<field>/set` | no |
| Entity availability | `P/ha/<o>/availability` (`online` / `offline`) | yes |
| Bridge availability | `P/ha/bridge/availability` (`online` / `offline`) | yes |

Each config lists both availability topics with `availability_mode: all`. The bridge topic goes
`offline` when the WebSocket drops, so every HA entity goes offline at once. An entity whose HA state
is `unavailable` gets its own topic set to `offline`.

`unique_id` and `object_id` are `<o>`. The device block is `{identifiers: ["ha_<device id>"], name,
manufacturer, model, sw_version, suggested_area}` when the entity has an HA device. Otherwise the
entity has no device block.

### Which entities

An entity is bridged when all of these hold:

1. Its domain is one of the thirteen below.
2. Its registry row is neither disabled (`disabled_by`) nor hidden (`hidden_by`). An entity with no
   registry row (a YAML-only entity) counts as neither.
3. Its registry `platform` is not `mqtt`. HA reads those from a broker, most likely this one, so they
   would come back as duplicates.
4. It matches the include patterns (when any are set) and no exclude pattern. A pattern is a glob on
   the `entity_id` (`*` any run, `?` one character), such as `light.*` or `*.garage_*`.

### Names and rooms

- Room: the entity's `area_id`, else its device's `area_id`, mapped to the area's name, sent as
  `suggested_area`. The hub's normal room rules apply after that (a Nidoo override wins).
- Name: the device name is `name_by_user`, else `name`. The entity label is the registry `name`, else
  `original_name`, else the state's `friendly_name`. A label equal to the device name, or empty, is
  `null`, so the entity is the device itself. A label that starts with the device name loses that
  prefix, because the hub displays `<device> <label>`.

### Domain mapping

| HA domain | Nidoo component | State publishes | Commands → HA service |
|---|---|---|---|
| `light` | `light`, `schema: json` | `state`: `{"state":"ON"/"OFF","brightness","color_mode","color":{"h","s"},"color_temp"}` (mireds) | JSON on `set`: `OFF` → `light.turn_off`; `ON` → `light.turn_on` with `brightness`, `hs_color`, `effect` |
| `switch`, `input_boolean` | `switch` | `state`: `ON` / `OFF` | `ON` / `OFF` → `<domain>.turn_on` / `turn_off` |
| `cover` | `cover` | `state`: `open`/`closed`/`opening`/`closing`; `position`: 0–100 | `OPEN`/`CLOSE`/`STOP` → `open_cover`/`close_cover`/`stop_cover`; `position/set` → `set_cover_position` |
| `climate` | `climate` | `mode`, `temperature`, `current_temperature`, `action` | `mode/set` → `set_hvac_mode`; `temperature/set` → `set_temperature` |
| `sensor` | `sensor` | `state`: the state, or `None` when unknown | none |
| `binary_sensor` | `binary_sensor` | `state`: `ON` / `OFF` | none |
| `lock` | `lock` (type table) | `state`: `LOCKED`, `UNLOCKED`, `LOCKING`, `UNLOCKING`, `JAMMED`, `OPEN`, `OPENING` | `LOCK`/`UNLOCK`/`OPEN` → `lock.lock`/`unlock`/`open` |
| `fan` | `fan` (type table) | `state`: `ON`/`OFF`; `percentage`; `preset` | `set`, `percentage/set`, `preset/set` → `turn_on`/`turn_off`/`set_percentage`/`set_preset_mode` |
| `media_player` | `media_player` | `state`: Nidoo's media-player JSON (`state`, `title`, `artist`, `album`, `duration_s`, `position_s`, `position_at`, `source`, `source_list`) | `{"command":"play"/"pause"/"next"/"previous"}` → `media_play`/`media_pause`/`media_next_track`/`media_previous_track` |
| `scene` | `scene` (type table) | none | `ON` → `scene.turn_on` |
| `button` | `button` | none | `PRESS` → `button.press` |
| `vacuum` | `vacuum` | `state`: JSON `{"state","battery_level","fan_speed"}`; `state` is `cleaning`/`docked`/`paused`/`idle`/`returning`/`error`, else `null` | `start`/`pause`/`stop`/`return_to_base`/`locate` → the `vacuum` service of that name; `fan_speed/set` → `set_fan_speed` |

Details the builder must keep:

- HA `unknown` → the kind's unknown (`None` for a sensor; nothing published for the others).
  `unavailable` → the entity's availability topic `offline`.
- Passed through when HA has them: `device_class`, `unit_of_measurement`, `state_class`,
  `entity_category`, `icon` (not `mdi:`-prefixed ones, which Nidoo cannot draw), the light's
  `supported_color_modes`, `min_mireds`/`max_mireds` (from the kelvin bounds), `effect_list`, the cover's
  `supported_features` gate on position (`SET_POSITION` = 4: `set_position_topic` only then), climate
  `hvac_modes` → `modes`, `min_temp`, `max_temp`, `target_temp_step` → `temp_step`, and the fan's
  `preset_modes`.
- Media player features come from HA's `supported_features` bitmask: `PAUSE` 1, `PREVIOUS_TRACK` 16,
  `NEXT_TRACK` 32, `PLAY` 16384. HA states map as `playing`/`buffering` → `playing`, `paused` →
  `paused`, everything else → `idle`. `entity_picture` is only passed as `image_url` when it is an
  absolute `http(s)` URL. HA's relative proxy URLs carry an access token and stay out.
- Vacuum controls come from HA's `supported_features` bitmask: `PAUSE` 4, `STOP` 8, `RETURN_HOME` 16,
  `FAN_SPEED` 32 (with a non-empty `fan_speed_list`), `LOCATE` 512, `START` 8192. The config always
  lists `supported_features`, even empty, so the hub does not assume HA's MQTT defaults.
  `battery_level` is passed when the entity has it (newer HA versions use a separate sensor).
- A light's brightness is HA's 0–255 as is (`brightness_scale: 255`). HS colour is sent as HA's
  `hs_color`.

### The link

1. At boot, with the bridge on, the task waits for the broker link like the solar poller does, then
   connects to `<url>/api/websocket` (`http`→`ws`, `https`→`wss`).
2. It authenticates. `auth_invalid` means a wrong token: log once, set the bridge `offline`, and retry
   only after 10 minutes, so a bad token never hammers HA.
3. It subscribes to `state_changed`, `entity_registry_updated`, `device_registry_updated` and
   `area_registry_updated`, then fetches the three registries and `get_states`.
4. It publishes every bridged entity's config, then its state and availability, then the bridge
   `online`. Configs whose JSON did not change since the last publish on this run are skipped.
5. It removes the configs of HA entities Nidoo still holds that are gone or now filtered out, by
   publishing an empty retained config. The set comes from the hub registry: entities whose config
   topic is `P/<component>/ha/<o>/config`.
6. A `state_changed` event republishes that entity's state and availability. A `new_state: null`
   event (entity removed) clears its config.
7. A registry event re-fetches the three registries and republishes the configs that changed, and
   clears the ones that are now filtered out.
8. It sends a `ping` every 30 s. A missing `pong` within 10 s, or any socket error, drops the link:
   the bridge goes `offline` and reconnects with backoff (1 s doubling to 60 s).
9. A command message on `P/ha/<o>/…/set` reaches the task through a channel from
   `Hub::ingest_message`. The task maps it to a service call and sends it. A refused call (`success:
   false`) is logged at `warn`. The hub's normal confirm wait reports the command as not accepted
   when no state change follows.

`wss` uses rustls with the aws-lc-rs provider and the webpki roots, passed as an explicit connector
so the process-wide provider stays unchanged.

### Turning it off

With the bridge off, any retained config under `P/<component>/ha/<o>/config` and state under
`P/ha/...` that the broker replays is cleared (empty retained publish), as `clear_disabled_solar`
does. Turning it off in Settings therefore removes every HA entity after the restart.

### Settings

- New section `homeassistant` in `SECTION_KEYS`: `{enabled, url, token, include, exclude}`. `token`
  is a secret, stored in the settings row like the Solcast `api_key` and shown as `{"set": bool}`.
- A new address needs the token again (`secret::require_for_new_address`), as Frigate's does.
- `url` must be `http(s)://host[:port]` with no `user:pass@`.
- `POST /api/v1/setup/test/homeassistant`: connect, authenticate and count the entities that would
  be bridged, within 10 s. The reply is `{ok, message, detail: {version, entities}}`. Messages are
  fixed texts with no token.
- MCP `get_settings` / `set_settings` take the section with no change, since they are generic.
- Web: Settings → "Home Assistant" page with the enable switch, address, token (password field,
  "saved" placeholder), include and exclude patterns (comma separated), a Test button and Save. FR/EN
  text through `src/i18n/`.

### Docs

- `docs/users/home-assistant.md`: what it does, making a long-lived token in HA, the Settings page,
  what shows and what does not, the MQTT duplicate rule, troubleshooting.
- `docs/reference/configuration.md`: the section. `docs/reference/mqtt-topics.md`: the `ha` sub-tree.
- TODOS.md: the item marked done.

## Acceptance

1. With the section off, the hub never opens a connection to HA, and a replayed retained HA config is
   cleared.
2. With it on and a valid token, every entity of the thirteen domains (not disabled, not hidden, not
   `mqtt`, matching the patterns) appears with its HA name and room. Its state follows HA within one
   event.
3. A Nidoo command on such an entity (light on with brightness, switch off, cover position, climate
   setpoint and mode, lock, fan percentage, media pause, scene, button) produces the matching HA
   service call.
4. Dropping the HA link sets every HA entity offline. It reconnects and everything comes back online
   without a restart.
5. Removing an entity in HA (or excluding it) removes it from Nidoo.
6. A wrong token shows "bad credentials" on Test, the log says the token was refused, and HA is not retried for
   10 minutes.
7. The token appears in no read, log line or error.

Tests: unit tests in `nidoo-ha` for every row of the mapping table, the filter and the protocol. A hub
integration test against a fake HA WebSocket server (tokio-tungstenite) covers auth, the initial
publish, a live state change, a command round trip, the removal, the reconnect and the refused token.
The settings route tests cover the secret rules and the test endpoint. The web page gets a headless
test.

## Left to the builder

- The exact Rust module layout inside `nidoo-ha` and `homeassistant/`.
- The fake HA server's shape in the tests.
- How the Settings page lists among the other pages (icon, colour, order: in the hub group, after Zigbee2MQTT).
