# Alarm: ask the phones where they are during the entry delay

## Why

A household member comes home, but their phone's geofence never fires: the tracker still reads
`not_home`, the alarm is armed, and the delayed front door starts the entry delay. Today the siren
goes off 30 s later unless someone disarms by hand. The Android app already reacts to a silent FCM
data message `{"v": "1", "cmd": "presence_refresh"}` (Nidoo-app `5664db3c`): it takes a fresh
high-accuracy fix and republishes its `device_tracker` state. Nothing on the hub sends it.

## Goals / non-goals

- Goal: on entering the entry delay, send `presence_refresh` to the phones once, so a phone that is
  in fact home flips its tracker away → home and the existing presence rule disarms in time.
- Goal: a reusable way for the hub to send silent commands to the phones; only this one is built.
- Non-goal: a new disarm path. The refresh only makes the phones report again; the only rule that
  can disarm is the existing one (a configured tracker going from a definite away to home, with
  **Disarm when someone comes home** on). An intruder walking in while everyone is away still
  triggers.
- Non-goal: targeting the phones that read away. Tokens are not linked to trackers, so every
  registered phone gets it (a house has a handful). iOS has no push.

## Design

**Machine (`nidoo-alarm`, pure).** A new `Effect::PresenceRefresh { within_s }`, emitted by the
step that enters `Pending` (an armed delayed opening), with `within_s` = the entry delay. It is
emitted only when a refresh could change the outcome:

- `presence.disarm` is on (otherwise a homecoming does not disarm), and
- at least one configured tracker's last definite state is away (`Runtime::was_away` not empty;
  only those trackers can "come home"), and
- `entry_delay_s > 0` (a zero delay triggers before any phone can answer).

So a house armed for the night with every phone home does not wake the phones. `Pending` is entered
once per entry delay: later delayed openings and motion are ignored while it runs, so one send per
entry delay falls out of the machine. A restart during the entry delay does not send it again.

**Push (`nidoo-push`).** `SilentCommand` names the silent commands (`PresenceRefresh` →
`presence_refresh`) and builds the data map `{"v": "1", "cmd": …}`. `PushService::send_silent(cmd, ttl)` sends it at
**high** priority with FCM `ttl` = the given seconds, to every registered token, on its own task
(not behind the alert FIFO: it has a deadline, and its order against alerts does not matter). It
never touches the history and is never retried (a retry would land after the entry delay). Dead
tokens are cleared like for an alert. Without an FCM transport, before the token map is synced, or
with no token, it sends nothing and says why.

**Hub.** `run_alarm_effects` maps `Effect::PresenceRefresh { within_s }` to
`push.send_silent(SilentCommand::PresenceRefresh, within_s)`.

## Timing

Push delivery, waking the app (expedited WorkManager), an indoor GPS fix and the MQTT publish must
fit inside the entry delay (30 s by default). The docs suggest a longer entry delay if the refresh
often arrives late. An imprecise fix that the app cannot place makes it report nothing, so the
siren still goes off.

## Tests

- `nidoo-alarm`: the effect on entering `Pending` with a tracker away; not on a later delayed
  opening while pending; not when presence disarm is off, when no tracker reads away, or with a
  zero entry delay; a refresh answer (tracker home) then disarms with `Source::Presence`.
- `nidoo-push`: the payload is exactly `{"v":"1","cmd":"presence_refresh"}`, high priority, the
  given TTL, sent to every token; no history entry; a transient failure is not retried; an invalid
  token is cleared; nothing is sent unsynced or without a transport.
