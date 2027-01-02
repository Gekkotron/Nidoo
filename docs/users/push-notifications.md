---
title: Push notifications
sidebar_position: 8
description: How the hub sends alerts to the Android app through Firebase Cloud Messaging and to ntfy, the topics it uses and its settings.
---

The hub sends the house's push notifications to the Android app through Firebase Cloud Messaging, and, when set up, to an [ntfy](#ntfy) topic. The two channels are independent: either works without the other, and a failure of one never holds back the other. Without a Firebase key the hub keeps the alert history and sends nothing to the app, with one warning at start. The hub starts either way.

## Turn it on

Open **Settings → Notifications** (or the Notifications card in the Services step of the setup wizard), choose the Firebase service-account key file (`.json`) and save. The page reads the key's project id and shows it as **Project: …**, and refuses a file that has no `project_id`. The key is stored in the hub's database and is write-only: once saved, the page shows only that one is set, and nothing is copied onto the host. Saving restarts the hub. To turn push off, clear the key (`"service_account": null` through the API).

Without a key the hub keeps the alert history and sends nothing, with one warning at start. A key that is not valid stops the save with an error. The key is never logged or returned by the API.

## ntfy

[ntfy](https://ntfy.sh) delivers notifications over plain HTTP to its own app, on Android and **iPhone**, or to a browser. It needs neither the Nidoo app nor a Firebase account, and the server can be your own.

Under **Settings → Notifications** (or the Notifications card of the setup wizard), fill in:

| Field | Meaning |
| --- | --- |
| Server address | `https://ntfy.sh` or your own server, `http://` or `https://`. A LAN address is fine. |
| Topic | Letters, digits, `-` and `_`, 64 at most. Subscribe to the same topic in the ntfy app. |
| Access token | Only for a protected topic. Sent as `Authorization: Bearer`. It is write-only: the hub never returns or logs it. Moving to another server asks for it again. |
| Hub address for your phone | Optional: see [Links and snapshots](#links-and-snapshots). |
| Send to ntfy | Which alerts go there, all by default (below). |

On a public server anyone who knows the topic can read it, and publish to it: pick a long, random one, or protect it with a token.

| Switch | Alerts |
| --- | --- |
| Alarm | Everything on the `alarm` channel: triggers, offline sensors, arming and disarming. |
| Camera alerts | Everything on the `camera` channel, such as [Frigate](cameras.md) events. |
| Automations and other notifications | Flow `notify` cards, the MCP tool and producers on the broker. |
| Device and system health | The hub's own `system` alerts: device health, sensors, outages, restarts, history drops and backups. |

Each alert is one `POST <server>/<topic>` with the body as the message, the title, tags for its channel and this priority:

| Alert | ntfy priority |
| --- | --- |
| Silent | 2 |
| Alarm channel, or `critical` | 5 |
| `warning`, or the security or camera channel | 4 |
| Everything else | 3 |

The alert id is sent as `X-Sequence-ID`, so on a recent ntfy server an update replaces the notification it updates (an older one shows both). A `cancel` sends nothing, and alert buttons such as **Disarm** are not shown: reply from the app or the web UI. Messages wait for the server one at a time (10 s each, 64 at most) and are **not retried**: a failure is logged.

### Links and snapshots

A snapshot's address is usually on your LAN and behind Frigate's login, so the hub sends none by default. Set **Hub address for your phone** to the address your phone reaches the hub at (a VPN address, a reverse proxy, or the LAN address if only used at home) and:

- tapping a notification opens that address;
- a camera alert whose picture the hub serves attaches it as `<hub address>/api/v1/media?url=…`, fetched by your phone through the hub.

The hub has no login, so think twice before making that address reachable from the internet. With a Frigate **media address** different from its API address, snapshots point there and are not attached.

## Configuration

The Firebase key and ntfy are the only fields with a screen. The topics and limits keep these defaults, and change through `PUT /api/v1/settings/push` or the `set_settings` MCP tool (send the whole section back; see the [Settings reference](../reference/configuration.md#push)):

| Field | Default | Meaning |
| --- | --- | --- |
| `prefix` | `"nidoo/push"` | `<prefix>/notification/<source>`, `/tokens/<installId>`, `/responses`, `/history`. |
| `retry_interval` | `60` | Seconds between two passes of the retry queue. |
| `max_retries` | `10` | Attempts before a queued alert is given up. |
| `history_size` | `100` | Alerts kept in the history. |
| `history_days` | `7` | Days an alert stays in the history. |
| `ntfy` | off | `{url, topic, token, hub_url, sends: {alarm, camera, flow, device_health}}`. A read shows `token_set` instead of `token`. Leaving `ntfy` out of a save keeps it; `"url": null` with no topic turns it off, and `"token": null` removes the token. |

## How it works

Producers publish an alert (a v1 or legacy payload) on `nidoo/push/notification/<source>`; the hub normalises it, adds it to its history and sends it through FCM to every app install registered on `nidoo/push/tokens/<installId>`. Sends that fail for a transient reason are retried from memory every `retry_interval` seconds, up to `max_retries` times; a dead token is cleared on the broker. Parts of the hub that raise alerts themselves hand them to the same path in process, without the broker. Camera alerts from Frigate are one such part; see [Cameras (Frigate)](cameras.md).

A v1 payload with the same `id` and `cancel: true` withdraws an alert: the app dismisses the notification and the history keeps the entry, marked resolved. Adding `remove: true` (which implies `cancel`) deletes the entry from the history as well, for an alert whose content no longer exists. The app receives it as a plain cancel.

| Topic | Direction | Retained | Content |
| --- | --- | --- | --- |
| `nidoo/push/notification/<source>` | producer → hub | no | v1 or legacy payload |
| `nidoo/push/tokens/<installId>` | app → hub | yes | `{token, device_name, lang, updated_at}`; an empty payload unregisters |
| `nidoo/push/responses` | app / web → producer | no | `{id, action, install_id, ts}` |
| `nidoo/push/history` | hub → app, web | yes | JSON array of the normalised alerts, newest first |

After each (re)connect the hub waits for its subscription to be acknowledged, then 2 s more for the retained tokens, before it sends; alerts arriving meanwhile wait in the queue. The history is the retained `nidoo/push/history` itself: the hub adopts it at its first sync.

### Silent commands

The hub can also send a **silent command**: a data message `{"v": "1", "cmd": "<name>"}` that the Android app acts on without showing anything. It is not an alert: it never enters the history, it is sent at high priority with a short lifetime, and it is not retried (a retry would come too late). The only one today is `presence_refresh`, sent by the [alarm](alarm.md#presence) when its entry delay starts: each phone takes a fresh location fix and republishes its tracker. A command is not sent before the token map has synced after a (re)connect. The iOS app has no push, so it gets none.

### Limits

Anything that can publish on the broker can reach these topics, so the hub bounds what it takes from them:

- **Alerts on the broker**: each `<source>` gets a burst of 10 alerts, then one every 6 s; all sources together get a burst of 30, then one every 2 s. Alerts over the limit are dropped (the hub logs the first drop of a run, then how many it dropped once the source is back under). Alerts the hub raises itself (alarm, Frigate, watchdogs, flows, MCP) are not limited.
- **Installs**: at most 32 registered at once. A new install past that is refused and logged; one already registered can still update its token, and an empty payload frees its slot. A token over 1024 characters, or a registration over 4 KiB, is ignored.

## Service outage pushes

Weather and the Solar forecast can each send a `system` alert when their outside service has been unreachable for 30 minutes ("Weather unreachable", `warning`), and one more when it answers again ("Weather reachable again", `info`). Each is a switch, off by default, in that service's settings. See [Weather](weather.md#tell-me-when-open-meteo-is-unreachable) and [Solar forecast](solar-forecast.md#tell-me-when-solcast-is-unreachable).

The hub's own services use the same alerts with a shorter wait: the broker, Zigbee2MQTT and the database each send the "unreachable" alert after 5 minutes without an answer, and the "reachable again" alert when they answer. The service is named in the alert (`service` is `broker`, `zigbee2mqtt` or `database`), and `minutes` is sent as a string for every service. Their switch is **Notify me** on [System health](system-health.md#notify-me).

## Hub restart pushes

When the hub starts after an unexpected stop (a crash, a power cut, a kill), it sends one `system` alert, "Hub restarted", `warning`, with the minutes it was down when that is known. Its localisation key is `hub.restarted_unexpectedly`, with the argument `minutes` as a string; the argument is left out when the downtime is unknown. A clean restart, such as `docker compose restart`, sends nothing. The switch is **Notify me** on [System health](system-health.md#notify-me), off by default.

When the hub restarted because a core part of it failed, the alert is the same ("Hub restarted", `warning`) with the text "The flow engine failed and the hub restarted (down 1 min)." Its key is `hub.restarted_task_failed`, with the arguments `task` (the internal id of the part, not a display name: `mqtt link`, `http server`, `flow engine`, `alarm`, `push retry`, `climate`, `network`, `weather`, `solar`, `outage watch`, `system`, `supervisor`, `acl tail`, `history writer` and `history rollup`) and `minutes`, both strings; `minutes` is left out when the downtime is unknown. The same task sends at most one such push per hour.

## History drop pushes

When the history has lost states, the hub waits until the drops stop and then sends one `system` alert, "History lost states", `warning`, with the text "History lost 1240 states between 14:02 and 14:09." The times are in the house time zone, and carry the date when the drops span two days. Its key is `history.states_dropped`, with the arguments `count`, `from` and `to`, all strings. The switch is **Notify me** on [System health](system-health.md#notify-me).

## Device health pushes

The [device health](system-health.md#device-health) watch sends one `system` alert, "N devices need attention", `warning`, with the id `device-health`, so each one replaces the one before. Its body lists up to eight devices with their problems, for example "door: battery 9%". When the last flagged device recovers, the hub sends a `cancel` on the same id. The switch is **Notify me** on [System health](system-health.md#notify-me).

Its key is `devices.need_attention`, with these arguments, all strings:

| Argument | Meaning |
| --- | --- |
| `n` | The number of devices in the alert. |
| `names` | The first device names, comma-separated (as many of the first eight as fit in 200 characters). |
| `more` | How many devices `names` leaves out. |
| `low_battery` | How many devices have a low battery. |
| `silent` | How many devices are silent. |
| `weak_link` | How many devices have a weak link. |
| `offline` | How many devices are offline. |

## Sensor supervisor pushes

The [sensor supervisor](system-health.md#sensor-supervisor) sends on the `system` channel, from source `system`, with a time to live of 24 hours. An opened problem is `warning` and a recovered one is `info`.

| Alert | Title (English fallback) | Key |
| --- | --- | --- |
| Stuck sensor | "<name> looks stuck · <room>" | `supervisor.stuck` |
| Stopped reporting | "<name> stopped reporting · <room>" | `supervisor.silent` |
| Impossible value | "<name> reads an impossible value · <room>" | `supervisor.impossible` |
| Back to normal | "<name> is back to normal · <room>" | `supervisor.recovered` |
| Several sensors wrong | "N sensors look wrong" | `supervisor.group`, `state` `wrong` |
| Several back to normal | "N sensors are back to normal" | `supervisor.group`, `state` `recovered` |

The room is the sensor's room as it is named when the push is sent. A title has no "· <room>" when the sensor is in no room, or when its name already says the room (ignoring case), as in "Kitchen smoke".

The body gives the evidence, for example "Same value (15.0 °C) for 14 h, usually changes within 3 h. Check the sensor." A grouped body lists the first three names, each as "name (room)" under the same rule, then "and N more".

The keys `supervisor.stuck`, `supervisor.silent`, `supervisor.impossible` and `supervisor.recovered` take these arguments:

| Argument | Meaning |
| --- | --- |
| `name` | The sensor's name. |
| `room` | The room's current name. Absent for a sensor in no room. Sent even when the name already says the room. |
| `check` | `stuck`, `silent` or `impossible`. |
| `value` | The value, to one decimal, when known. |
| `unit` | The unit, when known. |
| `hours` | The hours shown in the alert text. |
| `usual` | The usual hours between two changes. Only when the check used the usual gap. Absent for the offline trigger and for impossible values. |

`supervisor.group` takes `state` (`wrong` or `recovered`), `n` (the number of sensors), `names` (the first three, comma-separated, each with its room as in the body) and `more` (how many names are left out).

A single alert carries the sensor's `entity_id`, so the app opens the sensor. An opened single alert has one button, **Mute this sensor** (action `mute`). Tapping it publishes `{"id": "<alert id>", "action": "mute"}` on `nidoo/push/responses`. The sensor is added to the ignored list and its problems close without a push. Group alerts have no button.

Alert ids are `supervisor-<check>-<entity_id>-<opened_at>` for an opened problem, `supervisor-recovered-<check>-<entity_id>-<opened_at>` for a recovered one, and `supervisor-group-<check or "problem" or "recovered">-<time>` for a group.

## Alarm pushes

The native alarm sends on its own channel, `alarm`, from source `alarm`. A triggered alarm is a critical alert with a **Disarm** button: tapping it sends the reply on `nidoo/push/responses`, and the hub disarms the alarm if that alert is still open (a reply to an alert already cleared, or to an id it never sent, is ignored). The hub listens on the reply topic at all times. Arming and disarming send an info push that names the mode and who did it, with any sensor left open at arm. See [Alarm](alarm.md#phone-push).
