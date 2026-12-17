---
title: Security
sidebar_position: 13
description: What the hub does not protect in v1, what that means for your LAN and how to keep it off the internet.
---

There is no authentication yet, and that is deliberate for v1. The hub binds on `0.0.0.0` (the HTTP bind address, port 8081 by default) and serves the REST API, the WebSocket, the MCP endpoint and the web UI on that one listener, with no login on any of them. It answers any origin (CORS `*`) and its MCP endpoint accepts any `Host` header. Any device on the LAN, and any web page open in a browser on the LAN (through DNS rebinding), can therefore read the whole house and send commands, alarm arming and disarming included. Authentication and TLS arrive in a later phase.

:::danger Keep the hub off the internet
No port forwarding, and no exposure through a reverse proxy without authentication in front of it.
:::

The live stream (`/ws`) refuses a page whose `Origin` is not the address it was sent to (`403`). Behind a reverse proxy that address is the `Host` header, or, when the proxy rewrites `Host` to the hub's own address (nginx's default), any host listed in `X-Forwarded-Host`. Have the proxy keep the browser's `Host` (`proxy_set_header Host $http_host;` in nginx) or send it on (`proxy_set_header X-Forwarded-Host $http_host;`), port included when it is not the default one. Caddy and Traefik send `X-Forwarded-Host` on their own. Without either, the web UI loads but its live updates stop.

## The native alarm

The hub can run the alarm itself, optional and off by default (see [Alarm](alarm.md)). It has **no codes or PINs**: the panel asks for none to arm or disarm, because the hub has no authentication to protect a code with. Anyone who can reach the hub on your LAN can disarm it. Anything that can publish on the broker can disarm it too: the panel's command topic `<alarm prefix>/panel/set` takes `DISARM` from any login allowed to publish there: on the bundled broker the hub's and the phone app's (the app's alarm buttons use it, so its login keeps that right), not Zigbee2MQTT's, nidoo-sound's or Frigate's, and a remote's button press is just a message on the broker. The hub cannot tell who sent such a message. The push **Disarm** button is checked: the hub acts only on the reply to a trigger alert it sent and that is still open, so a reply with a made-up id, or one to an alert already cleared, does nothing. Keep the broker private (no anonymous access, a login per client), keep the alarm's sirens and the hub on your own network, and read the caveat above before you rely on it.

## Settings and secrets

The setup and settings routes have no login either: anyone on the LAN can read or change the hub's settings, and can reach the wizard of a hub that has not finished setup. Secrets are write-only through the API (a read says only `{"set": true}`; the one exception is the [phone setup code](#the-phone-setup-code)), the MQTT, database and Frigate passwords and the Home Assistant token must be entered again when their address (host and port) changes, and no log line or error carries one. They are stored in the hub's database (and in `data/settings-cache.json` and `data/hub.json`, both readable by the hub's user only). Back up and protect `./data/` and the database like any other secret store. See the [Settings reference](../reference/configuration.md#secrets).

The connection tests of the wizard and the Settings pages connect to whatever address they are given, so they could be used to probe other machines on your LAN through the hub. They are rate-limited: together they may connect 10 times in a row, then once every 6 seconds (see [HTTP API](../reference/http-api.md#limits)). The database test only reads: it never creates tables in the database it is pointed at; that happens when you save it.

### The phone setup code

One read is the exception: `GET /api/v1/setup/mobile-code`, the text of the QR code under **Settings → Mobile app**, carries the broker login, the Frigate login and the gateway key in clear, because the Android app reads them from it. The hub refuses it (`403`) to a browser page of another origin, so a web page open on the LAN cannot `fetch` it even though the rest of the API answers any origin: a browser that sends `Sec-Fetch-Site` gets it only from the hub's own page or the address bar, and an older one only when its `Origin` names the address the request came to.

That guard is for browsers only. A client that is not a browser (curl, a script, a device on the LAN) sends neither header and still gets the code: without authentication, anyone who can reach the hub can read the broker login. A page that uses DNS rebinding (a name of its own pointed at the hub's address) also looks like the hub's own page to the browser and still gets through; refusing it needs a list of the names the hub is reached by, planned with authentication. The broker login opens the whole broker, so treat the LAN as trusted, as above.

## What else to know

- `get_entity` and the `bindings` it returns hand out the raw discovery config; for a bridge other than Zigbee2MQTT that config could carry credentials in topics or templates.
- With a Frigate address set (**Settings → Cameras**) the hub also fetches alert media from Frigate with the configured login. It only ever requests an event's `snapshot.jpg`, `clip.mp4` or `thumbnail.jpg` on that origin and follows no redirect (plus, with live view on, a camera's `latest.jpg` and MJPEG stream, and `/api/config` for the camera list, which it never passes on), but any LAN client can request those, so give it a Frigate *viewer* account, not the admin. See [Cameras (Frigate)](cameras.md).
- A camera or image entity whose picture is a URL (`url_topic`, written by any broker login) makes the hub fetch that URL when the picture is asked for, with no login. The fetch refuses loopback, link-local (cloud metadata included), unspecified, multicast and broadcast addresses, unless the URL is on the Frigate address. An IPv6 address that carries an IPv4 one (IPv4-mapped, NAT64 `64:ff9b::/96`, 6to4 `2002::/16`, Teredo `2001::/32`) is judged by that IPv4 address, and the local-use NAT64 prefix `64:ff9b:1::/48` is refused whole. The hub's own HTTP port is refused on any address of the hub's host, its LAN addresses and the IPv6 forms that carry them included, so a picture URL cannot loop back to the hub. The fetch resolves the host once and connects to the address it checked, follows no redirect, gives up after 10 s (DNS lookup, request and body together), and serves only an `image/*` reply (anything else answers `502`), under a sandbox policy so an SVG cannot run a script. Private addresses stay allowed so LAN cameras keep working; they include the hub host's Docker bridge networks (`172.17.0.0/16` and up) and any VPN range it routes, so a broker login can still make the hub request a page there (a blind GET: only an image comes back).
- Discovery templates (`value_template` and the like) come from retained broker messages, so any broker login can supply one. The hub bounds each render: a template longer than 16 KiB is refused, a render stops after 50 000 instructions, and output past 64 KiB is an error. A runaway template fails instead of tying up the hub.
- Flows are retained on the broker in clear, so the hub refuses a flow whose `command` node carries an alarm code. Arm and disarm from a flow only on a panel that needs none. See [Flows](flows.md).

## Sound

`nidoo-sound` has no login either. Its ports are limited so that a device on the LAN cannot take over music that is already playing:

- The music input (TCP 4953) takes raw PCM from anyone, because the casting app cannot send a key. While music plays, only the device that is playing can reconnect; another one waits until the music stops. When nothing plays, any device on the LAN can start music in every room.
- The HTTP API (4954) that sets volume and mute listens on the hub host only (`127.0.0.1`). Set `http_bind = "0.0.0.0"` to open it to the LAN, with no login.
- A Mac satellite trusts the first `nidoo-sound` that connects to it and refuses any other server after that (**Forget server** resets it). A connection that has not finished the handshake no longer cuts the music. See [A Mac as a satellite](mac-satellite.md).
- The ESP32 satellites use Sendspin's unpaired key: any device on the LAN can still connect to one as its server, play on it or set its volume. Keep them on your own network.

## Speech input

The satellites sign what they send the hub with one shared key (`voice_key`, see [Talk to a satellite](talk-to-a-satellite.md)). The hub shows it once, when it is made, and no route reads it back. Making the first key needs nothing. Once a key exists, replacing it needs the current one (`POST /api/v1/assist/stt/key` with `{"current": "…"}`; **Replace key** asks for it). Without it the hub answers `403` and keeps the key, so a device on the LAN cannot cut the satellites off or get a key to send speech in their name. If every copy of the key is lost, delete `data/assist/stt/key` on the hub's host: the next **Create key** makes a new one.

## The broker

The broker that comes with Nidoo refuses anonymous clients, and each client has its own login. The logins travel in clear on port 1883 (no TLS yet). The passwords are in `data/bundled.json` on the host:

| Login | Client | May write |
| --- | --- | --- |
| `nidoo` | the hub | everything, and it reads the broker's own log (`$SYS/#`) |
| `nidoo-app` | the phone app, through the setup QR (see [Mobile app](mobile-app.md#the-apps-own-broker-login)) | everything but alerts (`nidoo/push/notification/#`), the alarm settings, the flow label catalog, the flows (`nidoo/automation/#`) and `$SYS/#` |
| `nidoo-z2m` | Zigbee2MQTT | `zigbee2mqtt/#` and its discovery (topics ending in `/config` under `nidoo/`) |
| `nidoo-sound` | nidoo-sound | `nidoo-sound/#` and the discovery of its speakers, under `nidoo/` or `homeassistant/` |
| `nidoo-frigate` | Frigate | `frigate/#` |

`nidoo-z2m` and `nidoo-sound` can neither write nor read the hub's own trees under `nidoo/`: alerts and push tokens (`nidoo/push/#`), flows (`nidoo/automation/#`), the alarm (`nidoo/alarm/#` and its discovery), the climate engine's documents (`nidoo/climate/house` and `nidoo/climate/zone/#`, not the discovery of a thermostat, which is under `nidoo/climate/` too), the flow labels, virtual entities, groups, network presence and solar documents. A leaked Zigbee2MQTT or sound login therefore cannot push a fake alert, register a phone, add a flow or disarm the alarm. Their discovery shares the `nidoo/` prefix with the hub's, so they can still publish discovery for a device of their own choosing.

A login is only as private as the client that holds it. The setup QR carries `nidoo-app`, so whoever reads it can still send push replies, register a push token and send `DISARM` on the alarm panel's topic (the app's buttons need these). These have their own items on the backlog.

### Moving the clients off the hub's login

An install from before these logins keeps working as it was: `init-bundled` adds the new logins to `passwd`, their passwords to `data/bundled.json` and their sections to the ACL, but every client keeps the login it was given, usually the hub's `nidoo`. nidoo-sound moves to `nidoo-sound` by itself at its next start, or, when the broker has not reloaded its logins by then, within 30 seconds of that reload (until then it stays on the hub's login and shows in the list below). For the others:

1. **Settings → System → Broker logins** lists the clients that still connect with the hub's login, by client id and address. The list comes from the broker's log (`log_dest topic` in `mosquitto.conf`, which `init-bundled` adds), so a client shows up when it connects. Restart the broker once (`docker compose restart mosquitto`) to see every client.
2. Give each one its own login: `nidoo-z2m` in Zigbee2MQTT's `configuration.yaml` (see [Install on Linux](install-on-linux.md#point-zigbee2mqtt-at-the-bundled-broker)), `nidoo-frigate` in Frigate's `mqtt` section. A device of your own (a hand-made bridge, the gateway) needs a login you add with `mosquitto_passwd` and a `user` section in the ACL, or the broker refuses all its topics.
3. When the list is empty, press **Change the hub's password**. The hub writes a new password for `nidoo` into `passwd` and keeps its current one until the broker reloads. Run `docker compose kill -s HUP mosquitto` on the host: within ten seconds the hub sees the broker accept the new password, saves it and restarts. A broker restarted for another reason has the same effect. **Cancel** puts the old password back while the change is still waiting. Any client still on `nidoo` loses the broker at that reload.

### The ACL file

`init-bundled` writes `data/mosquitto/config/acl` once and never overwrites a file you edited. On an upgrade it replaces only the ACL it shipped before these logins (the one that gave every login full access), and only when `passwd` holds no login of your own that relied on that. Otherwise it appends a section for each new login and leaves the rest of the file as it was; under the old `pattern readwrite #` line the new logins still get full access, so remove that line once every client has its own section. The ACLs shipped before the flows deny let `nidoo-app` write the flows: on the first upgrade past it, `init-bundled` adds `topic deny nidoo/automation/#` to the `nidoo-app` section of the file you have, whatever else you changed in it, and only once, so a line you take out again stays out. That deny names the default flow prefix. If you changed the discovery, push, alarm, climate or flow prefixes in the advanced settings, edit the ACL to match, then reload the broker with `docker compose kill -s HUP mosquitto`; `tools/update.sh` does that reload for you. With your own broker, nothing changes: the file is a sample you can copy from `crates/nidoo/assets/mosquitto.acl`. With the [ACL watchdog](watchdogs.md#broker-acl) on, each denial becomes an alert.

The hub bounds the damage on the push topics in any case: it registers at most 32 installs and rate-limits alerts per source (see [Push notifications](push-notifications.md#limits)).

## Remote access

The phone reaches the house from outside through [Nidoo-gateway](https://github.com/Gekkotron/Nidoo-gateway), usually exposed with Tailscale Funnel (see [Mobile app](mobile-app.md#remote-access)). The hub itself stays off the internet: only the gateway is public. The gateway decrypts each request with its key, refuses one older than 60 seconds or replayed, and forwards it on your network. Whoever holds the key can therefore send requests into your LAN, so the key's scope is what limits a stolen phone or a leaked setup code.

### Give the app a scoped key

On first start the gateway writes a key with the scope `*`: it may reach every address, the gateway host's own `localhost` included. Do not give that key to the app. A scope names endpoints, not TCP ports: `80` is the HTTP endpoint (`/gateway`), at any port of the allowed hosts, and `1883` the MQTT endpoints. Destinations are IP addresses or CIDR ranges; a host name sent to a scoped key is refused. The app needs:

- `80` to the hub (history) and to Frigate (alert pictures and clips), when you have cameras;
- `1883` to the broker.

With the hub and the bundled broker on `192.0.2.10` and Frigate on `192.0.2.20`, run on the gateway host:

```bash
python -m server.add_secret --scope 80,1883 --dest 192.0.2.10,192.0.2.20 --comment "Nidoo app"
```

It prints the new key. Then:

1. Put it in **Settings → Mobile app → Gateway key** and scan the new code on every phone (see [Mobile app](mobile-app.md#remote-access)).
2. Delete the `*` line from the gateway's `data/secret_key.txt` and restart the gateway. A phone still on the old key loses remote access.
3. The gateway's health check uses the first key of that file, so point its `HEALTH_CHECK_URL` at an address the key allows, such as the hub's `http://192.0.2.10:8081/health`.

A key keeps the broker login out of the gateway: through `1883` the phone still logs in to the broker as `nidoo-app`, and the broker's ACL applies (see [The broker](#the-broker)). Through `80`, the hub has no login (see the top of this page), so a stolen key can still read the house and send commands through the hub. Scoping keeps it from reaching the rest of your network.

### Tailscale

Funnel publishes the gateway's port to anyone who finds its `*.ts.net` name; the gateway answers `GET /health` without a key and refuses any other request it cannot decrypt. Your own tailnet is a second way in that does not go through the gateway at all: a device on it reaches every open port of the gateway host. In the Tailscale admin console:

- Write an access policy that lets your devices reach only the ports they need on the host (SSH, the hub's 8081), not `*:*`.
- Protect the Tailscale login with a passkey or a security key, and turn on Tailnet Lock so a node needs a signature from one of your devices to join.

### The gateway's container

Run the gateway as its repository ships it: on its own Docker network, without `network_mode: host`, without the Docker socket mounted and without `privileged`. A flaw in the gateway then stays inside its container instead of reaching the host.
