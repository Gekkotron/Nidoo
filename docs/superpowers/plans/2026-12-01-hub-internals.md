# Hub Internals Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Show the hub's internal faults (history drops, engine lag, flow failures) on the System page, push after a history-drop episode, and make the hub exit (so Docker restarts it) when a core task ends, recording which task failed.

**Architecture:** Counters live on `Hub` and `History` (atomics or a small mutex). The system task, which already ticks every minute and owns the `notify` setting, reads them, adds them to `SystemView` and sends the drops push. `main.rs` waits on the stop signal or the first core task to end; a task failure is written to the heartbeat file and classified at the next boot as a new `StopKind::TaskFailed`.

**Tech Stack:** Rust, tokio, axum, sqlx (TimescaleDB), Leptos (web UI).

**Spec:** `docs/superpowers/specs/2026-12-01-hub-internals-design.md`

## Global Constraints

- Every user-facing web string goes through `crates/nidoo-web/src/i18n` (en and fr); run `cargo test -p nidoo-web` (not only `--lib`) for the bare-text check.
- Never name the media player brand anywhere (`brand-check.sh`).
- Hub integration tests are modules of `crates/nidoo/tests/integration.rs`: run `cargo test -p nidoo --test integration <module>`. Tests that need Postgres skip locally (no DB on the Mac); write them anyway, CI runs them.
- `mkdir -p crates/nidoo-web/dist` before a workspace test run in a fresh checkout.
- Commits as Gekkotron: `git -c user.name=Gekkotron -c user.email=60887050+Gekkotron@users.noreply.github.com commit …`, ending with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- No `/metrics`, no `/health/ready`; `/health` unchanged.
- A clean stop (SIGTERM) is never counted as a task failure.

## Review Focus

1. **SIGTERM during boot or shutdown:** tasks aborted after the stop signal end `Cancelled`; the hub must exit 0 and the next boot must read `Clean`. → test `wait_core_returns_none_when_stop_fires_first` (Task 5) and `task_failure_after_clean_stop_is_ignored` (Task 4).
2. **An optional feature that is off** (`start_*` returned `None`) must never be watched or trigger an exit. → Task 5 builds the core list from `Option`s only; test `wait_core_ignores_an_empty_list` (Task 5).
3. **Old heartbeat files** (written before this change, no `failed_task` key) must still parse. → test `old_heartbeat_without_failed_task_parses` (Task 4).
4. **A drop episode spanning local midnight** shows dates, and a drop episode still open at shutdown sends nothing. → test `drops_alert_adds_dates_across_midnight` (Task 3).
5. **History off:** `internals.history_dropped` is `None` and the tile is hidden; no drops push is ever sent. → test `system_view_without_history_has_no_drop_count` (Task 2).

---

### Task 1: Counters

**Files:**
- Modify: `crates/nidoo/src/history/mod.rs` (drop log on `History`, `offer`)
- Modify: `crates/nidoo/src/history/writer.rs` (count `Pending` overflow)
- Modify: `crates/nidoo/src/hub.rs` (fields on `Hub`), `crates/nidoo/src/system/mod.rs` (accessors beside `commands_sent`)
- Modify: `crates/nidoo/src/flows/engine.rs:899` (`events_lagged`), `crates/nidoo/src/flows/hub.rs:377` (`end_run`)
- Create: `crates/nidoo/src/system/drops.rs` (episode logic), register in `system/mod.rs`

**Interfaces:**
- Produces:
  - `pub struct DropBatch { pub count: u64, pub first_at: u64, pub last_at: u64 }` (`history/mod.rs`, `Clone, Copy, Debug, PartialEq, Eq`; times in unix secs)
  - `History::note_drop(&self, now: u64)`: adds 1 to the cumulative total and to the pending batch (sets `first_at` if the batch is empty, always `last_at`).
  - `History::dropped_total(&self) -> u64`, `History::last_drop_at(&self) -> Option<u64>`
  - `History::take_drops(&self) -> Option<DropBatch>`: returns and clears the pending batch.
  - `Hub::note_engine_lag(&self, now: u64)`, `Hub::engine_lag(&self) -> (u64, Option<u64>)` (count since boot, last time)
  - `Hub::flow_failures_total(&self) -> u64` (cumulative since boot)
  - `pub struct DropWatch` (`system/drops.rs`, `Default`) with `pub fn tick(&mut self, batch: Option<DropBatch>) -> Option<DropBatch>`

- [ ] **Step 1: Write the failing tests**

In `system/drops.rs`:

```rust
#[test]
fn an_episode_closes_on_the_first_quiet_tick() {
    let mut w = DropWatch::default();
    assert_eq!(w.tick(Some(DropBatch { count: 3, first_at: 100, last_at: 110 })), None);
    assert_eq!(w.tick(Some(DropBatch { count: 2, first_at: 150, last_at: 170 })), None);
    assert_eq!(w.tick(None), Some(DropBatch { count: 5, first_at: 100, last_at: 170 }));
    assert_eq!(w.tick(None), None);
}
```

In `history/mod.rs` tests (use `History::detached(1, zone)`):

```rust
#[test]
fn channel_drops_are_counted_and_taken() {
    let (h, _rx) = History::detached(1, chrono_tz::Europe::Paris);
    h.offer(incoming("a")); // fills the channel
    h.offer(incoming("b")); // dropped
    h.offer(incoming("c")); // dropped
    assert_eq!(h.dropped_total(), 2);
    let batch = h.take_drops().unwrap();
    assert_eq!(batch.count, 2);
    assert!(h.take_drops().is_none());
    assert_eq!(h.dropped_total(), 2);
}
```

(`incoming` is a small helper building an `Incoming`; reuse one from existing history tests if present.)

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test -p nidoo --lib drops channel_drops`
Expected: compile errors (`DropWatch`, `dropped_total` missing).

- [ ] **Step 3: Implement**

- `History`: a `Mutex<DropLog { total: u64, last_at: Option<u64>, pending: Option<DropBatch> }>` built in all four constructors. `offer`'s `Err` arm calls `self.note_drop(clock::now())` (keep the existing `drop_count` log logic). `writer::run` calls `history.note_drop(crate::clock::now())` where it does `pending_drops += 1`.
- `DropWatch { open: Option<DropBatch> }`: `Some(b)` merges into `open` (sum counts, min `first_at`, max `last_at`) and returns `None`; `None` returns `open.take()`.
- `Hub`: `engine_lag_events: AtomicU64`, `engine_lag_at: AtomicU64` (0 = never), `flow_failures: AtomicU64`, initialised in `Hub::new`. `events_lagged` calls `self.hub.note_engine_lag(clock::now())`. `end_run` does `flow_failures.fetch_add(1)` when `status == RunStatus::Failed` (it is the single end point for both failure sites).

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p nidoo --lib drops channel_drops`
Expected: PASS.

- [ ] **Step 5: Add a flow-failure count test and run it**

In `crates/nidoo/tests/flows.rs`, `failed_run_counts_a_flow_failure`: a flow whose one node fails (reuse a failing-node fixture from that file), run it manually, wait for the run to end, assert `hub.flow_failures_total() == 1`; a successful run leaves it unchanged.
Run: `cargo test -p nidoo --test integration flows::failed_run_counts_a_flow_failure`
Expected: PASS.

- [ ] **Step 6: Commit** — `feat(system): count history drops, engine lag and flow failures`

---

### Task 2: `InternalsView` and the three tiles

**Files:**
- Modify: `crates/nidoo-api/src/system.rs` (`SystemView`, new `InternalsView`)
- Modify: `crates/nidoo/src/system/task.rs` (`SystemState`, `system_view`)
- Modify: `crates/nidoo-web/src/screens/system_settings.rs` (`tiles`), `crates/nidoo-web/src/i18n/` (SystemText entries, en + fr)
- Modify: `docs/reference/http-api.md` (the `internals` object)
- Test: `crates/nidoo/tests/system.rs`, `crates/nidoo-web/src/screens/system_settings.rs` tests

**Interfaces:**
- Consumes: Task 1 accessors.
- Produces:

```rust
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct InternalsView {
    /// States the history lost since the hub started; `None` when history is off.
    pub history_dropped: Option<u64>,
    pub history_dropped_at: Option<u64>,
    pub engine_lag_events: u64,
    pub engine_lag_at: Option<u64>,
    pub flow_failures_today: u64,
}
// SystemView gains: #[serde(default)] pub internals: InternalsView,
```

- [ ] **Step 1: Write the failing tests**

`crates/nidoo/tests/system.rs`:
- `system_view_without_history_has_no_drop_count`: a hub with no history → `view.internals.history_dropped == None`.
- `system_view_counts_flow_failures_today`: bump failures through a failed run (or a test hook), `view.internals.flow_failures_today == 1`; after a `tick_with` on the next local day (existing tests drive days this way for `commands_today`), it reads 0.

Web unit test in `system_settings.rs`: `internals_tiles_hide_history_drops_without_history` — the helper that lists the internals tiles (make one, e.g. `fn internals_tiles(view) -> Vec<(SystemText, String, bool /* amber */)>`) returns no History drops entry when `history_dropped` is `None`, and marks Flow failures amber when > 0.

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test -p nidoo --test integration system::system_view` and `cargo test -p nidoo-web --lib internals_tiles`
Expected: compile errors.

- [ ] **Step 3: Implement**

- `SystemState` gains `flow_failures: CommandsToday`; `system_view` fills `flow_failures_today: state.flow_failures.count(self.flow_failures_total(), today)` exactly as `commands_today` does.
- Tiles after **Commands**: History drops (value = count, detail = time of last drop or "none"), Engine lag (count, detail = last time), Flow failures (count today; tapping goes to the flows list route). Amber when > 0 (reuse the warning style the Service tile uses when down, or the closest existing token).
- i18n keys (en / fr): "History drops" / "Pertes d'historique", "Engine lag" / "Retards du moteur", "Flow failures" / "Échecs de flows", "none" / "aucune", "since start" / "depuis le démarrage".

- [ ] **Step 4: Run the tests to verify they pass**, plus `cargo test -p nidoo-web` (bare-text check).
- [ ] **Step 5: Commit** — `feat(system): show history drops, engine lag and flow failures`

---

### Task 3: The history drops push

**Files:**
- Modify: `crates/nidoo/src/system/task.rs` (`SystemState` gets `drops: DropWatch`; tick; `drops_alert`)

**Interfaces:**
- Consumes: `History::take_drops`, `DropWatch::tick`, `DropBatch`.
- Produces: `fn drops_alert(ep: &DropBatch, zone: Tz) -> serde_json::Value`

- [ ] **Step 1: Write the failing tests** (unit, `system/task.rs` tests)

```rust
#[test]
fn drops_alert_texts() {
    // 2026-12-01 14:02:00 and 14:09:00 Europe/Paris
    let ep = DropBatch { count: 1240, first_at: 1_796_130_120, last_at: 1_796_130_540 };
    let a = drops_alert(&ep, chrono_tz::Europe::Paris);
    assert_eq!(a["title"], "History lost states");
    assert_eq!(a["body"], "History lost 1240 states between 14:02 and 14:09.");
    assert_eq!(a["severity"], "warning");
    assert_eq!(a["channel"], "system");
    assert_eq!(a["loc"]["key"], "history.states_dropped");
    assert_eq!(a["loc"]["args"]["count"], "1240");
    assert_eq!(a["id"], "history-drops-1796130540");
}

#[test]
fn drops_alert_adds_dates_across_midnight() {
    // 2026-12-01 23:58 → 2026-12-02 00:03 Europe/Paris
    let ep = DropBatch { count: 7, first_at: 1_796_165_880, last_at: 1_796_166_180 };
    let a = drops_alert(&ep, chrono_tz::Europe::Paris);
    assert_eq!(a["body"], "History lost 7 states between 2026-12-01 23:58 and 2026-12-02 00:03.");
}
```

(Epochs checked: 14:02 and 14:09 on 2026-12-01, 23:58 on 2026-12-01 and 00:03 on 2026-12-02, Europe/Paris.)

- [ ] **Step 2: Run to verify they fail** — `cargo test -p nidoo --lib drops_alert` → compile error.
- [ ] **Step 3: Implement** — in `tick_with`, take `self.history().map(|h| h.take_drops())`, feed `state.drops.tick(..)`, and push `drops_alert(..)` through the same alert list as the outage pushes when `readings.notify` is on (a closed episode with notify off is dropped silently). `ttl` as the restart push. Same JSON shape as `restart_alert` (`v`, `id`, `channel`, `severity`, `title`, `body`, `silent: false`, `ttl`, `loc { key, args: {count, from, to} }`, all args strings).
- [ ] **Step 4: Run to verify they pass** — same command → PASS.
- [ ] **Step 5: Commit** — `feat(system): push once after the history lost states`

---

### Task 4: Task-failure stop kind (heartbeat, restart log, push, page)

**Files:**
- Modify: `crates/nidoo/src/system/heartbeat.rs`
- Modify: `crates/nidoo-api/src/system.rs` (`StopKind::TaskFailed`, `RestartView.task`)
- Create: `crates/nidoo/migrations/0009_restart_task.sql`
- Modify: `crates/nidoo/src/system/restarts.rs` (`stop_str`, `stop_from`, insert/select `task`)
- Modify: `crates/nidoo/src/system/task.rs` (`system_boot`, `restart_alert`)
- Modify: `crates/nidoo-web/src/screens/system_settings.rs:366` (`RestartRow`), i18n
- Modify: every `RestartView { .. }` literal (9 today) to add `task: None`

**Interfaces:**
- Produces:

```rust
// heartbeat.rs
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedTask { pub task: String, pub reason: String, pub at: u64 }
// Heartbeat gains: #[serde(default, skip_serializing_if = "Option::is_none")] pub failed_task: Option<FailedTask>,
pub fn write_task_failure(dir: &Path, now: u64, task: &str, reason: &str) -> io::Result<()>;
pub fn classify(prev: &Previous, boot: u64) -> (StopKind, Option<u64>, Option<String>); // third = failed task name

// nidoo-api
pub enum StopKind { First, Clean, Unexpected, TaskFailed }
// RestartView gains: #[serde(default, skip_serializing_if = "Option::is_none")] pub task: Option<String>,

// system/task.rs
fn restart_alert(boot: u64, down_secs: Option<u64>, task: Option<&str>) -> Value;
```

- [ ] **Step 1: Write the failing tests** (`heartbeat.rs`, `restarts.rs`, `task.rs` unit tests)

- `task_failure_is_classified_with_its_task`: `write_heartbeat(dir, 100)`, `write_task_failure(dir, 130, "flow engine", "boom")`, then `classify(&read(dir), 160) == (StopKind::TaskFailed, Some(30), Some("flow engine".into()))`.
- `task_failure_after_clean_stop_is_ignored`: `write_heartbeat(dir, 100)`, `write_clean_stop(dir, 120)`, `write_task_failure(dir, 130, "x", "y")` → `classify(..., 160).0 == StopKind::Clean`.
- `heartbeat_after_task_failure_is_skipped`: after `write_task_failure`, `write_heartbeat(dir, 200)` leaves `failed_task` in the file.
- `old_heartbeat_without_failed_task_parses`: write `{"heartbeat":100,"clean_stop":null}` raw, `read` gives `Found` with `failed_task: None`.
- `reason_is_cut_to_200_chars`: a 500-char reason is stored as 200 chars.
- `stop_kind_round_trips`: `stop_from(stop_str(StopKind::TaskFailed)) == StopKind::TaskFailed`.
- `restart_alert_names_the_failed_task`: `restart_alert(1_000, Some(65), Some("flow engine"))` → body `"The flow engine failed and the hub restarted (down 1 min)."`, `loc.key == "hub.restarted_task_failed"`, `loc.args == {"task": "flow engine", "minutes": "1"}`; `restart_alert(1_000, Some(725), None)` keeps today's texts (existing test unchanged).
- DB test in `crates/nidoo/tests/system.rs`: `restart_log_keeps_the_failed_task` — insert a `RestartView { stop: TaskFailed, task: Some("alarm") .. }`, `restarts_since` returns it with the task.

- [ ] **Step 2: Run to verify they fail** — `cargo test -p nidoo --lib heartbeat restart_alert stop_kind` → compile errors.

- [ ] **Step 3: Implement**

- `write_task_failure`: take the `STOPPED` lock; if `dir` is in it, return `Ok(())`; else push `dir`, read the previous heartbeat (`None` → return `Ok(())`, like `write_clean_stop`), write `{ heartbeat, clean_stop: None, failed_task: Some(..) }` with `reason` cut to 200 chars (on a char boundary).
- `classify`: `failed_task: Some(f)` → `(TaskFailed, Some(boot - f.at), Some(f.task))`; else as today with `None`.
- Migration `0009_restart_task.sql`:

```sql
ALTER TABLE hub_restart DROP CONSTRAINT hub_restart_stop_check;
ALTER TABLE hub_restart ADD CONSTRAINT hub_restart_stop_check
    CHECK (stop IN ('first', 'clean', 'unexpected', 'task_failed'));
ALTER TABLE hub_restart ADD COLUMN task text;
```

(Confirm the constraint name with `\d hub_restart` semantics: Postgres names an inline column check `<table>_<column>_check`.)
- `system_boot`: push when `stop` is `Unexpected` or `TaskFailed`, passing the task. Uptime treats `TaskFailed` like `Unexpected` (it already sums `down_secs` regardless of kind; check).
- Web `RestartRow`: `TaskFailed` shows "Task failed: {task}" / "Tâche en échec : {task}".

- [ ] **Step 4: Run to verify they pass** — same command, plus `cargo test -p nidoo-web`.
- [ ] **Step 5: Commit** — `feat(system): record a task failure as its own stop kind`

---

### Task 5: Watch the core tasks and exit on failure

**Files:**
- Create: `crates/nidoo/src/system/core.rs` (register in `system/mod.rs`)
- Modify: `crates/nidoo/src/history/mod.rs` (`History::start` keeps its writer and rollup handles)
- Modify: `crates/nidoo/src/main.rs:154-270` (`Cli::Run`)
- Modify: any `start_*` task found by the audit (Step 5) that returns on an external failure

**Interfaces:**
- Consumes: `heartbeat::write_task_failure` (Task 4).
- Produces:

```rust
pub struct CoreTask { pub name: &'static str, pub handle: tokio::task::JoinHandle<()> }
#[derive(Debug, PartialEq, Eq)]
pub struct CoreFailure { pub task: &'static str, pub reason: String } // panic message, or "returned"
/// Waits for `stop` or the first core task to end. `None` when `stop` came first.
pub async fn wait_core(stop: impl Future<Output = ()>, tasks: &mut [CoreTask]) -> Option<CoreFailure>;
// history/mod.rs
impl History { pub fn take_tasks(&self) -> Vec<CoreTask> } // writer + rollup, once; empty afterwards and for test constructors
```

- [ ] **Step 1: Write the failing tests** (`system/core.rs`, `#[tokio::test]`)

- `wait_core_reports_a_panic`: one task `async { panic!("boom") }`, `stop = pending()` → `Some(CoreFailure { task: "t", reason: "boom" })`.
- `wait_core_reports_a_return`: task `async {}` → reason `"returned"`.
- `wait_core_returns_none_when_stop_fires_first`: a task that sleeps forever, `stop = ready(())` → `None`.
- `wait_core_ignores_an_empty_list`: no tasks, `stop` fires after 10 ms → `None` (an empty list must not resolve at once).

- [ ] **Step 2: Run to verify they fail** — `cargo test -p nidoo --lib wait_core` → compile error.

- [ ] **Step 3: Implement `wait_core`** with `futures_util::future::select_all` over `tasks.iter_mut().map(|t| &mut t.handle)` (a `JoinHandle` is `Unpin`) raced against `stop` in `tokio::select!`; an empty slice waits on `stop` only. The panic message comes from `JoinError::into_panic()` downcast to `&str` or `String`; a non-panic `JoinError` (cancelled) reads `"cancelled"`.

- [ ] **Step 4: Run to verify they pass** — same command → PASS.

- [ ] **Step 5: Audit the core tasks.** For each of: mqtt link, http, flow engine, climate, alarm, network, weather, solar, outage watch, system, supervisor, push retry, acl tail(s), history writer, history rollup: read its task body and list every way it can return. A return only reachable at shutdown (a `Closed` channel) is fine. A return on an external failure is changed to log and retry (with the module's existing backoff, or 30 s). If a task truly must be able to end, leave it out of the core list with a `// not core: …` comment. Record the list and the verdicts in the commit message.

- [ ] **Step 6: Wire `main.rs`.** Build `Vec<CoreTask>` from the handles (each `Option` handle only when `Some`; names in lowercase words: `"mqtt link"`, `"http server"`, `"flow engine"`, `"climate"`, `"alarm"`, `"network"`, `"weather"`, `"solar"`, `"outage watch"`, `"system"`, `"supervisor"`, `"push retry"`, `"acl tail"`, plus `history.take_tasks()` named `"history writer"` and `"history rollup"`). Replace `stop.wait().await` with `wait_core(stop.wait(), &mut core)`:
  - `None`: today's shutdown path, unchanged (the mqtt disconnect and its grace wait use the `"mqtt link"` entry's handle).
  - `Some(f)`: `tracing::error!(task = f.task, reason = %f.reason, "a core task ended; exiting so the hub restarts")`, `heartbeat::write_task_failure(&data_dir, clock::now(), f.task, &f.reason)`, abort every handle, return `Ok(ExitCode::FAILURE)`.

- [ ] **Step 7: Verify** — `cargo build -p nidoo` and `cargo test -p nidoo --lib` pass. No test hook goes into production code: the `wait_core` tests plus Task 4's heartbeat tests are the evidence, and the report says the end-to-end exit was not exercised live.

- [ ] **Step 8: Commit** — `feat(hub): exit when a core task ends so Docker restarts the hub`

---

### Task 6: Docs and backlog

**Files:**
- Modify: `docs/users/system-health.md` (tiles table: three rows; "Restarts": the task-failure kind; "Notify me": the task-failure restart push and the history-drops push)
- Modify: `docs/reference/http-api.md` (`StopKind` `task_failed`, `RestartView.task`; `internals` if Task 2 did not)
- Modify: `TODOS.md` "Hub robustness": close the readiness, bounded-queues and supervised-tasks items with one line each pointing to the spec (bounded queues: already bounded, see the spec's Non-goals).

- [ ] **Step 1: Edit the docs** in the existing voice (short sentences, en only).
- [ ] **Step 2: Verify** — `cargo test -p nidoo-web` (doc-linked tests, if any) and `tools/brand-check.sh` if present.
- [ ] **Step 3: Commit** — `docs(system): hub internals tiles, task-failure restarts, drops push`
