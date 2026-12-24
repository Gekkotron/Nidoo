---
title: Home Assistant
sidebar_position: 3.2
description: Run Nidoo beside Home Assistant. The hub reads Home Assistant's entities over its WebSocket API and sends commands back, so Z-Wave JS, Matter, Hue, Shelly, Sonos and cloud integrations show up in Nidoo. Covers the token, the Settings page, what shows, and troubleshooting.
---

If your house already runs on Home Assistant, you do not have to move it to try Nidoo. The hub can connect to Home Assistant, read its entities, and send your commands back to it. Whatever Home Assistant talks to (Z-Wave JS, Matter, Hue, Shelly, Sonos, cloud integrations) then shows up in Nidoo like any other device: on the dashboards, in flows, in the history and to the assistant.

Home Assistant stays in charge of those devices. Nidoo never talks to them directly: a light you switch on in Nidoo is switched on by a Home Assistant service call, and Nidoo shows the new state once Home Assistant reports it.

The bridge is **off by default**. While it is off, the hub makes no connection to Home Assistant.

## Make a token

The hub logs in with a **long-lived access token**:

1. In Home Assistant, open your profile (your name at the bottom left), then the **Security** tab.
2. Under **Long-lived access tokens**, choose **Create token**, name it `Nidoo`, and copy it. Home Assistant shows it only once.

The token acts as the Home Assistant user who made it. Nidoo only reads states and registries and calls services, so a non-admin user is enough, as long as it can see the entities you want.

## Turn it on

Open **Settings → Home Assistant**, switch **Enabled** on and fill in:

- **Address**: where Home Assistant answers, for example `http://homeassistant.local:8123`. `https://` works too. Put no login in the address.
- **Token**: the token you copied. It is stored in the hub's database and is write-only: once saved, the page shows only that one is set, and typing a new one replaces it. Changing the address needs the token again.
- **Include** and **Exclude** (optional): patterns on the entity id, separated by commas. `*` stands for any run of characters and `?` for one, so `light.*` is every light and `sensor.*_battery` every battery sensor. When **Include** is empty, every entity is a candidate; **Exclude** always wins.

**Test** connects with the address and token in the form, before you save, and tells you how many entities would come in. Saving restarts the hub, which then connects.

The bridge publishes its entities under the first discovery prefix (**Settings → Zigbee2MQTT**), `nidoo` by default. It cannot be `homeassistant`: Home Assistant's own MQTT integration reads that prefix, and would show every bridged entity a second time in Home Assistant. Saving is refused if it would set that up. A hub already set up that way keeps the bridge off and says why in its log; put `nidoo` first.

See the [Settings reference](../reference/configuration.md#home-assistant) for the stored fields. An assistant can read and change them with `get_settings` and `set_settings` ([MCP tools](../reference/mcp-tools.md)).

## What shows up

Entities of these kinds come in: lights, switches, `input_boolean` helpers, covers, climate, sensors, binary sensors, locks, fans, media players, scenes, buttons and vacuums. Other kinds are left out for now.

Within those, the bridge skips:

- entities that Home Assistant has **disabled** or **hidden**;
- entities that Home Assistant itself reads from MQTT. Their devices are already on your broker, so Nidoo sees them directly; bridging them too would show each one twice;
- entities the Include and Exclude patterns leave out.

Each entity keeps its Home Assistant device, so the device's name, maker, model and room carry over, and its entities sit together in Nidoo. The room is the device's: an entity you moved to another room in Home Assistant stays with its device in Nidoo. An entity with no device gets a device of its own, in the entity's room. Entity ids in Nidoo start with `ha_`, for example `ha_light_kitchen` for `light.kitchen`.

What each kind can do follows what the entity supports in Home Assistant: a cover without a position only opens, closes and stops, and one with a tilt position also tilts its slats; a light shows brightness, colour temperature or colour when it has them; a media player shows only the controls it accepts.

A robot vacuum shows its activity (cleaning, docked, paused, idle, returning or error), with start, pause, stop, return to base, locate and fan speed as far as Home Assistant offers them. The battery level shows when the vacuum entity itself reports it; recent Home Assistant versions give it as a separate battery sensor instead, which comes in like any other sensor. Room and segment cleaning are left out: each maker has its own service for them.

The list follows Home Assistant while the link is up: a new entity appears, a removed or newly disabled one goes away, and a renamed device or a moved device is updated. A new entity that Home Assistant reads from MQTT, or creates hidden or disabled, never comes in, not even for a moment.

When Home Assistant reports a state as `unknown`, a switch, binary sensor, lock or fan shows as unknown in Nidoo, and a light keeps its last state only until the hub restarts.

## When the link drops

If Home Assistant restarts or the network drops, the bridged entities show as unavailable, and the hub reconnects on its own, waiting a little longer after each failed try (up to a minute). When it is back, the states are read again.

If Home Assistant refuses the token, the hub waits 10 minutes before trying again, so it does not lock the account out. Make a new token and save it in **Settings → Home Assistant**.

Turning the bridge off removes every bridged entity from Nidoo. Flows and dashboards that used them keep their place and show the entity as missing, as with any device you unplug.

## Troubleshooting

- **Test says "bad credentials"**: the token is wrong, revoked, or belongs to a deleted user. Make a new one.
- **Test says "unreachable" or "timed out"**: the address is wrong, or the hub cannot reach Home Assistant. From the hub's host, `curl <address>/api/` should answer `401`. In Docker, `localhost` is the hub's own container, not Home Assistant: use the host's address.
- **Test says "the certificate is not trusted"**: Home Assistant answers `https://` with a certificate the hub does not trust. The hub only trusts certificates from a public authority (Let's Encrypt, Home Assistant Cloud and the like); a self-signed certificate, or one from your own authority, is refused, and there is no switch to accept it. On your own network, use the `http://` address (for example `http://192.168.1.20:8123`), or give Home Assistant a certificate from a public authority.
- **Test says "the secure connection failed"**: the address starts with `https://` but Home Assistant answers plain HTTP on that port. Use `http://`.
- **The bridge stays off and the log says the first discovery prefix is `homeassistant`**: put `nidoo` first in the discovery prefixes (see above).
- **An entity is missing**: check its kind is in the list above, that it is not disabled or hidden in Home Assistant, that it does not come from Home Assistant's MQTT integration, and that your patterns let it in.
- **An entity shows twice**: one copy comes from the broker and one from the bridge. This happens when the device publishes to the broker but Home Assistant does not read it through MQTT (an add-on such as Zigbee2MQTT talking to Home Assistant another way, for example). Exclude it from the bridge.

The token never appears in a log line, an error, an API reply or an MQTT topic.
