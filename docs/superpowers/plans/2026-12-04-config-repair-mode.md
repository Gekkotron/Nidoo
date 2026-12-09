# Config Repair Mode Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Config validation reports every problem, and a hub whose settings fail it at boot starts in an HTTP-only repair mode, where the web UI lists the problems and fixes them, instead of exiting.

**Architecture:** `validate_all` returns `Vec<ConfigProblem>`, each tagged with the settings section that fixes it. `setup::boot::resolve` returns a new `Boot::Repair` when the assembled config has problems. `main` then serves the existing setup router in a new `Mode::Repair`, where the settings and location saves accept a fix section by section. The web root treats `"repair"` like setup and restore (no house UI) and shows a `/repair` page that reuses the wizard's service forms, plus a JSON editor for `advanced`.

**Tech Stack:** Rust, axum (hub), Leptos/wasm (web UI), serde.

**Spec:** `docs/superpowers/specs/2026-12-04-config-repair-mode-design.md`

## Global Constraints

- Branch `feat/config-repair`, from `origin/main`. Commit as Gekkotron:
  `git -c user.name=Gekkotron -c user.email=60887050+Gekkotron@users.noreply.github.com commit …`,
  messages ending with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Problem messages keep today's exact text (`[weather] city is required when weather is enabled`, …).
- Section tags, exactly: `advanced` (topics, watchdog, alarm), `climate`, `weather` (refresh
  minutes), `location` (weather city/country, flows latitude/longitude), `solcast`.
- Repair mode never starts MQTT, the engine, history or any service, and never resets a value.
- Repair-mode refusals answer **409** with the text `fix the settings listed first`.
- A refused settings save answers 422 with every problem's message joined by `"\n"`.
- `/health` in repair mode answers `{"status": "repair"}`.
- Every user-facing web string goes through `crates/nidoo-web/src/i18n/` (en and fr).
- No Docker. Browser tests run one file at a time (Task 4 gives the command), never `wasm-pack test`.
- Native checks: `cargo test -p nidoo --no-fail-fast` and `cargo test -p nidoo-web` (not `--lib`
  only: the `bare_text` test lives in `tests/`). If `nidoo` fails to compile on a missing
  `crates/nidoo-web/dist`, run `mkdir -p crates/nidoo-web/dist`. `tts_speech::expired_or_unknown_is_404`
  is a known flake.
- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all` before each commit.

## Review Focus

- **A save in repair mode that fixes nothing:** a `PUT` whose own section is clean but another
  section is still broken must save and restart, and the hub comes back in repair mode. It must not
  answer 422. Test in Task 3: `repair_save_of_a_clean_section_restarts_back_into_repair`.
- **The weather city problem is fixed from the location form:** a weather `PUT` must be accepted
  while the `location`-tagged city problem remains. Test in Task 3:
  `repair_weather_save_ignores_the_location_problem`.
- **Normal running is unchanged:** a `PUT` in run mode that leaves any problem, in any section, is
  still refused. Test in Task 3: `run_mode_save_with_a_problem_elsewhere_is_refused`.
- **Several problems in one section all show:** the Solcast validator has five sequential checks
  that used to short-circuit. Test in Task 1: `solcast_reports_every_problem`.
- **Invalid JSON in the advanced editor** must show an error and send no request. Test in Task 4:
  `advanced_editor_rejects_bad_json_without_saving`.

---

### Task 1: Every problem, tagged with its section

**Files:**
- Modify: `crates/nidoo-api/src/setup.rs` (new type; re-export from `crates/nidoo-api/src/lib.rs`)
- Modify: `crates/nidoo/src/config.rs:98-118, 332-360, 491-520, 576-635, 650-672, 725-775, 885-895`
- Modify: `crates/nidoo/src/setup/settings.rs:290-295` and its callers in `settings.rs` and `setup/routes.rs` (`finish_write`)
- Modify: `crates/nidoo/src/main.rs:165-166`
- Test: the existing `#[cfg(test)]` modules in `crates/nidoo/src/config.rs`

**Interfaces:**
- Produces:
  - `nidoo_api::ConfigProblem { pub section: String, pub message: String }`, deriving
    `Debug, Clone, PartialEq, Eq, Serialize, Deserialize`.
  - On each of `TopicsConfig`, `WatchdogConfig`, `AlarmConfig`, `ClimateConfig`, `WeatherConfig`,
    `SolcastConfig`, `FlowsConfig`: `pub fn problems(&self) -> Vec<ConfigProblem>`. Each runs every
    check and keeps going. `validate(&self) -> Result<(), String>` stays, as `Err` of the messages
    joined by `"\n"`, so the existing tests and callers keep working.
  - `Config::validate_all(&self) -> Result<(), Vec<ConfigProblem>>`, in today's order: topics,
    flows, watchdog, climate, alarm, weather, solcast.
  - `setup::settings::check_boot(file: &HubFile, sections: &Sections) -> Result<(), Vec<ConfigProblem>>`.
  - `pub fn joined(problems: &[ConfigProblem]) -> String` in `config.rs`: the messages, one per line.

- [ ] **Step 1: Write the failing tests** in `config.rs`:
  - `solcast_reports_every_problem`: enabled, `sites = ["", "a b"]`, `daily_limit = 1`,
    `api_key = Some(" ")` gives 4 problems: an empty id, the characters rule, the daily limit
    ("must be at least the number of sites (2)") and "the API key is empty". All have section
    `solcast`.
  - `weather_city_is_a_location_problem`: enabled, `city = ""`, `refresh_minutes = 5` gives
    `[("location", "[weather] city is required…"), ("weather", "[weather] refresh_minutes is 5…")]`.
  - `validate_all_reports_every_section`: a `Config::default()` with `alarm.prefix = "#"`,
    `climate.enabled = true`, `climate.prefix = "/"`, and `flows.latitude = Some(95.0)`,
    `flows.longitude = Some(0.0)`. It gives sections `["location", "climate", "advanced"]`, in that
    order.
  - `watchdog_reports_gateway_and_acl`: gateway enabled with an empty prefix, and ACL enabled with
    `source = Topic` and an empty `log_topic`, give 2 `advanced` problems.

- [ ] **Step 2: Run them to see them fail**
  Run: `cargo test -p nidoo --lib config` Expected: compile errors (`problems`, `ConfigProblem` missing).

- [ ] **Step 3: Implement** the type, the `problems()` methods, `validate()` as their wrapper,
  `validate_all`, `joined` and `check_boot`. `SolcastConfig::problems` runs the key check
  (`read_key`) after the site checks, and adds its error when there is one. In the weather checks,
  city and country are `location`; the refresh bounds are `weather`.

- [ ] **Step 4: Keep the callers' behaviour.** In `write_section` and `finish_write`, the refusal stays a 422 whose message is
  `joined(&problems)`. Repair-mode rules come in Task 3. In `main.rs`:
  `.map_err(|p| anyhow::anyhow!("invalid config:\n{}", joined(&p)))?`. That line goes in Task 2.

- [ ] **Step 5: Run the tests**
  Run: `cargo test -p nidoo --lib config && cargo test -p nidoo --test config --test setup_http`
  Expected: PASS.

- [ ] **Step 6: Commit** `feat(config): report every validation problem with its section`

### Task 2: Repair boot mode

**Files:**
- Modify: `crates/nidoo/src/setup/mod.rs:33-41` (`Mode`), `:54-89` (`SetupCtx`)
- Modify: `crates/nidoo/src/setup/boot.rs:25-99` (`Boot`, `resolve`)
- Modify: `crates/nidoo/src/setup/banner.rs` (repair banner)
- Modify: `crates/nidoo/src/http/mod.rs:73-91` (`/health`)
- Modify: `crates/nidoo/src/main.rs` (dispatch, `run_repair`)
- Modify: every exhaustive `match` on `Mode` (`setup/settings.rs:66-72`, `setup/routes.rs:221-226`, …): the compiler lists them
- Test: `crates/nidoo/src/setup/boot/tests.rs`, `crates/nidoo/tests/setup_http.rs`

**Interfaces:**
- Consumes: `Config::validate_all`, `ConfigProblem`, `joined` (Task 1).
- Produces:
  - `Mode::Repair`.
  - `SetupCtx.problems: Vec<ConfigProblem>`, empty from `SetupCtx::new`. Set it with
    `pub fn with_problems(self, problems: Vec<ConfigProblem>) -> SetupCtx`.
  - `Boot::Repair(Arc<SetupCtx>)`. `resolve` returns it when `assemble(&file, &sections).validate_all()`
    fails. The ctx keeps `file`, `db` and `sections` as `Boot::Run` would.
  - `banner::log_repair_banner(bind: &str)`, which logs through `log_lines(bind, "fix the settings of")`.

- [ ] **Step 1: Write the failing tests**
  - In `boot/tests.rs`, `invalid_settings_boot_into_repair`: a complete `hub.json`, plus a
    settings cache whose `advanced.alarm.prefix` is `"#"`. `resolve` gives `Boot::Repair(ctx)`, with
    `ctx.mode == Mode::Repair` and one `advanced` problem. Follow the existing tests there that boot
    from the cached copy with no database.
  - In `setup_http.rs`, `health_in_repair_mode`: `serve(Mode::Repair, …)` answers `/health` with
    `{"status": "repair"}`.

- [ ] **Step 2: Run them to see them fail**
  Run: `cargo test -p nidoo --lib boot && cargo test -p nidoo --test setup_http health_in_repair_mode`
  Expected: compile errors (`Mode::Repair`, `Boot::Repair` missing).

- [ ] **Step 3: Implement**
  - The `Mode`, `SetupCtx`, `Boot` and `resolve` changes.
  - In `main.rs`, `Boot::Repair(ctx) => return run_repair(ctx, stop).await`. `run_repair` logs each
    problem with `tracing::error!(section = %p.section, "{}", p.message)`, then does what
    `run_restore` does, using `log_repair_banner`.
  - The `validate_all` call left in `main` (now unreachable for bad settings) keeps Task 1's
    `invalid config:\n…` text.
  - `/health` answers `"repair"` for `Mode::Repair` and `"setup"` otherwise: the router needs
    `ctx.mode`.
  - In the `Mode` matches: `not_running` gives `None` for `Repair`, and the status mode string is
    `"repair"`. Any other arm refuses (Task 3 settles them).

- [ ] **Step 4: Run the tests**
  Run: `cargo test -p nidoo --lib boot && cargo test -p nidoo --test setup_http` Expected: PASS.

- [ ] **Step 5: Commit** `feat(setup): boot into repair mode when the settings fail validation`

### Task 3: Repair-mode API rules

**Files:**
- Modify: `crates/nidoo-api/src/setup.rs:259-273` (`SetupStatus`)
- Modify: `crates/nidoo/src/setup/routes.rs` (`status`, `finish_write`, the setup writes and tests, `mobile_code`)
- Modify: `crates/nidoo/src/setup/restore_routes.rs` (`put_restore` refusal, if it lives there)
- Modify: `crates/nidoo/src/setup/settings.rs:297-390` (`write_section`)
- Test: `crates/nidoo/tests/setup_http.rs`

**Interfaces:**
- Consumes: `Mode::Repair`, `SetupCtx.problems`, `check_boot` (Tasks 1–2).
- Produces:
  - `SetupStatus.problems: Vec<ConfigProblem>`, with `#[serde(default)]`. It is `ctx.problems`
    in repair mode and empty otherwise.
  - `fn accepts(mode: Mode, edited: &str, problems: &[ConfigProblem]) -> bool` in `settings.rs`.
    In `Run` it is true only when `problems` is empty. In `Repair` it is true when no problem has
    `section == edited`.
  - `finish_write` takes the section its write edits. The location PUT passes `"location"`, and the
    other writes are refused in repair mode before they reach it.

- [ ] **Step 1: Write the failing tests** in `setup_http.rs`. Each serves `Mode::Repair` over
  sections with an `advanced` problem (`alarm.prefix = "#"`) and a `weather` problem
  (`refresh_minutes = 5`), and counts restarts.
  - `status_in_repair_mode_lists_the_problems`: `GET /api/v1/setup` gives `mode == "repair"` and
    both problems.
  - `repair_save_fixing_its_section_restarts`: a `PUT /api/v1/settings/weather` with
    `refresh_minutes = 60` gives 200 and one restart.
  - `repair_save_of_a_clean_section_restarts_back_into_repair`: a valid `PUT /api/v1/settings/climate`
    gives 200 and one restart, even though the other two problems remain.
  - `repair_save_leaving_its_own_problem_is_refused`: `PUT advanced`, still with `"#"`, gives 422,
    the message contains `[alarm] prefix`, and there is no restart.
  - `repair_weather_save_ignores_the_location_problem`: weather on with an empty city. A weather
    `PUT` with `refresh_minutes = 60` gives 200.
  - `repair_location_put_is_checked`: `flows` latitude 95 in `hub.json`. A good location `PUT`
    gives 200 and a restart. Also add a unit test of `accepts(Mode::Repair, "location", …)`.
  - `repair_refuses_the_setup_writes`: the MQTT and database PUTs and tests, `step`, `finish`,
    restore and `mobile-code` each give 409 `fix the settings listed first`.
  - `run_mode_save_with_a_problem_elsewhere_is_refused`: in `Mode::Run` with the `advanced`
    problem, a valid weather `PUT` gives 422.

- [ ] **Step 2: Run them to see them fail**
  Run: `cargo test -p nidoo --test setup_http repair` Expected: FAIL.

- [ ] **Step 3: Implement** `accepts`, the `problems` field, the repair-mode branch in
  `write_section` and `finish_write`, and the 409 refusals. `finish_write` runs `check_boot` when
  the mode is `Run` **or** `Repair` (today `Run` only). It filters the problems through `accepts`.

- [ ] **Step 4: Run the tests**
  Run: `cargo test -p nidoo --test setup_http && cargo test -p nidoo --lib setup` Expected: PASS.

- [ ] **Step 5: Commit** `feat(setup): fix the settings section by section in repair mode`

### Task 4: Web repair page

**Files:**
- Create: `crates/nidoo-web/src/setup/repair.rs` (`RepairScreen`, `AdvancedJsonForm`)
- Create: `crates/nidoo-web/src/i18n/repair.rs` (texts, en and fr, following `i18n/setup.rs`)
- Modify: `crates/nidoo-web/src/setup/mod.rs:159-188` (`SetupApp` route, `setup_only`, redirects)
- Modify: `crates/nidoo-web/src/i18n/mod.rs` (module)
- Test: `crates/nidoo-web/src/setup/mod.rs` unit tests; create `crates/nidoo-web/tests/setup_repair.rs`

**Interfaces:**
- Consumes: `SetupStatus.problems`, `mode == "repair"` (Task 3), and the existing forms:
  `basic::{WeatherForm, ClimateForm}`, `keys::SolcastForm` (each takes `applying_target: String`),
  `welcome::LocationForm(initial, applying_target, on_saved, wizard)`, and
  `api::setup::{get_section, put_section, SaveError}`.
- Produces:
  - `setup_only` is true for `"repair"`.
  - `pub fn setup_home(status: &SetupStatus) -> &'static str` gives `"/repair"` in repair mode and
    `"/setup"` otherwise. `ToSetup` and `redirects_to_setup` send to it, and `/repair` is never
    redirected in repair mode.
  - `RepairScreen`: a heading and the pause line from the spec. Below them, one card per section
    in the order the problems came, listing that section's messages. A "Fix" button opens that
    section's form below the list:
    - `weather`, `climate`, `solcast`: their forms.
    - `location`: `LocationForm` with `initial = status.location`.
    - `advanced`: `AdvancedJsonForm`.
    - Any other section: the messages only, with a line saying to fix it in `hub.json` and restart.

    Every form gets `applying_target = "/repair"`.
  - `AdvancedJsonForm`: a monospace textarea with the pretty-printed `GET advanced`, and a Save
    button. Text that doesn't parse shows an error and sends nothing. A save goes through
    `put_section("advanced", …)`: `Ok` hands over to `Applying` with target `/repair`, and
    `SaveError::Refused(msg)` shows `msg` with its line breaks kept.

- [ ] **Step 1: Write the failing tests**
  - Unit tests in `setup/mod.rs`, beside the existing ones: `repair_mode_sends_every_path_to_repair`
    (`redirects_to_setup` is true for `/`, `/settings` and `/setup`, `setup_home` is `/repair`, and
    `/repair` itself is not redirected) and `setup_only` true for `"repair"`.
  - Browser tests in `tests/setup_repair.rs`, using `fetch_stub` and `Root` the way
    `tests/setup_boot.rs` does, with a status of `mode: "repair"` and two problems (`advanced`,
    `weather`):
    - `repair_page_lists_problems_by_section`: two cards, both messages shown.
    - `fix_opens_the_section_form`: clicking Fix on `weather` shows the weather form.
    - `advanced_editor_rejects_bad_json_without_saving`: typing `{` and saving shows an error, and
      the stub records no PUT.
    - `advanced_editor_shows_a_refusal`: the stub answers 422 `"[alarm] prefix…"`, and the text is
      shown.

- [ ] **Step 2: Run them to see them fail**
  Run: `cargo test -p nidoo-web --lib setup` (unit). Browser, one file:
  ```
  C=~/Library/Caches/.wasm-pack
  CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=$C/wasm-bindgen-cargo-install-0.2.129/wasm-bindgen-test-runner \
  CHROMEDRIVER=$C/chromedriver-<the dir whose --version major matches Chrome>/chromedriver \
  cargo test -p nidoo-web --target wasm32-unknown-unknown --test setup_repair
  ```
  Check the runner version against `wasm-bindgen` in `Cargo.lock`. Expected: FAIL.

- [ ] **Step 3: Implement** the page, the editor, the texts and the routing.

- [ ] **Step 4: Run the tests.** The same commands, plus `cargo test -p nidoo-web` (native, with
  `bare_text`) and the existing browser files `setup_boot` and `setup_done`. Expected: PASS. Then
  `rm ~/dev-scratch/cargo-target/wasm32-unknown-unknown/debug/deps/*.wasm`.

- [ ] **Step 5: Commit** `feat(web): repair page for settings that fail validation`

### Task 5: Docs and TODOS

**Files:**
- Modify: `docs/users/system-health.md` (a "Repair mode" section: why the hub is in it, and what to do)
- Modify: `docs/reference/http-api.md` (the `mode` value `"repair"`, `problems`, `/health` `"repair"`, the 409 refusals)
- Modify: `docs/contributors/architecture.md` (the fourth boot mode)
- Modify: `TODOS.md:125` (check the item with a one-line summary and a link to the spec, noting that `check-config` was dropped because the config lives in the database)

- [ ] **Step 1: Write the docs** in the existing pages' style, from the spec.
- [ ] **Step 2: Run** `cargo test -p nidoo --no-fail-fast` and `cargo test -p nidoo-web`. Some doc
  tests check the route lists. Expected: PASS.
- [ ] **Step 3: Commit** `docs: config repair mode`
