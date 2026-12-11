# Config repair mode: every problem listed, a hub that stays fixable

Date: 2026-12-04. Branch `feat/config-repair`. Replaces the TODOS.md P3 item "Config validation"
(section "Project review (2026-11-27)").

## Why

The TODO asked for two things: `validate()` should report every problem instead of the first,
and a `nidoo check-config` command. A look at the code changed the picture:

- The hub's config is not a file any more. `setup::sections::assemble` builds it from `hub.json`
  plus the settings sections kept in the database (with a cached copy in the data folder), and
  those are edited in the web UI. `Config::load` and `nidoo.toml` are used by tests only.
- Every settings `PUT` already runs `check_boot` (`assemble` + `validate_all`, the same check as
  boot) before it saves, so a save through the UI cannot store an invalid config.
- The hub can still meet an invalid config at boot, through a hand-edited `hub.json`, a restored
  backup, or an upgrade that makes a rule stricter. Then `main` returns
  `invalid config: <first problem>` and exits. Docker restarts it into a crash loop, the web UI
  never comes up, and the only way to fix a setting is SQL by hand.

The real problem is that last case. The user picked "collect every problem, and boot into a repair
mode instead of exiting". The `check-config` command is dropped: with no config file to check
before a deploy, nobody would run it.

## Goals

- `Config::validate_all` reports **every** problem, each tagged with the settings section the user
  edits to fix it.
- A hub whose settings fail validation at boot **starts in a repair mode** instead of exiting:
  HTTP only, like setup and restore modes, with the web UI showing the list of problems and a way
  to fix each one. Saving a fix restarts the hub; when nothing is left it boots normally.
- The boot log lists every problem, one line each.
- A settings save refused in normal running lists every problem too, not only the first.

## Non-goals

- No `nidoo check-config` command (see Why).
- A `hub.json` that does not parse, or a broken `NIDOO_*` override, stays a boot error as today:
  `resolve` fails before there is a config to validate. Only `validate_all` problems lead to repair
  mode.
- No new validation rules. The existing checks move from "first error" to "all errors"
  unchanged.
- The validators elsewhere (`nidoo-climate`, `nidoo-alarm` docs, `home::validate`, flows) are not
  touched: they guard live edits and already answer per request.

## Anti-goals

- Repair mode must never start MQTT, the engine, history or any service with the invalid config.
- A bad value is never silently reset to its default or dropped. The user fixes it.
- Repair mode must not make a saved change able to produce a hub that loops between repair and a
  crash: every way out still goes through the same validation.

## Approaches considered

1. **Collect all problems + repair mode, no CLI** (picked). Fixes the crash loop and the
   one-error-at-a-time report together. Medium size: config, boot, setup routes, one web screen.
2. **Collect all problems + `nidoo check-config`.** Reads `hub.json` and the database or cache and
   prints the list. Smaller, but the hub still crash-loops and the user has to `docker exec` in to
   use it. Dropped.
3. **Collect all problems only.** Tiny; better messages, but the crash loop stays. Dropped.

## Design

### 1. Problems, all of them (`crates/nidoo/src/config.rs`)

- A `ConfigProblem { section: &'static str, message: String }` (serializable). `section` is the
  **settings section the user edits** to fix it, not the internal config struct:

  | Validator          | `section`  | Fixed through |
  |--------------------|------------|---------------|
  | `TopicsConfig`     | `advanced` | `PUT /api/v1/settings/advanced` |
  | `WatchdogConfig`   | `advanced` | same |
  | `AlarmConfig`      | `advanced` | same |
  | `ClimateConfig`    | `climate`  | `PUT /api/v1/settings/climate` |
  | `WeatherConfig`: city or country | `location` | `PUT /api/v1/setup/location` (or turn weather off) |
  | `WeatherConfig`: anything else   | `weather`  | `PUT /api/v1/settings/weather` |
  | `SolcastConfig`    | `solcast`  | `PUT /api/v1/settings/solcast` |
  | `FlowsConfig` (lat/lon) | `location` | `PUT /api/v1/setup/location` |

- The rule behind the table: a problem carries the section **where the bad value is stored**.
  City and country come from the `hub.json` location, so their problems are `location`. A value
  that only `hub.json` holds and no form edits (today `topics.z2m_base`, which no check reads)
  would be `hub_file`: the page tells the user to fix it in `hub.json` and restart. No check
  produces one today; the variant exists so a future check has somewhere to go. *(builder-check
  call)*
- Each section validator collects every problem it finds instead of returning at the first one.
  `validate_all` returns `Result<(), Vec<ConfigProblem>>` with all of them, in the order the
  validators run today.
- The message text stays as it is today (`[weather] city is required …`), so logs and existing
  tests keep reading the same.

- `settings::check_boot` returns the same `Vec<ConfigProblem>`, so the save paths can filter by
  section. *(builder-check call)*

### 2. Boot (`crates/nidoo/src/main.rs`, `setup/boot.rs`, `setup/mod.rs`)

- New `Mode::Repair`. `resolve` (or `main` right after it) runs `validate_all` on the assembled
  config. With problems, it logs each one at `error` level, then serves `http::setup_router` the
  way `run_restore` does: HTTP only, no MQTT, engine, history or services. The problems are kept
  on `SetupCtx` so the routes can report them.
- The banner says the hub is in repair mode and gives the address, like the restore banner.
- `/health` in repair mode answers `{"status": "repair"}`, so a probe or `docker ps` sees it is
  not running normally. The setup router hardcodes `"setup"` today, so it reads the mode from
  `SetupCtx`.
- The problems are found on whatever sections boot loaded: the database, else the cached copy,
  else the defaults, exactly as today. With the database down a save answers 503 as it does now;
  the page shows that error and the user retries once the database is back. *(builder-check
  call)*

### 3. API (`crates/nidoo-api/src/setup.rs`, `setup/routes.rs`, `setup/settings.rs`)

- `SetupStatus.mode` gains `"repair"`, and a new field `problems: Vec<ConfigProblem view>`
  (`#[serde(default)]`, empty outside repair mode).
- `GET /api/v1/settings/{section}` works in repair mode, as it does in setup mode today.
- **Open in repair mode:** `GET /api/v1/setup`, `GET`/`PUT /api/v1/settings/{section}`
  (`not_running` lets `Repair` through) and `PUT /api/v1/setup/location`.
- **Refused in repair mode** (409, "fix the settings listed first"): the MQTT and database PUTs and
  tests, `put_step`, `finish`, `put_restore` and `mobile-code`. Repair mode is not a setup, and
  restoring a backup is not a way out of it. *(builder-check call)*
- **The accept rule**, for both save paths (`write_section`, and `finish_write` for the location
  PUT with the section `location`): in repair mode a save is accepted when the candidate has **no
  problem tagged with the edited section**, even if other sections still have some. It saves,
  then restarts as usual. The hub comes back in repair mode with the shorter list, or in normal
  running once the list is empty. In normal running the rule stays "no problem anywhere".
  `finish_write` runs the check in repair mode too (today it only checks when `mode == Run`), so
  no repair-mode write restarts unchecked. A save that leaves another section's problem restarts
  back into repair mode: harmless, since that boot is HTTP only.
- A refused save (422) lists every problem of the candidate, not only the first: the existing
  messages, one per line, in the same `error` text as today. No structured error body: `ApiError`
  is shared with the MCP tools, and the UI already shows the text. *(builder-check call)*

### 4. Web UI (`crates/nidoo-web`)

- Repair mode counts as "setup only" (`setup_only`): no navigation, and every path is sent to a
  `/repair` page, the way setup and restore modes send every path to `/setup` today
  (`setup::redirects_to_setup`). `/setup` is not reachable in repair mode.
- The repair page: a short heading ("Some settings are not valid. Nidoo is paused until they are
  fixed."), then the problems grouped by section, each group with a button that opens that
  section's settings form. Saving shows the usual restart wait, then reloads into whatever mode
  the hub came back in.
- Problems tagged `location` open the location form; `hub_file` ones show the "fix it in
  `hub.json`" text with no button.
- Text goes through the i18n tables (en, fr), as everywhere in the web UI.

### 5. Docs and TODOS

- `docs/users/system-health.md` (or the closest user page): what repair mode is and why the hub
  is in it.
- `docs/reference/http-api.md`: the new `mode` value, `problems`, `/health` `"repair"`.
- `docs/contributors/architecture.md`: the fourth boot mode.
- TODOS.md: check the item off with a one-line summary and a link to this spec, noting that
  `check-config` was dropped and why.

## Tests (the builder picks where they go)

- Each section validator: a config with two problems in one section reports both.
- `validate_all` on a config with problems in three sections reports them all with the right
  `section`.
- Boot: an assembled config that fails gives `Mode::Repair`, and the setup router answers
  `/api/v1/setup` with `mode: "repair"` and the problems.
- Settings `PUT` in repair mode: fixing one of two broken sections saves; a save that leaves a
  problem in its own section is refused with every problem listed.
- Location `PUT` in repair mode: a location that still fails is refused; a good one saves.
- The routes refused in repair mode answer 409.
- `/health` answers `"repair"`.
- Web: repair mode redirects every path to the repair page (alongside the existing
  `redirects_to_setup` tests).

## Left to the builder

- Whether the repair check sits in `resolve` (returning `Boot::Repair`) or in `main`.
- How each section's form is reached from the repair page: a route to the existing settings
  screen, or the section form rendered on the repair page. Whatever works when the hub API outside
  the setup router answers 404.
- The exact wording of the banner, log lines and page text.
