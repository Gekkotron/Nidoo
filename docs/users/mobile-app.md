---
title: Mobile app
sidebar_position: 23
description: Set up the Nidoo Android app by scanning a QR code from the hub, and add remote access through the encryption gateway.
---

The hub draws a QR code that sets up the Nidoo Android app in one scan. The app reads the hub address and the broker login from it, so you type nothing on the phone.

## Where the code is

- At the end of the setup wizard, in the **Connect your phone** block of the Done step.
- Later, in **Settings → Mobile app**.

The code is blurred. Press **Show code** to reveal it and **Hide** to blur it again.

## Scan it

Install the Nidoo app, open it, tap **Scan setup code** and point the camera at the screen. The app fills in the hub and the broker for you.

By default the code carries the broker's address on your home network, such as `192.0.2.10`, so the phone works at home only. The list row in Settings reads **Home network only**.

## Remote access

To use the app away from home, the code must also carry the address of your encryption gateway, [Nidoo-gateway](https://github.com/Gekkotron/Nidoo-gateway). Its README covers installing it, exposing it over https and finding its key. In **Remote access**, fill in:

- **Gateway address**: the gateway's https address, for example `https://house.example.ts.net`. It must start with `https://`.
- **Gateway key**: the gateway's 64-character hexadecimal key.

Press **Save**. The hub does not restart. Once both fields are set, the code is redrawn with the gateway and the row reads **At home and away**. Scan the new code with the phone. The fields are also described in the [Settings reference](../reference/configuration.md#mobile).

Give the app a key of its own, limited to the hub, the broker and Frigate, not the full-access key the gateway writes on first start. [Security](security.md#remote-access) shows how.

## The app's own broker login

With the broker that comes with Nidoo, the code carries a login of its own, `nidoo-app`, not the hub's. The broker's ACL lets that login do everything the app needs, but not send alerts to every phone, change the alarm settings, the flow labels or the flows, or read the broker's own log. Anyone who reads the code therefore cannot forge an alert, quietly change how the alarm behaves or add a flow that sends commands. The app edits flows through the hub's API. An install from before this deny gets it at its next `init-bundled` (the `init` service of `docker compose up`), then needs a broker reload (`docker compose kill -s HUP mosquitto`; `tools/update.sh` does it for you). See [Security](security.md#the-broker).

A phone paired before the upgrade that added this login keeps the hub's login until you scan the code again. With your own broker the code carries the hub's login, as before.

## Keep the code private

The code holds your passwords: the broker login, the gateway key and, when cameras are set up, the Frigate login. Show it only to people you trust, never share a screenshot of it, and blur it again when you are done. The hub never writes it to its logs.
