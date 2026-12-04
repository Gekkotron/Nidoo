# MCP and REST parity: design

TODOS.md, "Project review (2026-11-27)", P3 "MCP and REST parity". Short design (a small change).

## Intent

The MCP server is how Claude works on the house; the REST API serves the web UI and the phone
app. Close the gaps Claude would actually use, say plainly which REST routes stay REST only and
why, and stop both reference docs from drifting from the code.

The TODO entry was half stale: `get_history` already covers `series`, `fields`, `daily`,
`today`, `last_change` and `extent`, `get_grid_day` covers `history/grid_day`, and settings are
on REST (`GET/PUT /api/v1/settings/{section}`). The MCP-only side (`search`, filtered and paged
`list_devices`/`list_entities`, `get_entity`, `bridge_info`) is fine: the web UI reads all of it
from `/snapshot`.

## Goals

1. **New MCP tools (8)**, each calling the same hub method as its REST route, with the same
   refusals:
   - Dashboards: `list_dashboards`, `get_dashboard` (`id`), `set_dashboard` (`dashboard`, the
     whole document; the reserved `house` id is refused), `delete_dashboard` (`id`; `house`
     refused), `reorder_dashboards` (`order`, the ids in their new order).
   - Assist: `list_assist_turns` (optional `limit`, 50 by default, 200 at most; optional
     `before`, a turn id; reply as `GET /assist/turns`, with `more`), `mark_assist_wrong`
     (`id`).
   - `preview_schedule` (`cron`, optional `count`, 3 by default, 1 to 10): the next ticks of a
     5-field cron in the house time zone, as `GET /schedule`. For checking a schedule trigger
     while writing a flow. The cron computation moves out of the HTTP handler into one function
     both call.
2. **`mcp-tools.md` coverage test**: every tool the live server lists has a `` | `name` | `` row
   in `docs/reference/mcp-tools.md`, and the doc has no row for a tool that does not exist. It
   reuses the session the existing `EXPECTED_TOOLS` test in `crates/nidoo/tests/mcp.rs` opens
   (that list grows by the 8 new names).
3. **`http-api.md` coverage test**, static, both ways: the test scans `crates/nidoo/src` for
   `.route("…", …)` calls, reads each call's methods (`get`, `put`, `post`, `patch`, `delete`,
   `any`) and resolves the prefix from a table of router file → prefix (`/api/v1` for the files
   nested under `api::routes`, none for `setup/*` and the root routes in `http/mod.rs`). A
   router file missing from the table fails the test, so a new file cannot slip past. Then:
   - every (method, path) in the code is the first cell of a table row in `http-api.md`;
   - every (method, path) in such a first cell exists in the code. A route the scanner cannot
     see therefore fails as soon as someone documents it.
   Static on purpose: probing documented routes over HTTP would start backups, restarts or
   chirps.
4. **Doc fixes**: rows for `GET /api/v1/history/extent` and `GET /api/v1/assist/speech/{file}`;
   the 8 tools in `mcp-tools.md` (and its Count section); a short "REST only on purpose" note
   in `mcp-tools.md` naming the groups left out and why; the MCP `instructions()` text mentions
   dashboards if the existing tool-mention test needs it; the TODO entry ticked with what was
   done.

## Non-goals

- No OpenAPI document and no new dependency.
- No MCP tools for backup, TTS/STT models and uploads, speech files, camera streams and stills,
  media, push status, alert actions, the alarm test chirp, the flow wake-up/area/labels
  shortcuts (`set_flow` covers them), room renaming (`set_areas` covers it), the system notify
  switch or the supervisor settings. They are admin, binary or covered already; the doc note
  lists them.
- No REST routes for the MCP-only tools.
- No change to how routes are registered.

## Anti-goals

- A test that passes while a route is undocumented (the file → prefix table must be exhaustive).
- An MCP tool that behaves differently from its REST route (another default, another limit,
  a missing refusal).

## Approaches

- **A. Targeted MCP tools + static docs-coverage tests** (picked). Small, no dependency;
  the route scan is a regex over source, made safe by the exhaustive file table and the
  both-ways check.
- **A with one route table**: every router registers through a shared list the test reads.
  Exact, but refactors about nine router files for a P3. Not picked.
- **B. OpenAPI (utoipa) generated in CI**: annotates about 120 handlers and adds a dependency
  nothing in Nidoo consumes (the web and the app share the Rust types). Not picked.

## Left to the builder

File layout for the new tools (e.g. `mcp/dashboard_tools.rs`, `mcp/assist_tools.rs`,
`preview_schedule` in `flow_tools.rs`), where the coverage test lives, the exact regexes, and
tests for each new tool in `crates/nidoo/tests/mcp.rs` (one success and one refusal each where a
refusal exists: `house` on set/delete, unknown dashboard, unknown turn, bad cron).
