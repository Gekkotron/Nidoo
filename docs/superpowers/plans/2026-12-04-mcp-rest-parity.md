# MCP and REST parity Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Eight new MCP tools (dashboards, assist turns, schedule preview) and two CI tests that keep `docs/reference/mcp-tools.md` and `docs/reference/http-api.md` in step with the code.

**Architecture:** Each new tool is a thin wrapper over the hub method its REST route already calls, in its own `#[tool_router]` block like `ambiance_tools.rs`. The cron preview moves out of the HTTP handler into one function both call. The docs tests are static: the MCP one compares the live tool list with the doc's table rows; the HTTP one scans `crates/nidoo/src` for `.route(` calls and compares (method, path) pairs with the doc's table rows, both ways.

**Tech Stack:** Rust, axum, rmcp (`#[tool_router]`, `Parameters`, `Json`), schemars, tokio tests in the `integration` test binary (`crates/nidoo/tests/integration.rs`).

**Spec:** `docs/superpowers/specs/2026-12-04-mcp-rest-parity-design.md`

## Global Constraints

- No new dependency: `regex` is not a dependency of `nidoo`, so the docs tests scan strings by hand.
- An MCP tool behaves exactly like its REST route: same defaults, same limits, same refusals (`house` reserved, unknown dashboard, unknown turn, bad cron).
- Write tools log through `log_write(name, &params)` (see `crates/nidoo/src/mcp/tools.rs`); read-only tools carry `annotations(read_only_hint = true)`; idempotent writes `annotations(idempotent_hint = true)`.
- List replies are wrapped in an object (`{dashboards: [...]}`), as `AmbianceList` does.
- Docs style: plain English, no em dashes, short sentences, matching the existing tables. Never write the media player's brand name (`tools/ci/brand-check.sh`).
- Commits as Gekkotron: `git -c user.name=Gekkotron -c user.email=60887050+Gekkotron@users.noreply.github.com commit …`, message ending with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Run MCP tests with `cargo test -p nidoo --test integration mcp::` (the integration binary, see memory `nidoo-integration-test-binary`). On a missing-file or unrelated-code build error, see memory `shared-cargo-target-flakes`.

## Review Focus

1. `get_dashboard` with an unknown id must answer an in-band error naming the id (REST: 404 `UnknownDashboard`), not `null`. Test in Task 1.
2. `list_assist_turns` with `limit` above 200 must clamp to 200, and `limit` absent must mean 50, exactly as REST. Test in Task 2 (schema default check plus a clamp check on the params helper).
3. `preview_schedule` with `count` 0 or 50 must clamp to 1 and 10 like REST. Test in Task 2 on the shared function.
4. A route registered with several methods (`get(a).put(b).delete(c)`) must produce three (method, path) pairs in the scanner, and a route spread over several lines (`.route(\n "/x",\n get(y),\n)`) must be found. Test in Task 4 on the scanner itself.
5. Doc first cells carrying a query string (`GET /api/v1/schedule?cron=…&count=…`) must match the bare path. Covered by Task 4's both-ways test (that row exists today).

---

### Task 1: Dashboard MCP tools

**Files:**
- Create: `crates/nidoo/src/mcp/dashboard_tools.rs`
- Modify: `crates/nidoo/src/mcp/mod.rs` (declare the module, add `+ Self::dashboard_tool_router()` in `NidooMcp::new`; fix the module doc's stale "forty-five tools" to say the tools are listed in `docs/reference/mcp-tools.md`, no count)
- Modify: `crates/nidoo/src/mcp/params.rs` (new param and list types)
- Modify: `crates/nidoo/tests/mcp.rs` (`EXPECTED_TOOLS` + tests)
- Modify: `docs/reference/mcp-tools.md` (a `## Dashboards` section, Count section)

**Interfaces:**
- Consumes (hub, `crates/nidoo/src/dashboards/hub.rs`): `dashboards() -> Vec<DashboardView>`, `dashboard(&str) -> Option<DashboardView>`, `set_dashboard(Dashboard) -> Result<Dashboard, HubError>` (refuses `house` itself), `delete_dashboard(&str) -> Result<(), HubError>` (refuses `house`), `reorder_dashboards(&[String]) -> Result<(), HubError>`; `HubError::UnknownDashboard(String)`.
- Produces (params.rs): `DashboardList { dashboards: Vec<DashboardView> }`, `DashboardIdParams { id: String }`, `SetDashboardParams { dashboard: nidoo_core::dashboard::Dashboard }`, `ReorderDashboardsParams { order: Vec<String> }`, `Reordered { order: Vec<String> }`. Reuses `Deleted { id }`.
- Tools: `list_dashboards` (read-only) → `DashboardList`; `get_dashboard` (read-only) → `DashboardView`; `set_dashboard` (idempotent) → `Dashboard`; `delete_dashboard` (idempotent) → `Deleted`; `reorder_dashboards` (idempotent) → `Reordered`.

- [ ] **Step 1: Write the failing tests** in `crates/nidoo/tests/mcp.rs`, using `Server::start_with_flows()` (broker online) and the dashboard JSON shape of `crates/nidoo/tests/dashboards.rs:103` (`{"id", "name", "order", "widgets": []}`):
  - add the five names to `EXPECTED_TOOLS`;
  - `mcp_dashboards_set_get_list_reorder_delete`: `set_dashboard` `kitchen` then `office` → each returns the dashboard; `list_dashboards` → `dashboards[*].dashboard.id` (check the `DashboardView` field name in `crates/nidoo-api/src/dashboards.rs`) is `["house", "kitchen", "office"]`; `reorder_dashboards {order: ["office", "kitchen"]}` → listing order becomes `house, office, kitchen`; `get_dashboard {id: "office"}` returns it; `delete_dashboard {id: "kitchen"}` → `{id: "kitchen"}`, and listing no longer has it.
  - `mcp_dashboard_refusals`: `set_dashboard` with id `house` → `is_error == Some(true)` and text contains `reserved`; `delete_dashboard {id: "house"}` → same; `get_dashboard {id: "nope"}` → error whose text contains `nope`.

- [ ] **Step 2: Run** `cargo test -p nidoo --test integration mcp::` → FAIL (`lists_the_expected_tools` and the two new tests).

- [ ] **Step 3: Implement** `dashboard_tools.rs` as `#[tool_router(router = dashboard_tool_router, vis = "pub(super)")] impl NidooMcp`, modelled on `ambiance_tools.rs`. `get_dashboard` maps `None` to `HubError::UnknownDashboard(id)` then `?`. Tool descriptions (doc comments): say `house` is the generated dashboard that can be read but not set or deleted, that `set_dashboard` takes the whole document (`id`, `name`, `order`, `widgets`), and point widget kinds to the web UI docs (`docs/users/web-ui.md`).

- [ ] **Step 4: Run** the same command → PASS. Also `cargo clippy -p nidoo --tests -- -D warnings`.

- [ ] **Step 5: Docs**: add `## Dashboards` to `docs/reference/mcp-tools.md` (after `## Ambiances`), one `` | `name` | … | `` row per tool in the existing style; update the Count sentence (add "five in `dashboard_tools.rs`", new total 63).

- [ ] **Step 6: Commit** `feat(mcp): dashboard tools`.

### Task 2: Assist turn and schedule preview MCP tools

**Files:**
- Create: `crates/nidoo/src/mcp/assist_tools.rs` (`list_assist_turns`, `mark_assist_wrong`, `preview_schedule`)
- Modify: `crates/nidoo/src/flows/schedule.rs` (the shared preview function; check the file first, it may already hold schedule helpers)
- Modify: `crates/nidoo/src/http/api.rs:869-898` (`schedule_preview` calls the shared function; keeps `422` on error)
- Modify: `crates/nidoo/src/mcp/mod.rs`, `crates/nidoo/src/mcp/params.rs`, `crates/nidoo/tests/mcp.rs`, `docs/reference/mcp-tools.md`

**Interfaces:**
- Consumes: `Hub::assist_turns(&self, limit: usize, before: Option<&str>) -> AssistTurns`, `Hub::assist_mark_wrong(&self, &str) -> Result<(), HubError>` (`UnknownTurn`), `Hub::zone() -> chrono_tz::Tz`, `nidoo_core::flow::Schedule::{parse, next_after}`.
- Produces:
  - `pub fn preview_schedule(zone: chrono_tz::Tz, cron: &str, count: Option<usize>, now: chrono::DateTime<chrono::Utc>) -> Result<nidoo_api::SchedulePreview, nidoo_core::flow::ScheduleError>` in `crates/nidoo/src/flows/schedule.rs`: `count` default 3, clamped to 1..=10; ticks as RFC 3339 in `zone`. `now` is a parameter so it is testable.
  - params: `AssistTurnsParams { limit: Option<usize>, before: Option<String> }`, `TurnIdParams { id: String }`, `MarkedWrong { id: String }`, `PreviewScheduleParams { cron: String, count: Option<usize> }`.
  - Tools: `list_assist_turns` (read-only; `limit.unwrap_or(50).min(200)`, empty `before` treated as absent, as REST) → `AssistTurns`; `mark_assist_wrong` (idempotent) → `MarkedWrong`; `preview_schedule` (read-only) → `SchedulePreview`, a bad cron answered as `bad_request: <reason>`.

- [ ] **Step 1: Write the failing tests**
  - Unit tests in `flows/schedule.rs`: `preview_counts_default_and_clamp`: `cron "0 7 * * *"`, zone `Europe/Paris`, fixed `now` → `count None` gives 3 ticks, `Some(0)` gives 1, `Some(50)` gives 10, first tick ends with `T07:00:00+01:00` for a winter `now`; `preview_rejects_bad_cron`: `"not a cron"` → `Err`.
  - In `tests/mcp.rs`: add the three names to `EXPECTED_TOOLS`; `mcp_preview_schedule`: `{cron: "*/15 * * * *", count: 2}` → `next.len() == 2`, `timezone` non-empty; `{cron: "bad"}` → error text starts with `bad_request:`; `mcp_assist_turns`: seed one turn through `server.hub.assist(AssistRequest { … })` as `crates/nidoo/tests/assist_hub.rs` (`say`) does (if the MCP test `Server` cannot answer an assist request, call `list_assist_turns` on the empty hub instead and assert `{turns: [], kept: false, more: false}`); `list_assist_turns {}` returns it; `mark_assist_wrong {id}` → `{id}` and the next listing shows `wrong: true`; `mark_assist_wrong {id: "nope"}` → error text contains `nope`.
  - Keep the existing REST schedule tests green (search `crates/nidoo/tests` for `/schedule`).

- [ ] **Step 2: Run** `cargo test -p nidoo --lib flows::schedule` and `cargo test -p nidoo --test integration mcp::` → FAIL.

- [ ] **Step 3: Implement** `preview_schedule`, switch the HTTP handler to it (REST reply and status codes unchanged), then `assist_tools.rs` with `#[tool_router(router = assist_tool_router, vis = "pub(super)")]`, registered in `NidooMcp::new`. `list_assist_turns` description: newest first, `more` says older turns exist, page back with `before` set to the oldest id shown; `kept: false` means only the hub's memory. `preview_schedule` description: a 5-field cron read in the house time zone, for checking a `trigger.schedule` card while writing a flow.

- [ ] **Step 4: Run** both commands and the REST schedule test → PASS; clippy as in Task 1.

- [ ] **Step 5: Docs**: in `mcp-tools.md` add `## Assistant` (`list_assist_turns`, `mark_assist_wrong`) and a `preview_schedule` row under `## Flows`; Count sentence: three in `assist_tools.rs`, total 66.

- [ ] **Step 6: Commit** `feat(mcp): assist turn and schedule preview tools`.

### Task 3: mcp-tools.md coverage test and the "REST only" note

**Files:**
- Modify: `crates/nidoo/tests/mcp.rs`
- Modify: `docs/reference/mcp-tools.md`
- Modify: `crates/nidoo/src/mcp/mod.rs` (`instructions()`, only if needed below)

**Interfaces:**
- Consumes: the live tool list (`client.list_all_tools()`), as `lists_the_expected_tools` does.

- [ ] **Step 1: Write the failing test** `mcp_tools_doc_lists_every_tool`: read `concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/reference/mcp-tools.md")`; collect the first-cell names of table rows matching `` ^\| `([a-z_]+)` \| `` (skip the resource row `nidoo://snapshot`, which does not match); assert the sorted set equals the sorted live tool names, printing the missing and the extra ones on failure. Also assert the Count paragraph contains `= <live tool count>.`
- [ ] **Step 2: Run** `cargo test -p nidoo --test integration mcp::mcp_tools_doc_lists_every_tool`. Expected: PASS if Tasks 1 and 2 documented every tool. To prove it bites, temporarily delete one row and see it FAIL, then restore.
- [ ] **Step 3: Docs**: add a `## REST only on purpose` section at the end of `mcp-tools.md` (before `## Count`), one short paragraph or list: backup and restore, speech/TTS/STT models, uploads and keys, speech audio files, camera streams and stills, media, push status, alert actions, the alarm test chirp (admin or binary routes, or a physical side effect); the flow wake-up, area and labels shortcuts (`set_flow` covers them); renaming a room (`set_areas`); the system notify switch and supervisor settings (read with `system_status` and `supervisor_status`, changed in the web UI). Link each group to its section of `http-api.md`.
- [ ] **Step 4: Instructions**: add one sentence to `instructions()` in `crates/nidoo/src/mcp/mod.rs` naming `list_dashboards`/`set_dashboard` and `list_assist_turns`; assert both names in `lists_the_expected_tools` next to the existing `instructions.contains` checks. Run `cargo test -p nidoo --test integration mcp::` and `cargo test -p nidoo --lib mcp` → PASS.
- [ ] **Step 5: Commit** `test(mcp): the reference lists every tool`.

### Task 4: http-api.md coverage test, missing rows, TODO

**Files:**
- Create: `crates/nidoo/tests/http_docs.rs` (registered as `mod http_docs;` in `crates/nidoo/tests/integration.rs`, alphabetical)
- Modify: `docs/reference/http-api.md` (rows for `GET /api/v1/history/extent` in the history table and `GET /api/v1/assist/speech/{file}` in the speech table; read both handlers for the reply and status codes)
- Modify: `TODOS.md` (tick the P3 "MCP and REST parity" entry with what was done and the spec path, in the style of the entries above it)

**Interfaces:**
- Produces (test-local): `fn code_routes() -> BTreeSet<(String, String)>` (method upper-case, full path) and `fn doc_routes() -> BTreeSet<(String, String)>`.

Scanner rules (the part the test cannot be guessed from):
- Walk `crates/nidoo/src` recursively; skip files named `tests.rs` and any path under a `tests/` directory; in every file drop everything from the first `#[cfg(test)]` line on.
- Find each `.route(`; take the first string literal after it as the path; take the text up to the matching closing parenthesis (count parens) and collect every `get(`, `put(`, `post(`, `patch(`, `delete(`, `any(` that follows `(`, `.` or whitespace as a method (`ANY` for `any`).
- Prefix from a table keyed by path relative to `crates/nidoo/src`: `http/api.rs`, `http/tts.rs`, `http/sound.rs`, `http/stt.rs`, `http/backup.rs` → `/api/v1`; `http/mod.rs`, `setup/routes.rs`, `setup/settings.rs`, `setup/restore_routes.rs` → none. A file with a `.route(` that is not in the table fails the test with its name.
- Allowed undocumented (asserted to still exist, so the list cannot rot): `ANY /api/{*rest}` (the JSON 404, described in prose).
- Doc side: first cells of table rows matching `` ^\| `(GET|PUT|POST|PATCH|DELETE) (/[^`?]*)`` in `docs/reference/http-api.md`; anything from `?` on is dropped.

- [ ] **Step 1: Write the failing tests** in `http_docs.rs`:
  - `scanner_reads_methods_and_multiline_routes`: run the scanner's per-file function on an inline string with `.route("/a", get(x).put(y).delete(z))` and `.route(\n    "/b",\n    post(w),\n)` → `{GET /a, PUT /a, DELETE /a, POST /b}`.
  - `every_route_is_documented`: `code_routes() - allowed - doc_routes()` is empty; the failure message lists each missing pair.
  - `every_documented_route_exists`: `doc_routes() - code_routes()` is empty; the message lists each.
- [ ] **Step 2: Run** `cargo test -p nidoo --test integration http_docs::` → `every_route_is_documented` FAILS naming `GET /api/v1/history/extent` and `GET /api/v1/assist/speech/{file}` (and anything else the rough check missed; document those too, reading their handlers).
- [ ] **Step 3: Add the missing rows** to `http-api.md`.
- [ ] **Step 4: Run** the same command → PASS. Prove the reverse bites: temporarily add a row `` | `GET /api/v1/nope` | x | `` and see `every_documented_route_exists` FAIL, then remove it.
- [ ] **Step 5: TODO**: tick the entry in `TODOS.md`. Run `cargo fmt --all --check`, `cargo clippy -p nidoo --tests -- -D warnings`, `cargo test -p nidoo --test integration mcp:: http_docs::` (two runs if the filter takes one), `tools/ci/brand-check.sh`.
- [ ] **Step 6: Commit** `test(http): the reference lists every route`.
