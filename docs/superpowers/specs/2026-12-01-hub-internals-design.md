# Hub internals on System health — design

Date: 2026-12-01. Replaces three "Hub robustness" items of `TODOS.md` (Project review
2026-11-27): the readiness check and `/metrics`, the bounded queues, and the supervised tasks.

## Intent

The hub already reports what it depends on (broker, Zigbee2MQTT, database) on
**Settings → System** and pushes after 5 minutes of outage. What fails *inside* the hub is
silent apart from one log line:

- the history writer drops states when its buffer is full,
- the flow engine falls behind the event stream and forgets values,
- flow runs fail,
- a background task (the flow engine, the alarm, the climate engine…) panics or returns, and
  the hub keeps running without it.

The user watches the System page and gets pushes on the phone. There is no Prometheus,
Grafana or uptime monitor, so the signals go where the user already looks.

## Goals

1. Three new tiles on the System page: **History drops**, **Engine lag**, **Flow failures**.
2. A core task that ends while the hub runs makes the hub exit with an error. Docker
   (`restart: unless-stopped` in `compose.yml`) restarts it. The restart list shows the stop
   as a task failure naming the task, and the restart push says which task failed.
3. One push when the history writer lost states, after the episode ends, with the count.

## Non-goals

- No `/metrics` and no `/health/ready`. `/health` is unchanged (`tools/restart.sh` polls it).
- No new bounds on queues. The code already bounds what can grow: the engine receives state
  changes through a broadcast channel of 1,024 events (`EVENT_CAPACITY`, `hub.rs`) and handles
  lag (`flows/engine.rs`, `events_lagged`); the history writer's `Pending` buffer drops the
  oldest rows; the unbounded `engine_tx` carries only control requests (reload, manual run,
  keep-run) from user actions; the push job queue carries alerts, which are rate-limited.
- No in-place restart of a failed task (option B, declined): the engine's request receiver can
  be taken only once and its in-memory state would need re-seeding.
- No new `system_*` sensors for these counters (possible later).
- No history retention: declined, see `TODOS.md`.

## Anti-goals

- A restart loop that hides a bug: a task that fails at every boot must stay visible (each
  restart is logged with the task name; Docker's restart backoff applies).
- Push noise: no push per dropped state, per lag event or per failed flow run.
- A clean stop (SIGTERM, `docker compose stop`) counted as a task failure: tasks aborted during
  shutdown end with `JoinError::Cancelled` after the stop signal and must not count.

## Approaches considered

- **A. Exit the hub on a core-task failure, let Docker restart it (chosen by the user).** A
  fresh boot rebuilds every state correctly; costs 10–20 s of downtime for the whole hub.
- B. Restart only the failed task with backoff (declined): more code, subtle state bugs.
- For visibility: tiles on the System page (chosen) vs a Prometheus `/metrics` and
  `/health/ready` nobody reads (declined) vs closing the items (declined).

## Design

### 1. Counters

- **History drops.** `History` gets a cumulative `AtomicU64 dropped` (since boot) and the time of
  the first and last drop. It counts **both** ways a state is lost: `History::send` dropping on a
  full channel (`try_send`, today counted in the self-resetting `drop_count`) and the writer's
  `Pending` overflow (`pending_drops`). The existing per-episode counters keep their role for the
  log lines.
- **Engine lag.** `Hub` gets `engine_lag_events: AtomicU64` (since boot) and the time of the last
  one, incremented in `flows/engine.rs` on `RecvError::Lagged` of the events stream (the
  `missed` count is logged as today). The `seen` stream lag (`seen_lagged`) is not counted: it
  only pauses the silent checks.
- **Flow failures today.** A counter on `Hub` (the system task reads it), incremented when a run
  ends `RunStatus::Failed` (both sites in `flows/engine.rs`); `Cancelled` and `Skipped` do not
  count. Read
  through the existing `CommandsToday` per-day pattern (`system/mod.rs`) so it resets at local
  midnight. Counted at the point a run's status becomes final, not from `FlowStore.runs`, which
  keeps only the last `runs_kept` runs per flow.

### 2. API and page

`SystemView` (`crates/nidoo-api/src/system.rs`) gains:

```rust
pub internals: InternalsView,

pub struct InternalsView {
    pub history_dropped: Option<u64>,      // None when history is off
    pub history_dropped_at: Option<u64>,   // unix secs of the last drop
    pub engine_lag_events: u64,
    pub engine_lag_at: Option<u64>,
    pub flow_failures_today: u64,
}
```

Three tiles after **Commands**, same style as the existing ones:

| Tile | Shows | Detail line |
| --- | --- | --- |
| History drops | states lost since the hub started (amber when > 0) | time of the last drop, or "none" |
| Engine lag | times the flow engine fell behind since start (amber when > 0) | time of the last one |
| Flow failures | flow runs that failed today (amber when > 0) | — |

The History drops tile is hidden when `history_dropped` is `None` (history off). Tapping **Flow failures** opens the flows
list (no new filter in this change). Texts go through `src/i18n` (en, fr).

### 3. Core tasks: fail loudly, exit, restart

**Core tasks** are the long-lived tasks started in `main.rs` `Cli::Run`: the MQTT link task, the
HTTP server, the flow engine, climate, alarm, network, weather, solar, outage watch, system,
supervisor, the push retry worker, the ACL tail tasks, and the history writer and rollup (spawned
inside `History::start`, which must hand their handles back). One-shot tasks (group migration,
shutter mark, history restore, location lookup, the voice service that may end when speech input
is off) are not core.

`main.rs` collects the core handles with their names (`"flow engine"`, `"alarm"`…) and waits on
`stop.wait()` **or** the first core handle to finish:

- **Stop first:** today's shutdown path, unchanged.
- **A core task finished first** (panic → `JoinError::is_panic`, with its message; or a normal
  return): log at `error` with the task name and reason, write the failure into the heartbeat
  file, abort the other tasks as the shutdown path does, and return a non-zero exit code.

A task whose `start_*` returned `None` (feature off: climate, network, weather, solar, outage
watch, system, supervisor) was never started and is not watched. Every started core task is
meant to run until shutdown. The builder audits each one's return paths: a return reachable
only at shutdown (a `Closed` channel) is fine; a return on an external failure (an API error, a
missing file) is a latent bug today (the feature silently stops) and becomes a restart loop with
this change, so it is fixed to retry instead, or, if returning is truly by design, the task is
left out of the core set with a comment saying why.

**Heartbeat.** `Heartbeat` (`system/heartbeat.rs`) gains `failed_task: Option<FailedTask { task:
String, reason: String, at: u64 }>`, written once, synchronously, before the exit, under the
`STOPPED` lock. If the clean-stop marker is already there (a SIGTERM won the race), the stop
stays clean and nothing is written. `classify` returns `StopKind::TaskFailed` when
`failed_task` is set; downtime counts from `at`. The reason is the panic message, or "returned"
for a normal return, cut to 200 characters.

**Restart log.** `StopKind` gains `TaskFailed`; `RestartView` gains `task: Option<String>`.
Migration `0009` replaces the `hub_restart.stop` check with one that also allows
`'task_failed'` (existing rows all satisfy it) and adds a nullable `task text` column. As today,
the restart log lives in the database, so a hub without history keeps none. The restart list
shows "Task failed: flow engine". The uptime percentage treats it like an unexpected stop.

**Push.** `restart_alert(boot, down_secs, task: Option<&str>)` (`system/task.rs`) sends, for a
task failure: title "Hub restarted", body "The flow engine failed and the hub restarted (down 1
min).", loc key `hub.restarted_task_failed` with `task` and `minutes` arguments. It is sent where
the unexpected-stop push is sent today (`stop == Unexpected || stop == TaskFailed`), under the
same `notify` toggle. The Android app needs the new loc key (or falls back to the body).

### 4. History drops push

The **system task** (`system/task.rs`, which already owns the `notify` setting and the outage
pushes and ticks every minute) sends it; the history writer stays free of push code. On each
tick it reads `History::dropped`. A rise opens an episode; the first tick with no rise closes it
and pushes once: "History lost 1,240 states between 14:02 and 14:09" (`severity: warning`,
channel `system`, loc key `history.states_dropped` with `count`, `from`, `to`). `from` and `to`
are the first and last drop times of the episode, formatted `HH:MM` in the house timezone
(`hub.zone()`), with the date added when the episode spans midnight. Sent only with `notify` on.
An episode still open at shutdown sends nothing.

### 5. Docs and backlog

- `docs/users/system-health.md`: the three tiles, the task-failure stop kind, the two pushes.
- `docs/reference/http-api.md`: the `internals` object and the new stop kind.
- `TODOS.md`: close the readiness, bounded-queues and supervised-tasks items with a pointer to
  this design.

## Tests

- Unit: `classify` with `failed_task`; `stop_str`/`stop_from` round-trip for `task_failed`;
  `restart_alert` texts for a task failure; the drops push text; the per-day flow-failure count.
- Hub: the main wait returns the failed task's name when a core task panics, and nothing when the
  stop fires first (a small `wait_core(stop, handles)` function makes this testable without
  `main`).
- Integration (`--test integration`): engine lag increments the counter; a failed run
  increments `flow_failures_today`; `SystemView` carries `internals`.
- Web: the three tiles render, amber above zero, History drops hidden when history is off.

## Left to the builder

- Where exactly the run status becomes final for the failure counter.
- The tile icons, and the amber style if no existing token fits.
- The exact `History::start` signature change to return the writer and rollup handles.
