# The broker split: one login per client

Card T-021, from the security audit of 2026-11-17 (TODOS.md, "The rest of the broker split").

## Why

The bundled Mosquitto has one full-access login, `nidoo`, that the hub shares with every other
client: Zigbee2MQTT, Frigate, nidoo-sound and any hand-made device. Whoever holds that password can
forge a push alert to every phone, register a push token and receive every alarm, add a flow with
`command` nodes, or disarm the alarm on its panel topic. PR #205 split off the phone app's login
(`nidoo-app`). This card gives every other client its own login, limited to its own topics, and lets
the user close the shared login once the clients have moved.

## Decided (human, through the main agent, 2026-12-06)

- **Opt-in, not a hard cut.** An upgrade never breaks a running house: it creates the per-client
  logins and their ACL sections and moves nidoo-sound over by itself. Every other client keeps
  working on `nidoo` until the user moves it.
- **A health card** lists the clients still connecting with the hub's login.
- **A Settings button** changes the hub's broker password once those clients have moved. That is
  what closes the shared login.
- **New installs** get one login per client from the start.
- **TLS on 1883 is out of scope**: a separate follow-up in TODOS.md.

## Facts the design rests on

- The satellites (ESPHome and the Mac) never log into the broker: they use the UDP voice protocol
  and Sendspin. The audit's "satellites" are not broker clients.
- The discovery prefix is `nidoo`, the hub's own tree, so Zigbee2MQTT and nidoo-sound write their
  discovery configs under `nidoo/…`. Their write access can be narrowed to topics ending in
  `/config`, not to their own node ids (Zigbee2MQTT's are IEEE addresses).
- Zigbee2MQTT subscribes to `<discovery prefix>/#` to tidy stale configs. Checked on Mosquitto
  2.0.22 (the image the stack ships): with `topic read nidoo/#` plus `topic deny nidoo/push/#`,
  the `nidoo/#` subscription is accepted and denied topics are filtered per message; a denied
  publish is dropped.
- The broker logs each connection on `$SYS/broker/log/N` (with `log_dest topic`) as
  `<unix>: New client connected from <ip>:<port> as <client id> (p2, c1, k60, u'<user>').`
  This is the only place the login a client used is visible.
- Mosquitto reloads `passwd` and the ACL on SIGHUP only, and the hub cannot signal the broker's
  container. `tools/update.sh` and the docs use `docker compose kill -s HUP mosquitto`.
- `init-bundled` never overwrites an ACL file once written: it is the user's (the user's own broker
  already carries a hand-edited ACL with a Zigbee2MQTT section).

## Goals

1. Fresh install: logins `nidoo` (hub), `nidoo-app`, `nidoo-z2m`, `nidoo-sound`, `nidoo-frigate`,
   each with its own ACL section. Only the hub can write the push, flow, alarm and climate trees.
2. Upgrade: the missing client logins are added; their ACL sections are added without changing
   what any existing login may do; nidoo-sound switches to its login automatically.
3. The hub shows which clients still use its login.
4. The user changes the hub's password from Settings, with no window where the hub is off the
   broker for longer than one restart.

## Non-goals

- TLS (separate TODO item).
- The phone app's access stays as #205 left it (it still needs the panel command and the push
  replies; the flows gap for the app stays a TODO item).
- No login for hand-made devices or the gateway: the docs show how to add one.
- No automatic edit of a hand-edited ACL beyond appending sections for the new logins.

## Anti-goals

- An upgrade that drops a working client off the broker (Zigbee2MQTT going dark = shutters and
  heating stop).
- A secret in an API answer, a log line or the UI. The per-client passwords are read from
  `data/bundled.json` on the host.

## Approaches considered

1. **Hard cut on upgrade**: rotate `nidoo` on upgrade. Closes the hole for everyone at once but
   breaks every client that has not moved. Rejected (anti-goal).
2. **Opt-in with a health card and a rotate button** (chosen): nothing breaks; the hole closes
   when the user presses the button after moving the clients.
3. **Mosquitto's dynamic-security plugin**: would allow live changes without SIGHUP, but replaces
   the passwd/ACL files every install has and every doc describes. Rejected as too wide for this card.

## Design

### Broker files (`crates/nidoo/assets`, `setup/bundled.rs`)

`bundled.json` gains `logins`: a map login name → password for the client logins
(`nidoo-z2m`, `nidoo-sound`, `nidoo-frigate`), and `pending_mqtt_password` / `pending_since`
for a rotation in progress. Old files parse (all `#[serde(default)]`).

The shipped `mosquitto.acl` becomes per-user (default prefixes; the header says to edit them when
the prefixes change):

```
user nidoo                      # the hub
topic readwrite #
topic read $SYS/#

user nidoo-app                  # as #205
topic readwrite #
topic deny nidoo/push/notification/#
topic deny nidoo/alarm/settings
topic deny nidoo/flow_labels
topic deny $SYS/#

user nidoo-z2m
topic readwrite zigbee2mqtt/#
topic read homeassistant/status
topic read nidoo/#
topic write nidoo/+/+/config
topic write nidoo/+/+/+/config
<hub-only denies>

user nidoo-sound
topic readwrite nidoo-sound/#
topic read nidoo/status
topic read nidoo/ui/+
topic write nidoo/+/+/+/config
<hub-only denies>

user nidoo-frigate
topic readwrite frigate/#
```

Hub-only denies: `nidoo/push/#`, `nidoo/automation/#`, `nidoo/alarm/#`, `nidoo/climate/#`,
`nidoo/flow_labels`, `nidoo/virtual/#`, `nidoo/ui/+/+/#`, `nidoo/+/group/#`, `nidoo/+/network/#`,
`nidoo/+/solar/#`, `nidoo/alarm_control_panel/alarm/#` (the hub's own discovery and documents
under the shared prefix).

The shipped `mosquitto.conf` gains `log_dest topic`.

`init-bundled`:

- **Fresh**: writes every login to `passwd` and `bundled.json`, the ACL and the conf.
- **Upgrade** (`bundled.json` exists): the app login step stays. Then for each missing client
  login: a `passwd` line (other lines kept), the password in `bundled.json`. The ACL:
  - missing → the shipped one;
  - byte-identical to the #205 file and `passwd` names no login outside the bundled ones →
    replaced by the shipped one (nobody edited it, and no unknown login relied on its
    `pattern readwrite #`);
  - otherwise → the section of each new login that has no `user <login>` line is appended
    (only those logins are affected; under the #205 pattern they also keep full access until
    the user edits the file, which the docs say).
  - a `log_dest topic` line is appended to `mosquitto.conf` when it has none.
  New outcome `LoginsAdded`; the CLI message says to reload the broker.

### nidoo-sound

`SoundConfig::load`: when the hub's broker login (from `hub.json`) is the bundled hub login and
`bundled.json` holds `nidoo-sound`, the sound login replaces it; the TOML file and
`NIDOO_SOUND_MQTT__*` still override. The startup log says which login it uses.

### Who still uses the hub's login

Only when the hub uses the bundled broker login (`bundled.json` exists and its `mqtt_user` is the
hub's user). The hub subscribes to `$SYS/broker/log/N` (left out when the ACL watchdog's filter
already covers it) and feeds each line to a parser in `nidoo-watchdog`
(`parse_connect(line) -> Option<Connect { client_id, address, user }>`).
A tracker keeps `client id → {user, address, seen}` for the latest connection of each client,
skips the hub's own client id and its `-probe` id, caps at 200 clients (oldest dropped), and
persists to `data/broker-clients.json` (`{since, clients}`) when an entry is new or its user or
address changed. A client is "on the hub's login" when its latest user is the hub's user.
A client that has not reconnected since the tracker started is not known: the card says to restart
the broker (`docker compose restart mosquitto`) to see everyone.

### Rotation

- `POST /api/v1/setup/broker/rotate` (Run mode; bundled login only; none pending): a fresh
  password replaces the hub's line in `data/mosquitto/config/passwd` (other lines kept), and is
  saved as `pending_mqtt_password` with `pending_since` in `bundled.json`. The hub's saved login
  does not change yet: its live connection keeps working, because the broker reads `passwd` only
  on reload.
- A watcher probes the pending password every 10 s (`probe::mqtt`, client id `<id>-probe`). Once
  the broker accepts it (after the user's SIGHUP, or after any broker restart), the hub saves it as
  its login (`hub.json` through the same write path as `PUT /setup/mqtt`, `bundled.json`'s
  `mqtt_password`), clears the pending fields and restarts. The watcher also starts at boot when a
  rotation is pending, so a broker restart in between never strands the hub.
- `DELETE /api/v1/setup/broker/rotate`: cancels a pending rotation and writes the hub's current
  password back into `passwd`.
- Errors (fixed text, no secret): `409` not the bundled login / already pending / nothing pending,
  `409` outside Run mode.

### API (`nidoo-api`)

`GET /api/v1/setup/broker` → `BrokerView`:

```
{ "bundled": bool,                 // the hub uses the bundled login: card and button apply
  "watching_since": unix | null,   // when the tracker started recording
  "log_seen": bool,                // a broker log line arrived since the hub started
  "shared": [{"client_id", "address", "seen": unix}],  // newest first
  "logins": ["nidoo-app", "nidoo-frigate", "nidoo-sound", "nidoo-z2m"],  // names only
  "rotation": null | {"since": unix} }
```

`POST`/`DELETE /api/v1/setup/broker/rotate` answer the same view.

### Web UI

Settings → System gets a "Broker logins" panel (only when `bundled`):

```
Broker logins
These clients still connect with the hub's own login:
  zigbee2mqtt        192.168.1.100   2 h ago
  water-heater       192.168.1.61    5 min ago
Give each its own login (data/bundled.json), then change the hub's password.
[Change the hub's password]
```

- No log line seen: "The broker sends the hub no log: add `log_dest topic` to mosquitto.conf and
  restart the broker."
- Empty list: "No other client uses the hub's login." (plus the restart hint for clients connected
  before `since`).
- Button asks to confirm (an in-page confirm, never `window.confirm`) and warns that every client
  still listed is cut off at the broker's next reload.
- Pending: "Reload the broker on the host: `docker compose kill -s HUP mosquitto`. The hub
  switches by itself." plus a Cancel button. The panel polls the view every 5 s while pending.
- French and English strings, through `i18n`.

### Docs and TODOs

- `security.md` (The broker), `mobile-app.md` (login names), `install-on-linux.md`,
  `zigbee2mqtt.md` (use `nidoo-z2m`), `cameras.md` (`nidoo-frigate`), `sound.md`,
  `system-health.md` (the panel), `http-api.md` (three routes), `mqtt-topics.md` (permissions).
- TODOS.md: the broker split item done; the push, flows and panel items updated (only the hub and
  the app can write there now); a new TLS item.

## Acceptance

1. A fresh `init-bundled` writes five logins and the per-user ACL; unit tests check the files.
2. An upgrade from a #205 install adds the three logins without touching other `passwd` lines;
   the ACL is replaced only when unmodified and no unknown login exists, otherwise sections are
   appended; `log_dest topic` appended once; a second run changes nothing.
3. On a local Mosquitto 2.0.22 with the shipped ACL: `nidoo-z2m` and `nidoo-sound` cannot publish
   on `nidoo/push/…`, `nidoo/automation/…` or `nidoo/alarm/panel/set`, and can publish their
   discovery and own topics (manual check, recorded in the PR).
4. nidoo-sound picks its own login on a bundled install; a TOML or env login still wins.
5. The connect-line parser and the tracker have unit tests; the view lists only clients whose
   latest login is the hub's, without the hub itself.
6. Rotation: route tests for the refusals, the passwd rewrite, cancel, and the adoption step with a
   fake probe; nothing secret in any answer.
7. The panel renders its states (no log, empty, list, pending) in a browser test (CI).
8. `cargo test --workspace`, clippy `-D warnings`, fmt, the three wasm checks pass.

## Left to the builder

Module layout, the tracker's exact file format, how the watcher is spawned (as long as it stops on
adoption or cancel), CSS.
