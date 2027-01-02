---
title: System health
sidebar_position: 18
description: How the hub's own figures are shown in Settings → System, what each tile means, how a clean stop is told from a crash, and the restart push.
---

The hub measures itself and the machine it runs on, and keeps the figures for 90 days. **Settings → System** shows them as tiles, and each figure is also an ordinary sensor, so a dashboard can chart it and a flow can act on it, like any other entity.

The hub samples every minute. The machine figures are the whole server, and the hub's own share is shown next to them, so you can see whether the load comes from the hub or from something else on the host, such as the database or the broker.

## The page

The top of **Settings → System** is the **uptime card**: how long the hub has been up, since when, the share of the last 30 days it was up, and how many restarts it had. Tap it to open the [restart list](#restarts).

Under it, one tile per figure. Each shows its current value, a line of detail and, where it makes sense, a small trend over the last 24 hours:

| Tile | Shows | Detail line |
| --- | --- | --- |
| CPU | the whole server's processor use, in % | the hub's share |
| RAM | the server's memory in use, in % | the hub's memory, in MB |
| Disk | the used share of the disk that holds the hub's data | the database size |
| Temperature | the processor temperature, in °C | |
| Devices | the devices the hub knows | the number of entities |
| Retained | the messages the broker keeps for the retained topics | |
| Commands | the commands the hub sent today | |
| History drops | the states the history lost since the hub started (left out when history is off) | when the last drop happened |
| Engine lag | the times the flow engine fell behind its event feed since the start | when it last happened |
| Flow failures | the flow runs that failed today | |
| Broker | up or down (red when down) | since when |
| Zigbee2MQTT | up or down (red when down) | since when |
| Database | up or down (red when down) | since when |

Tap a CPU, RAM, Disk or Temperature tile to open its full chart. It has the 24 h, 7 d and 30 d ranges, with the server and the hub as two lines and a key, the same look as the [history](history.md) chart of an entity.

The three tiles after Commands are the hub's own counters. A counter at zero reads **never** and is quiet. Above zero it turns amber. A drop or a lag counted since the start but with no known time reads **since start**. Tap **Flow failures** to open the [flows](flows.md) page and see which flow failed. The Flow failures tile has no detail line.

A tile reads **unknown** when the hub cannot measure it right now. This is not a fault. A machine that exposes no temperature sensor, such as many virtual machines, has no Temperature tile at all. A broker that does not report its retained count leaves the Retained tile unknown.

## Restarts

Tap the uptime card for the restart list. It covers the last 30 days, newest first. Each row has the time the hub started, how long it was down before that, and whether the stop before it was a **clean stop**, an **unexpected stop**, a **task failed** stop, or the **first start** (the first time the hub ever ran on this data). A **task failed** row names the part that failed by its display name, such as "Task failed: Flow engine".

When a core part of the hub stops, the hub does not limp on without it. The core parts are the MQTT link, the web server, the flow engine, the alarm, the push retry, the history writer and the other background services. If one of them ends or crashes, the hub exits on purpose, so it restarts itself and the house keeps working. The restart list then says which part failed. This relies on the container restart policy: the Docker install sets `restart: unless-stopped` in `compose.yml`, which brings the hub back up. A part that is only waiting for a setting you have not entered is not a failure and does not restart the hub.

The same view is at [`GET /api/v1/system`](../reference/http-api.md#system-health), and an assistant reads it with the `system_status` tool (see [MCP tools](../reference/mcp-tools.md)).

The uptime percentage is the time the hub was up in the last 30 days, divided by that window. A hub younger than 30 days is measured from its first start, so it is not marked down for time before it existed. With no restart recorded it reads 100 %.

## Logs

The **Logs** link at the bottom of the page opens the hub's own log: the last 1000 lines it wrote since it started, newest at the bottom, errors in red and warnings in amber. The chips pick the least severe level shown (Errors, Warnings, Info or Debug), **Refresh** reads it again, and **Copy** puts the lines on the clipboard, each with its time, to paste into a bug report. The log is kept in memory only, so a restart empties it, and it holds only what the hub's log level lets through (`[log] level`, `info` by default): Debug has lines only when the hub runs at `debug`. Like the rest of the page, it needs no login, so do not expose the hub to the internet.

## Clean and unexpected stops

The hub writes a small file, `system-heartbeat.json`, in its data directory (`./data/` for the Docker install). While it runs it refreshes the file every minute. When it stops on purpose, it writes a note that the stop was clean, with the time.

At the next start the hub reads that file:

- **Clean stop**: the note is there. Stopping with `docker compose stop`, `docker compose restart` or `docker compose up -d` counts as clean, so an update does not look like a fault. A stop that arrives while the hub is still starting is clean too.
- **Unexpected stop**: there is no note, only the last heartbeat. A crash, a `kill -9`, a power cut or a host that froze all look like this. The downtime is counted from the last heartbeat, so it is accurate to about a minute.

Only an unexpected restart or a task failure sends a push. A clean restart is recorded and shown in the list, and nothing is sent.

## Repair mode

Nidoo checks its settings each time it starts. If some of them are not valid, for example a weather setting with no city, the hub does not exit. It starts in **repair mode**: only the web page runs, with no devices, flows, alarm, history or other services, so nothing acts on settings that are wrong. The log and the startup banner give the address to open.

The page opens with the heading **Some settings are not valid**, then lists every problem, grouped by the part of the settings it belongs to: Advanced, Climate, Weather, Location or Solar forecast. Press **Fix** beside a group to open its form. The Advanced and Climate groups open as text (JSON) instead, since no form shows every value they check. An error shows, with nothing saved, if the text is not valid JSON or if a key was renamed, added or removed: the hub would ignore an unknown key and reset a missing one to its default.

When you save, the hub restarts. It stays in repair mode while any problem is left and starts normally once none is. A save is accepted as soon as the group you edited is valid, even if another group still needs work. Nothing is changed for you: a value keeps what it holds until you change it.

## Notify me

At the bottom of the page, **Notify me** is off by default. Turn it on to receive these pushes on the Android app (see [Push notifications](push-notifications.md)):

- **Hub restarted unexpectedly**: one push after the restart, with how long the hub was down when that is known. A clean restart sends nothing.
- **Hub restarted after a task failure**: one push after the restart that names the part that failed, such as "The flow engine failed and the hub restarted (down 1 min)." If the same part fails again within an hour (a restart loop), no new push is sent; every restart still appears in the restart list.
- **History lost states**: one push once the history stops dropping states, with how many were lost and between which times, such as "History lost 1240 states between 14:02 and 14:09." It is sent once per episode, not once per state.
- **Broker, Zigbee2MQTT or database unreachable** for 5 minutes in a row: one "unreachable" push. When it answers again, one "reachable again" push follows. A shorter outage sends nothing, in either direction.
- **Devices need attention**: the [device health](#device-health) digest, when the list of devices with a problem changes.

The switch is also `PUT /api/v1/system/notify` in the [HTTP API](../reference/http-api.md#system-health).

The restart push still goes out if the database is down at that moment, because the hub keeps the restart record until the database is back.

## Device health

The device health digest lists the Zigbee devices that need a look:

- **Low battery**: 20 % or less.
- **Silent**: no change for 3 days or more (a new value, attribute or availability). A device with nothing on record is not counted.
- **Weak link**: a link quality under 30 (the scale is 0 to 255).
- **Offline**: Zigbee2MQTT reports the device offline.

The worst devices (most problems) come first. The device sheet on the Devices page shows **Last seen**, how long ago the device's latest message arrived. It follows the live state of the device's entities, so on a page left open it updates each time the device reports. Right after a hub restart, a device that has not reported yet shows the time of its last recorded value change, which can be older than its last message, until its next message.

Read it with the MCP tool `device_health` or `GET /api/v1/devices/health` ([MCP tools](../reference/mcp-tools.md), [HTTP API](../reference/http-api.md)); both take `battery_pct`, `silent_days` and `weak_link` to change the limits.

With **Notify me** on, the hub looks every hour (the first time 10 minutes after it starts) and pushes one "devices need attention" alert, listing up to eight devices, when a device or a problem is added to the list. A battery going from 19 % to 18 % is not a change, and in a partial recovery the device that recovers leaves the list without a push. The next alert replaces the previous one. The push uses the default limits above. To keep a value that wanders around a limit from alerting again and again, a device already flagged stays flagged until it clears the limit by a margin: a weak link until its quality reaches 40, a low battery until it is above 25 %. A problem that cleared and comes back later alerts again. A flow can act on the same list: the **Device health** card ([`trigger.device_health`](../reference/flow-nodes.md#triggerdevice_health)) starts when a device enters it, with **Notify me** on or off. When the last device recovers, the alert is cancelled, so it no longer shows as open on the phone or in the push history. Right after a start, until Zigbee2MQTT has sent its device list, the watch skips its looks: they neither cancel the alert nor forget what the watch remembers. Once the list has arrived, an empty one counts as all clear: if you unpair every device, the alert is cancelled.

The watch remembers what it already pushed, and when it last saw each device, in `device-health.json` in the data folder. A hub restart or update therefore does not push the same list again, and does not make a device look silent for longer than it is: the push counts a device's silence from the later of its recorded change and the last time the watch saw it before the restart. The report and the MCP tool use the recorded change alone. The alert's localisation key is `devices.need_attention` ([Push notifications](push-notifications.md#device-health-pushes)).

## Broker logins

With the broker that comes with Nidoo, the page also has a **Broker logins** panel. Each client of the broker has its own login (see [Security](security.md#the-broker)), but a client set up before those logins existed may still connect with the hub's. The panel lists them: client id, address and when it last connected. A client shows up when it connects, so restart the broker once (`docker compose restart mosquitto`) to see every one. When the list is empty, **Change the hub's password** closes the hub's login to everyone else; see [Moving the clients off the hub's login](security.md#moving-the-clients-off-the-hubs-login).

The list comes from the broker's log. Without `log_dest topic` in `mosquitto.conf` the panel says the broker sends the hub no log; `init-bundled` adds that line on an upgrade.

## Sensor supervisor

The sensor supervisor checks the numeric sensors of the house once an hour and tells you when one looks wrong. It runs one hour after the hub starts, then every hour. It needs the database. Without one it does nothing, and its card says **Needs the database**.

Only sensors that report a number are checked. Secret entities are never checked.

Diagnostic and config sensors are not checked by default. These are device figures, not measurements: a Zigbee2MQTT **Linkquality** (the radio link quality), or a battery-powered device's own temperature, can stay at one value for hours by nature. Weak radio links are already reported by the [device health](#device-health) digest. Turn on **Watch diagnostic sensors** in the card to check them too. When a diagnostic sensor stops being checked, its open problem closes quietly, with no "back to normal" push.

### The three checks

- **Stuck**: the sensor still reports, but its value has not changed for much longer than usual. "Usual" is the longest gap between two value changes over the last 14 days, recomputed once a day. Gaps that overlap an earlier problem of the sensor are left out. The alert needs the time since the last change to pass both the usual gap times the sensitivity factor and 6 hours. It also needs a report from the sensor in the last hour, or in the usual gap if that is longer. A value the sensor rests at is never stuck: when at least 3 of its 5 longest flat periods held the same value, such as a plug at 0 W overnight, it can sit there as long as it likes, for example through a two-week holiday.
- **Stopped reporting**: the sensor has not reported for longer than the same limit, or it has been unavailable for longer than that same limit. A device you switch off every night, such as a PC, has learned its nightly gap, so it does not alert every evening. The report clock starts when the hub starts or when the broker link comes back. This check pauses while the broker link is down or the Zigbee2MQTT bridge is offline, because that outage has its own push.
- **Impossible value**: the value is outside what the sensor can measure. Only the units in this table are checked. Other device classes, including power, and other units are not checked.

| Sensor | Unit | Accepted range |
| --- | --- | --- |
| Temperature | °C | -50 to 1 372 |
| Humidity, battery, moisture | % | 0 to 100 |
| Illuminance | any | 0 or more |
| Pressure | hPa | 800 to 1200 |
| Voltage | V | 0 to 300 |
| CO2 | ppm | 0 to 10 000 |

The temperature ceiling is the top of a type K thermocouple's range, so a stove's flue probe or an oven probe running at several hundred degrees is not flagged.

The impossible-value check works from the first day.

### Learning period

A sensor needs at least 7 days of history and 20 value changes in the 14 days before the stuck and stopped-reporting checks apply to it. The impossible-value check applies from the first day. A sensor still learning counts as stopped reporting once it has been unavailable for more than 24 hours.

A sensor that is flat by nature, such as a battery at 100 %, never gets a usual gap, so it never alerts as stuck.

### Sensitivity

The sensitivity sets the factor that the usual gap is multiplied by: **low** 3, **normal** 2, **high** 1.5. A higher sensitivity raises alerts sooner.

### Problems and pushes

A problem is one sensor with one check.

- When a problem opens, one warning push is sent. While it stays open, nothing more is sent.
- A problem closes only on clear evidence: the value changes, the sensor reports again or is back online, or the value is back in range. Then one "back to normal" push is sent. A check that can no longer run keeps its problem open.
- Open problems are stored. A hub restart does not send their push again and does not lose the "back to normal" push.
- When more than three problems open in one run, they are sent as one grouped push with no Mute button. The "back to normal" pushes of one run are grouped the same way.
- Removing a sensor from the house closes its problems without a push.

Each single warning push has a **Mute this sensor** button. Tapping it adds the sensor to the ignored list and closes its problems without a push. To un-mute, remove the sensor from the ignored list on the page.

The push texts and their keys are listed in [Push notifications](push-notifications.md#sensor-supervisor-pushes).

### The card

The card **Sensor supervisor** is on **Settings → System**, under **Notify me**. It has:

- the switches **Supervise sensors**, **Notify me**, **Tell me when it is back to normal** and **Watch diagnostic sensors** (off by default). Turning off **Supervise sensors** clears the open problems without a push. Turning **Notify me** back on does not push the problems already open;
- the sensitivity chips **Low**, **Normal** and **High**;
- the open problems, such as "Tank temperature · Cellar — stuck for 14 h" (the room is left out when the sensor has none or its name already says it), each with a **Mute** button;
- a line "Learning: N sensors have less than 7 days of history";
- the ignored sensors, each with a remove button, and an **Add** button that opens a sensor picker.

Each change is saved at once. The hub does not restart.

The same settings are available over HTTP and MCP, see [HTTP API](../reference/http-api.md#system-health) and [MCP tools](../reference/mcp-tools.md#house).

## Retention

The system figures are recorded like any other sensor, about one reading a minute each. Their history and the restart log are kept **90 days**, and older rows of those sensors are removed once a day. The rest of the history is not touched: its own rules are the same as before, see [History](history.md#retention).

The charts stop at 30 days on this page. A dashboard chart of a system sensor can look back the full 90 days.

## The sensors

Each figure is an entity on a device called **Nidoo hub**, in the diagnostic section, with an id that starts with `system_`. They are listed here for flows and dashboards.

| Id | Name | Unit |
| --- | --- | --- |
| `system_cpu` | CPU | % |
| `system_cpu_hub` | Hub CPU | % |
| `system_ram_used` | RAM used | MB |
| `system_ram_hub` | Hub RAM | MB |
| `system_disk_used` | Disk used | GB |
| `system_db_size` | Database size | GB |
| `system_temperature` | Temperature | °C |
| `system_devices` | Devices | none (count) |
| `system_entities` | Entities | none (count) |
| `system_retained` | Retained messages | none (count) |
| `system_commands` | Commands today | none (count, back to 0 at local midnight) |
| `system_started` | Started | timestamp |
| `system_broker` | Broker | connectivity: on when up |
| `system_zigbee2mqtt` | Zigbee2MQTT | connectivity: on when up |
| `system_database` | Database | connectivity: on when up |
| `system_last_backup` | Last backup | timestamp of the last successful [backup](backup.md) |

A sensor that cannot be measured is marked unavailable rather than reading an old value. `system_last_backup` is unavailable until the first successful backup, and keeps its time when a later backup fails. The temperature sensor is not published at all when the machine has none.

In a flow, a service's connectivity sensor works like a [network](network-presence.md) sensor: a **When** card on `system_database` with the value off fires when the database goes down, and the value is `false` in JSON.

## In the Android app

The app receives the restart and outage pushes like any other. It shows the system sensors like any other entity, in the diagnostic section. There is no System screen in the app.
