# nidoo-sound

A Sendspin-compatible server for Nidoo's sound satellites. It plays one raw
PCM input on every approved satellite in sync and exposes each satellite's
volume, mute and approval to Nidoo through Home Assistant MQTT discovery.
User guide: `docs/users/sound.md`; satellites: `satellite/README.md`.
Without the hub or a broker: `docs/users/sound-without-the-hub.md`.

```sh
nidoo-sound run [--config nidoo-sound.toml]
```

## Supported features

| Feature | Supported | Details |
|---|---|---|
| Synchronised playback | yes | One PCM input played on every approved satellite on one shared clock |
| Music input | PCM only | Raw s16le, 48 kHz, stereo on TCP `input_port`; one sender at a time: a new connection takes over only from the same IP (a Wi-Fi reconnect, no break) or when the current one is not streaming, otherwise it is refused; `idle_stop_ms` of silence stops playback |
| Finding satellites | yes | mDNS `_sendspin._tcp`; the server connects and reconnects every 2 s |
| Players that connect themselves | yes | `ws://<host>:<listen_port>/sendspin` (a browser player, for example); they reconnect on their own |
| Approval | yes | A new satellite plays nothing until Allowed is switched on |
| Volume and mute | yes | Per satellite, saved in `players.json`, sent only when the player lists the command |
| Remove a satellite | yes | `nidoo-sound/<sid>/remove/set`: forgotten and its MQTT topics cleared; a board still on the network comes back as new |
| Speech over the music | yes | `nidoo-sound/speak`: a WAV of at most 60 s fetched from the hub, music turned down by 15 dB; one at a time, 4 waiting, dropped after 45 s |
| Hold the music | yes | `nidoo-sound/hold`: silence instead of music on some satellites for at most 60 s, speech still heard |
| Played report | yes | `nidoo-sound/spoken` once a sentence's last sample plays, or at once when it is dropped |
| Satellite address | yes | Diagnostic sensor, the IPv4 address while connected |
| Hardware check | yes | `nidoo-sound tone` (hidden): a 440 Hz tone, volume, mute and unmute on every player found |
| Several music sources, or music per room | not yet | One input, played in every room |
| Compressed audio | FLAC | Sent to a player that lists FLAC before PCM in `client/hello` (the satellites list `codecs: [flac, pcm]`), one frame per 20 ms chunk, encoded for each connection; PCM to the others; no Opus |
| Pairing | not yet | Unpaired access only (Sentinel PSK) |
| Advertising `_sendspin-server._tcp` | not yet | Players that only dial advertised servers do not find it |
| Controller, metadata, artwork, visualizer roles; `group/update` | not yet | |

The "not yet" lines are ideas for later, in `TODOS.md` (Sound: future ideas). The
protocol details are in [Protocol and known deviations](#protocol-and-known-deviations).

## Configuration

Defaults, then the hub's broker, then the TOML file (`nidoo-sound.toml` if
present, or `--config`), then environment variables (`__` nests a section).
See `nidoo-sound.example.toml`.

The hub's broker is the `mqtt` section of `<data_dir>/hub.json`, the file the
hub writes when its broker is set up: host, port, user and password (not the
client id). With the Docker Compose install both services share `data/` and
the host network, so nothing needs setting. The file is read at startup:
restart the service after changing the hub's broker. A hub that takes its
broker from `NIDOO_MQTT__*` variables instead does not write them there; set
the same values as `NIDOO_SOUND_MQTT__*`.

| Key | Environment | Default | Meaning |
|---|---|---|---|
| `input_port` | `NIDOO_SOUND_INPUT_PORT` | `4953` | TCP port of the PCM input (s16le, 48 kHz, stereo) |
| `listen_port` | `NIDOO_SOUND_LISTEN_PORT` | `8927` | players that connect themselves open `ws://<host>:<port>/sendspin`; `0` turns it off |
| `http_port` | `NIDOO_SOUND_HTTP_PORT` | `4954` | TCP port of the HTTP API (see below); `0` turns it off |
| `http_bind` | `NIDOO_SOUND_HTTP_BIND` | `127.0.0.1` | Address the HTTP API listens on; `0.0.0.0` opens it to the LAN |
| `data_dir` | `NIDOO_SOUND_DATA_DIR` | `./data` | holds `sound/identity.key` and `sound/players.json` |
| `lead_ms` | `NIDOO_SOUND_LEAD_MS` | `500` | how far ahead audio is timestamped; raised to cover the players' `min_buffer_ms + output_delay_ms` |
| `input_buffer_ms` | `NIDOO_SOUND_INPUT_BUFFER_MS` | `250` | phone audio gathered before playback starts, so Wi-Fi stalls up to about this long play through without gaps; adds this much delay |
| `idle_stop_ms` | `NIDOO_SOUND_IDLE_STOP_MS` | `5000` | silence on a connected input that stops playback |
| `discovery_prefix` | `NIDOO_SOUND_DISCOVERY_PREFIX` | `homeassistant` | MQTT discovery prefix |
| `ui_prefix` | `NIDOO_SOUND_UI_PREFIX` | `nidoo/ui` | the hub's override sub-tree (its `[topics] ui_prefix`), read for the names given in Nidoo |
| `mqtt.host` | `NIDOO_SOUND_MQTT__HOST` | the hub's, else none: MQTT off | broker; with none set, `nidoo-sound` runs without MQTT and speakers are approved over the HTTP API |
| `mqtt.port` | `NIDOO_SOUND_MQTT__PORT` | the hub's, else `1883` | |
| `mqtt.user` | `NIDOO_SOUND_MQTT__USER` | the hub's, else none | |
| `mqtt.password` | `NIDOO_SOUND_MQTT__PASSWORD` | the hub's, else none | |
| `mqtt.client_id` | `NIDOO_SOUND_MQTT__CLIENT_ID` | `nidoo-sound` | |
| `hub_url` | `NIDOO_SOUND_HUB_URL` | the hub's `http.bind` from `hub.json`, else `http://127.0.0.1:8081` | where spoken sentences are fetched (`/api/v1/assist/speech/<id>.wav`) |

`sound/identity.key` is the server's Sendspin identity (a Curve25519 key):
keep it with your backups.

## HTTP API

On `http_port` (default `4954`) and `http_bind` (default `127.0.0.1`, this machine only; set `http_bind = "0.0.0.0"` to reach it from the LAN; there is no login, so keep it on the LAN),
`nidoo-sound` lists the approved satellites and sets their volume and mute. A
change goes through the same path as an MQTT command, so it is saved in
`players.json` and reaches Nidoo like a change made there. If the port cannot
be bound, `nidoo-sound` logs a warning and plays on without the API.

`GET /players` returns `200` with the approved satellites, sorted by name:

```json
[{"id": "0123456789ab", "name": "Kitchen", "volume": 45, "muted": false, "connected": true}]
```

`id` is the satellite's 12-character short id, the same one its MQTT topics use.
`name` is the one given in Nidoo when the satellite was renamed there (the `name`
of the override the hub retains on `<ui_prefix>/nidoo_sound_<sid>_volume`, its
Music volume entity), else the one the satellite reports. With a broker login of
its own, `nidoo-sound` needs read access on `<ui_prefix>/+` for that.

`PUT /players/{id}` takes a JSON body with `volume` (0-100), `muted` (boolean),
or both:

```
PUT /players/0123456789ab
{"volume": 60, "muted": false}
```

It answers `204` with no body. Errors have the body `{"error": "<text>"}`:

| Status | When |
|---|---|
| `400` | no field given, `volume` above 100, or a body that is not valid JSON of that shape; nothing is changed |
| `404` | the id is unknown, or the satellite is not approved |
| `503` | `nidoo-sound` is stopping |

Without a broker, or without the hub, speakers are approved here:

`GET /players/waiting` returns `200` with the connected speakers that are not
allowed yet, sorted by name:

```json
[{"id": "0123456789ab", "name": "satellite-kitchen", "connected": true}]
```

`POST /players/{id}/allow` allows a speaker (`204`, no body); `DELETE
/players/{id}` forgets one, allowed or waiting (`204`). A forgotten speaker that
is still on the network comes back as waiting. Both take the `id` from either
list:

| Status | When |
|---|---|
| `204` | done |
| `404` | no speaker with this id; the body is `{"error": "no speaker <id>"}` |
| `503` | `nidoo-sound` is stopping; the body is `{"error": "nidoo-sound is stopping"}` |

## MQTT

Per satellite (`<sid>` = first 12 hex characters of SHA-256 of its Sendspin
`client_id`), retained:

| Entity | Discovery | State | Command |
|---|---|---|---|
| Volume (number, 0–100) | `homeassistant/number/nidoo_sound_<sid>/volume/config` | `nidoo-sound/<sid>/volume` | `nidoo-sound/<sid>/volume/set` |
| Mute (switch) | `…/switch/nidoo_sound_<sid>/mute/config` | `nidoo-sound/<sid>/mute` | `…/mute/set` (`ON`/`OFF`) |
| Allowed (switch) | `…/switch/nidoo_sound_<sid>/allowed/config` | `nidoo-sound/<sid>/allowed` | `…/allowed/set` |
| Connected (binary sensor, diagnostic) | `…/binary_sensor/nidoo_sound_<sid>/connected/config` | `nidoo-sound/<sid>/connected` | |
| Address (sensor, diagnostic) | `…/sensor/nidoo_sound_<sid>/address/config` | `nidoo-sound/<sid>/address` (IPv4, empty when not connected) | |

Availability: `nidoo-sound/status` (`online`, last will `offline`).

Remove: `nidoo-sound/<sid>/remove/set` (any payload, not retained) forgets the
satellite: it is dropped from `players.json`, its connection is closed and
every topic above is cleared with an empty retained payload (discovery first,
so the hub drops the entities). A board still on the network reconnects as a
new satellite, not allowed.

Speech: the hub publishes `nidoo-sound/speak` (not retained) as
`{"id", "url", "players": ["<sid>", …]}`. The service fetches `hub_url + url`
(a WAV, at most 60 s), and plays it on those players over the music, which is
turned down by 15 dB with a 150 ms fade while the sentence plays. One sentence
at a time; up to four wait, a fifth is dropped with a warning.

Hold: while someone talks to a satellite, the hub publishes `nidoo-sound/hold`
(not retained) as `{"id", "players": ["<sid>", …], "for_ms"}`. Those players get
silence instead of music (speech is still mixed in) until `for_ms` runs out (at
most 60 s) or a `for_ms: 0` releases that `id`; the music then fades back in over
150 ms. Holds are never saved, so a restart brings the music back at once.

Played: once a sentence's last sample plays on the satellites (on the shared
clock), the service publishes `nidoo-sound/spoken` (not retained) as
`{"id": "<clip id>", "played": true}`; a sentence that is dropped (no satellite,
queue full, fetch failed) is reported at once with `"played": false`.

## Protocol and known deviations

It speaks the Sendspin protocol **1.0.0-rc1** as implemented by ESPHome
2026.10.2 (sendspin-cpp 0.9.3): Noise `KKpsk2` with the published Sentinel
PSK (the satellites' unpaired access), the `player@v1` role, clock sync, one
group holding every player, player volume and mute. ESPHome and this server
are updated together. Players that list their commands in `client/hello` and
send only changed fields in later `client/state` messages (sendspin-js 5.0.0,
the browser player) work too.

Deliberate subset of the spec, which asks more of a full server:

- **One format, as PCM or FLAC**: 48 kHz, stereo, 16 bit, the input's
  format. The spec asks servers to produce FLAC and PCM at 44.1 kHz, in mono
  and (FLAC) at 24 bit too; a player that lists none of the two 48 kHz
  stereo 16-bit entries still gets PCM in that format. No Opus.
- **Both connection directions, one advertised**: the server connects to
  players advertising `_sendspin._tcp` and accepts players on port 8927, path
  `/sendspin`, but does not advertise `_sendspin-server._tcp` itself (a
  player that both advertises and dials advertised servers would get two
  connections); a client-initiated player is given the URL.
- **No pairing**: unpaired access with the Sentinel PSK only, so no
  protection against a man in the middle on the LAN.
- No controller, metadata, artwork or visualizer roles; no `group/update`.

`LICENSE-SENDSPIN-SPEC.md` is the Sendspin specification's licence
(Community Specification License 1.0), kept in this crate's root for its
patent grant. "Sendspin" is a trademark of its owners; this crate is an
independent implementation.
