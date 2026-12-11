---
title: Zigbee2MQTT
sidebar_position: 3
description: Point Zigbee2MQTT's Home Assistant discovery at the hub and publish the devices it does not cover.
---

The hub reads Home Assistant discovery under two prefixes by default: `nidoo` and `homeassistant`. Zigbee2MQTT publishes under `homeassistant` out of the box, so with discovery on, its devices show up without more setup:

```yaml
homeassistant:
  enabled: true
```

The setup's **Devices** step and **Settings → Zigbee2MQTT** show the prefixes the hub reads and the topic Zigbee2MQTT reports in `bridge/info`. When that topic is not in the list, they say so and offer to add it. A save restarts the hub.

To keep Nidoo's discovery apart from a Home Assistant install on the same broker, point Zigbee2MQTT at `nidoo` and restart it:

```yaml
homeassistant:
  enabled: true
  discovery_topic: nidoo
```

With the broker that comes with Nidoo, Zigbee2MQTT logs in as `nidoo-z2m`, which may write only `zigbee2mqtt/#` and discovery under `nidoo`, so it needs `discovery_topic: nidoo`; see [Install on Linux](install-on-linux.md#point-zigbee2mqtt-at-the-bundled-broker) for its `mqtt` section.

Nidoo's backups keep Zigbee2MQTT's network data (key and paired devices) when the **Include Zigbee2MQTT data** switch is on. To put that data back after a restore, see [Putting Zigbee2MQTT back](backup.md#putting-zigbee2mqtt-back).

Devices that Zigbee2MQTT does not cover reach the hub through a bridge publishing the same discovery: see [Adding a device](../contributors/adding-a-device.md). An MQTT device with no discovery of its own, such as the [WaterHeaterController](water-heater-controller.md), only needs its discovery published once by hand.
