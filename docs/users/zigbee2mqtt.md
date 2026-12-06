---
title: Zigbee2MQTT
sidebar_position: 3
description: Point Zigbee2MQTT's Home Assistant discovery at the hub and publish the devices it does not cover.
---

The hub discovers entities under the `nidoo` prefix. In Zigbee2MQTT's `configuration.yaml`:

```yaml
homeassistant:
  enabled: true
  discovery_topic: nidoo
```

Restart Zigbee2MQTT, then set the Nidoo app's discovery prefix to `nidoo` as well.

With the broker that comes with Nidoo, Zigbee2MQTT logs in as `nidoo-z2m`, which may write only `zigbee2mqtt/#` and its own discovery; see [Install on Linux](install-on-linux.md#point-zigbee2mqtt-at-the-bundled-broker) for its `mqtt` section.

Nidoo's backups keep Zigbee2MQTT's network data (key and paired devices) when the **Include Zigbee2MQTT data** switch is on. To put that data back after a restore, see [Putting Zigbee2MQTT back](backup.md#putting-zigbee2mqtt-back).

Devices that Zigbee2MQTT does not cover reach the hub through a bridge publishing the same discovery: see [Adding a device](../contributors/adding-a-device.md). An MQTT device with no discovery of its own, such as the [WaterHeaterController](water-heater-controller.md), only needs its discovery published once by hand.
