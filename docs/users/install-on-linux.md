---
title: Install on Linux (Docker)
sidebar_position: 2
description: Install Nidoo on a Linux host from a git clone with one Docker Compose command that pulls the prebuilt images, then set it up in the browser, upgrade and run it.
---

Every release of Nidoo is published as prebuilt images for amd64 and arm64 (`ghcr.io/gekkotron/nidoo` and `ghcr.io/gekkotron/nidoo-sound`). On the Linux box that will run it, `git clone` the repo, which holds `compose.yml` and the update script, and let Docker Compose pull the hub and start a broker and a database next to it. Nothing is compiled on your machine. You finish the setup in the browser.

## Prerequisites on the host

- Docker Engine (24+) with the Compose plugin (2.24+).
- `git`.
- Zigbee2MQTT (or any other producer publishing Home Assistant MQTT discovery), on this host or on another machine that can reach it.
- Optional: Frigate for camera alerts.

You do not need to install a broker or a database: the stack carries both. If you already run your own, see [Bring your own broker and database](#bring-your-own-broker-and-database).

## Install

```bash
git clone https://github.com/Gekkotron/Nidoo.git
cd Nidoo
docker compose up -d
docker compose logs hub
```

The log ends with one line per network address of the host:

```text
Open http://192.168.1.20:8081 to set up your home
```

Open that address from any device on the LAN. The [setup wizard](getting-started.md) walks you through the rest. Once setup is done the same line reads `… to open your home`.

## What runs

`docker compose up` starts four services, all on the host network:

| Service | What it is |
| --- | --- |
| `init` | A one-shot job. The first time, it generates the broker's logins (one each for the hub, the phone app, Zigbee2MQTT, nidoo-sound and Frigate), the broker's ACL and a password for the database, then exits. On an older install it adds the logins it lacks and their ACL sections (see [Security](security.md#moving-the-clients-off-the-hubs-login)). |
| `mosquitto` | The MQTT broker (container `nidoo-mosquitto`), on port 1883. |
| `timescaledb` | The history and settings database (container `nidoo-timescaledb`), on port 5432. |
| `hub` | Nidoo itself (container `nidoo-hub`), on port 8081. |

Everything the stack writes lives in `./data/` next to `compose.yml`:

| Path | Holds |
| --- | --- |
| `data/hub.json` | The hub's own settings: broker, database, address, language, location. |
| `data/bundled.json` | The generated broker and database passwords, readable only by its owner (mode 0600). The wizard pre-fills them from here, and each client's broker login is under `logins`. |
| `data/broker-clients.json` | The clients the hub saw connect to the bundled broker, with the login each used; it feeds the Broker logins panel. |
| `data/mosquitto/` | The broker's config (with `config/acl`, its ACL; see [Security](security.md#the-broker)), retained messages and log. |
| `data/timescaledb/` | The database files. |
| `data/system-heartbeat.json` | The hub's heartbeat, refreshed every minute, and the note of a clean stop. It tells the next start whether the last stop was clean; see [System health](system-health.md#clean-and-unexpected-stops). |

For your settings, flows and history, use the hub's own [backup](backup.md), which also restores on a new machine from the setup wizard. Also keep a copy of `./data/`, and keep `data/bundled.json`: without it `tools/update.sh` updates only the hub, so you would have to use `tools/update.sh --all`. If it is lost, the database password is still in `data/bundled/db-password` and in the database URL of `data/hub.json`, but `init` refuses to write a new password for a database that already exists.

## Point Zigbee2MQTT at the bundled broker

The bundled broker listens on port 1883 on every interface and does not accept anonymous clients. Zigbee2MQTT has a login of its own, `nidoo-z2m`, limited to its own topics. In Zigbee2MQTT's `configuration.yaml`:

```yaml
mqtt:
  server: mqtt://192.168.1.20:1883
  user: nidoo-z2m
  password: <from data/bundled.json>   # sudo jq -r '.logins["nidoo-z2m"]' data/bundled.json
```

Then set the discovery prefix as described in [Zigbee2MQTT](zigbee2mqtt.md). Frigate's `mqtt` section takes `nidoo-frigate` the same way (`.logins["nidoo-frigate"]`). A Zigbee2MQTT or Frigate set up before these logins existed keeps working on the hub's login until you switch it; see [Security](security.md#moving-the-clients-off-the-hubs-login).

A device of your own needs its own login and a section in the ACL (`data/mosquitto/config/acl`), or the broker refuses all its topics:

```bash
docker exec -it nidoo-mosquitto mosquitto_passwd /mosquitto/config/passwd water-heater
# add to data/mosquitto/config/acl:
#   user water-heater
#   topic readwrite water-heater/#
#   topic write nidoo/+/+/config
docker compose kill -s HUP mosquitto
```

## Bring your own broker and database

If this host already runs a Mosquitto on port 1883 or a Postgres on port 5432, a plain `docker compose up` fails for the bundled services: with host networking they cannot bind the same port, and a database with no generated password keeps restarting. The hub does not depend on them, so start it alone:

```bash
docker compose up -d hub
```

The wizard asks for your broker and database addresses instead of pre-filling the bundled ones. The first start of such a host is always `docker compose up -d hub`, never the Install command above. If a plain `docker compose up` already ran, clear the failed services (the restart-looping `nidoo-mosquitto` and `nidoo-timescaledb` containers):

```bash
docker compose rm -sf mosquitto timescaledb init
```

Then, unless Settings → Broker and Database point at the bundled services, remove what `init` generated, or the next `tools/update.sh` would tie this host to the full stack:

```bash
sudo rm -rf data/bundled.json data/bundled data/mosquitto data/timescaledb
```

### If Docker says a container name is already in use

If your own database or broker container is already named `nidoo-timescaledb` or `nidoo-mosquitto`, a plain `docker compose up` stops with:

```text
Error response from daemon: Conflict. The container name "/nidoo-timescaledb" is already in use by container "<id>". You have to remove (or rename) that container to be able to reuse that name.
```

That container is your own database (or broker), not a leftover from the stack. **Do not remove or rename it** as Docker suggests. The bundled service would then start on an empty `data/timescaledb/`, and your history would be left in a volume nothing uses any more, where a `docker volume prune` deletes it for good. Start the hub alone instead:

```bash
docker compose rm -sf mosquitto timescaledb init   # clears only this stack's containers; yours belong to another project and are untouched
docker compose up -d hub
docker compose ps                                  # nidoo-hub is up
docker ps                                          # your own database and broker are still up
```

Then check for `data/bundled.json` and remove what `init` generated, as above. From then on upgrade with `tools/update.sh`, which picks the hub only. Letting the stack take over that container's name is the job of the move guide below: it backs up the data and renames the old container first.

Want one stack in the end? [Move an existing broker and database into the stack](move-into-the-stack.md).

## Upgrade

```bash
cd Nidoo   # or the folder you cloned it into
tools/update.sh
```

The first time you upgrade past the change that introduced this stack, run `git pull --rebase` yourself, then `tools/update.sh`: the copy of the script on your host predates it. The old script would otherwise start the new `compose.yml` without moving your files.

The script runs `git pull --rebase`, then re-runs itself from the pulled version, then pulls the new images and restarts. It decides what to update:

- the whole stack (`docker compose pull`, then `docker compose up -d`) when `data/bundled.json` or a `compose.override.yml` exists, or on a fresh install;
- the hub only (`docker compose pull hub`, then `docker compose up -d hub`) when you have `data/hub.json` but no bundled stack, which means you run your own broker and database.

Either way it then updates [nidoo-sound](sound.md) if you have started it once: restarted if it is running, image only if it is stopped.

If the pull fails (no internet, or the registry is down), the script builds the images from your checkout instead, as `tools/update.sh --build` always does. Building compiles the whole workspace: allow several minutes on a mini PC, far longer on a Raspberry Pi.

A release's images are published a few dozen minutes after it lands on GitHub. If you update in between, the script warns that the newest image is older than your checkout: run it again later, or use `--build`.

Settings → About tells you when a new release is out; see [Web UI](web-ui.md#about).

Force one with `tools/update.sh --all` or `tools/update.sh --hub-only`. If you run your own broker and database but have not finished the first start yet, there is no `hub.json` to go by, so the script would pick the full stack: use `tools/update.sh --hub-only`. It ends by printing the last lines of the hub's log.


If you run your own broker and database, keep using `docker compose pull hub && docker compose up -d hub` (or `tools/update.sh`, which picks it). A plain `docker compose up` would start a second broker and database next to yours.

### Pin a release or build from source

`compose.yml` follows `latest`. To stay on one release, add it to `.env` next to `compose.yml`, without the `v`:

```bash
NIDOO_VERSION=0.1.30
```

Then `tools/update.sh` (or `docker compose pull && docker compose up -d`) moves only when you change that line. The hub ignores the variable even though it also reads `.env`.

To run your own changes, build the images from your checkout: `docker compose up -d --build`, or `tools/update.sh --build`. The images built this way take the same names, so the next pull replaces them.

Images built before prebuilt images existed are named `nidoo:local` and `nidoo-sound:local`. Nothing uses them any more: `docker image rm nidoo:local nidoo-sound:local` frees their space.

## System health figures

The hub reads the machine's figures from the host. Inside the container these are the host's own totals, so the CPU, memory and disk tiles show the server, not the container. A host that exposes no temperature sensor, such as many virtual machines, has no Temperature tile; that is expected.

The Retained tile counts the messages the broker keeps. The hub gets that count from the broker's `$SYS` topics, so the login the hub uses for the broker must be allowed to read `$SYS/#` (in the broker's access rules). Without it the tile reads unknown and nothing else changes. See [System health](system-health.md).

## Logs and status

```bash
docker compose logs -f hub          # follow the hub's logs
docker compose ps                   # container status
docker compose restart hub          # restart in place
docker compose down                 # stop and remove the containers
```

`docker compose down` keeps `./data/`, so your settings and history survive.

## Networking

The compose file uses `network_mode: host`. The hub reaches the broker, the database and Frigate on the host via `localhost`, and the host's firewall decides who can reach the ports. Allow `8081` inbound on your LAN interface before pointing the Android app at the hub, and `1883` if Zigbee2MQTT runs on another machine.

## Push notifications (optional)

The hub sends Firebase Cloud Messaging alerts with a service-account key (see [Push notifications](push-notifications.md)). Upload the key in the wizard's Services step, or later under Settings. It is stored in the hub's database, so there is nothing to copy onto the host.

## Overrides without editing tracked files

Any setting can also come from a `NIDOO_*` environment variable (`__` between levels, for example `NIDOO_MQTT__PASSWORD`). Put them in a `.env` file next to `compose.yml`: compose hands it to the hub when it exists, and git ignores it.
