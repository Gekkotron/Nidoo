# Electricity Prices and Cost Report Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Store dated electricity price periods and a house currency in the home settings, show a day's cost on the Energy page, and add a yearly cost report page, with REST and MCP access.

**Architecture:** Price periods live in the retained home-settings document beside the off-peak windows. A day's cost is computed from the grid day's exact totals. Ranges (months and years) are computed from `history_hourly` increases, split by the off-peak windows of each local day, by a pure function fed by one DB pass. The web gets a settings block, one line on the grid-day card, and a new `/energy/report` page.

**Tech Stack:** Rust; axum hub (`crates/nidoo`), rmcp tools, sqlx + TimescaleDB, `chrono`/`chrono-tz`; Leptos/wasm web (`crates/nidoo-web`); shared types in `crates/nidoo-api` and `crates/nidoo-core`.

**Spec:** `docs/superpowers/specs/2026-12-14-electricity-prices-design.md`

## Global Constraints

- Work on branch `feat/electricity-prices` cut from `origin/main`; commit as Gekkotron: `git -c user.name=Gekkotron -c user.email=60887050+Gekkotron@users.noreply.github.com commit …`. Card T-060.
- Prices include tax. Amounts show 2 decimals, prices per kWh 4. Zero-decimal currencies (JPY) are out of scope.
- `currency` is three uppercase letters; `prices` without a `currency` is refused; `supplier` ≤ 60 characters; every price finite and ≥ 0; no two periods share a `since`.
- `prices` absent from a saved document keeps the stored list; `[]` clears it. `currency` absent keeps the stored one.
- A row covering under 95 % of its expected hours is partial. Ranges over 400 days, or `to` before `from`, are refused; `to` is capped at today.
- Days, months and days-in-month are house-local (the hub zone).
- Every web string goes through `crates/nidoo-web/src/i18n` in French and English; run `cargo test -p nidoo-web` (not only `--lib`) so `tests/bare_text.rs` runs.
- Never name the music server anywhere (`brand-check.sh` fails CI).
- No Docker on the Mac. DB tests skip locally without Postgres; CI runs them.

## Review Focus

1. A period starting mid-month: that month's subscription is split by day between the two periods (Task 5, `subscription_splits_mid_month`).
2. Today inside the current month: hours not yet elapsed must not count as missing, or every current month reads partial (Task 5, `today_is_not_partial`).
3. DST days (23 or 25 local hours) must not read partial or miscount off-peak minutes (Task 5, `dst_day_expected_hours`).
4. An older client saving the settings without `prices` must not erase them (Task 3, `next_document_keeps_prices_when_absent`).
5. Last year's comparison over 29 February (Task 10, `year_ranges_handles_feb_29`).

---

### Task 1: Price periods in core

**Files:**
- Create: `crates/nidoo-core/src/energy/price.rs`, `crates/nidoo-core/src/energy/price/tests.rs`
- Modify: `crates/nidoo-core/src/energy/mod.rs` (add `mod price; pub use price::*;`)

**Interfaces:**
- Produces:
  - `pub struct PricePeriod { pub since: String, pub supplier: Option<String>, pub peak_kwh: f64, pub off_peak_kwh: Option<f64>, pub subscription_month: f64, pub export_kwh: f64 }`. It derives `Clone, Debug, PartialEq, Serialize, Deserialize` and `cfg_attr(feature = "schemars", derive(schemars::JsonSchema))` like `OffPeakWindow`. `supplier` and `off_peak_kwh` use `serde(default, skip_serializing_if = "Option::is_none")`; `subscription_month` and `export_kwh` use `serde(default)`.
  - `pub fn validate_currency(code: &str) -> Result<(), String>`
  - `pub fn validate_prices(prices: &[PricePeriod], currency: Option<&str>) -> Result<(), String>`
  - `pub fn sort_prices(prices: &mut [PricePeriod])` (by `since`)
  - `pub fn price_on(prices: &[PricePeriod], day: NaiveDate) -> Option<&PricePeriod>` (the period with the greatest `since` ≤ `day`; order-independent)
  - `pub fn subscription_for_day(p: &PricePeriod, day: NaiveDate) -> f64` (`subscription_month` ÷ days in `day`'s month)
  - `pub struct CostParts { pub off_peak: f64, pub peak: f64, pub subscription: f64, pub export: f64 }` with `pub fn total(&self) -> f64` (= off_peak + peak + subscription − export) and `Default`
  - `pub fn energy_cost(p: &PricePeriod, off_peak_kwh: f64, peak_kwh: f64, export_kwh: f64) -> CostParts` (subscription 0; off-peak kWh at `off_peak_kwh.unwrap_or(peak_kwh)`)
  - `pub fn solar_saving(p: &PricePeriod, used_off_peak_kwh: f64, used_peak_kwh: f64) -> f64`

- [ ] **Step 1: Write the failing tests** in `price/tests.rs`:
  - `price_on_before_first_is_none`: periods since `2025-08-01` and `2026-02-01`; `price_on(…, 2025-07-31)` is `None`.
  - `price_on_change_date_uses_new_period`: `2026-02-01` returns the `2026-02-01` period; `2026-01-31` returns the 2025 one; the periods are passed in reverse order.
  - `single_price_charges_off_peak_at_peak`: `peak_kwh 0.20`, `off_peak_kwh None`, `energy_cost(p, 2.0, 3.0, 0.0)` gives off_peak 0.40 and peak 0.60.
  - `export_income_lowers_total`: `export_kwh 0.10`, 5 kWh exported, total = off_peak + peak − 0.50.
  - `subscription_prorates_by_days_in_month`: `15.39` per month gives `15.39/28` on 2026-02-10, `15.39/31` on 2026-01-10, `15.39/29` on 2028-02-10.
  - `validate_messages`: each of these returns `Err` starting with the quoted text: bad date `"prices: period 2: since"`; duplicate date `"prices: two periods start on 2026-02-01"`; negative or NaN price `"prices: period 1: prices must be"`; supplier of 61 chars `"prices: period 1: supplier"`; periods with `currency None` `"prices need a currency"`; `validate_currency("eur")` `"currency must be a three-letter code"`. An empty list with no currency is `Ok`.

- [ ] **Step 2: Run them, expect FAIL** (unresolved items): `cargo test -p nidoo-core energy::price`
- [ ] **Step 3: Implement** the items above in `price.rs`. Period numbers in messages are 1-based, as in `validate_windows`.
- [ ] **Step 4: Run them, expect PASS:** `cargo test -p nidoo-core energy::price`
- [ ] **Step 5: Commit** `feat(core): electricity price periods (T-060)`

### Task 2: API types

**Files:**
- Modify: `crates/nidoo-api/src/home.rs` (re-export `PricePeriod`; new fields; tests in its `mod tests`)
- Create: `crates/nidoo-api/src/cost.rs` (+ `mod tests` inside)
- Modify: `crates/nidoo-api/src/history.rs` (`GridDay.cost`), `crates/nidoo-api/src/lib.rs` (re-exports)

**Interfaces:**
- Consumes: `nidoo_core::energy::PricePeriod`.
- Produces:
  - `HomeSettings.prices: Option<Vec<PricePeriod>>` and `HomeSettings.currency: Option<String>`, both `serde(default, skip_serializing_if = "Option::is_none")`, with doc comments taken from spec §1. Also `pub fn price_periods(&self) -> &[PricePeriod]` (empty when `None`).
  - In `cost.rs`:
    - `DayCost { currency: String, supplier: Option<String>, off_peak: f64, peak: f64, subscription: f64, export: f64, total: f64 }`
    - `enum CostPer { Day, #[default] Month }` (lowercase serde, plus `parse(&str) -> Option<Self>`)
    - `CostKwh { off_peak: f64, peak: f64, export: f64, solar: Option<f64>, solar_used: Option<f64> }`
    - `CostAmounts { off_peak: f64, peak: f64, subscription: f64, export: f64, total: f64 }`
    - `CostRow { start: String, kwh: CostKwh, cost: Option<CostAmounts>, solar_saving: Option<f64>, supplier: Option<String>, hours_covered: u32, hours_expected: u32 }`
    - `CostTotals { kwh: CostKwh, cost: Option<CostAmounts>, solar_saving: Option<f64>, days_without_price: u32, hours_covered: u32, hours_expected: u32 }`
    - `EnergyCost { from: String, to: String, per: CostPer, currency: Option<String>, rows: Vec<CostRow>, totals: CostTotals }`

    All of these derive `Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema`.
  - `GridDay.cost: Option<DayCost>` with `serde(default, skip_serializing_if = "Option::is_none")`.

- [ ] **Step 1: Write the failing tests:** `home_settings_without_prices_parses` (an old JSON document deserializes with `prices: None, currency: None`); `prices_absent_are_not_serialized`; `grid_day_omits_cost_when_none`; `cost_per_parses` (`"day"`, `"month"`, `"week"` → None).
- [ ] **Step 2: Run, expect FAIL:** `cargo test -p nidoo-api`
- [ ] **Step 3: Add the types and fields.** Fix every `GridDay { … }` and `HomeSettings { … }` literal the compiler reports (`cargo check --workspace --tests`) with `cost: None` / `prices: None, currency: None`.
- [ ] **Step 4: Run, expect PASS:** `cargo test -p nidoo-api && cargo check --workspace --tests`
- [ ] **Step 5: Commit** `feat(api): price periods, currency and cost types (T-060)`

### Task 3: Hub saves and validates prices

**Files:**
- Modify: `crates/nidoo/src/home.rs` (`validate`, `next_document`), `crates/nidoo/src/home/tests.rs`, `crates/nidoo/tests/home_settings.rs`, `crates/nidoo/src/mcp/mod.rs` (instructions text naming the new fields)

**Interfaces:**
- Consumes: `validate_prices`, `validate_currency`, `sort_prices` (Task 1); `HomeSettings.prices/currency` (Task 2).
- Produces: the stored document always has `prices` sorted; `prices: incoming.prices.or(current.prices)`, `currency: incoming.currency.or(current.currency)`.

- [ ] **Step 1: Write the failing unit tests** in `home/tests.rs`: `next_document_keeps_prices_when_absent`; `next_document_clears_prices_with_empty_list`; `next_document_keeps_currency_when_absent`; `next_document_sorts_prices`; `validate_rejects_prices_without_currency` (message starts `prices need a currency`); `validate_checks_the_merged_document` (stored currency EUR, incoming prices with no currency field → accepted, because validation runs on the document `next_document` returns).
- [ ] **Step 2: Run, expect FAIL:** `cargo test -p nidoo --lib home`
- [ ] **Step 3: Implement.** In `Hub::set_home_settings`, build the next document first, then validate it: today the order is the reverse, and the last test above requires the change. Validate `currency` when set, and the prices against the merged currency.
- [ ] **Step 4: Add the integration test** `mcp_set_home_settings_round_trips_prices` in `tests/home_settings.rs`, next to `mcp_set_and_get_home_settings`: set two periods out of order plus `currency: "EUR"`, read back sorted; then save without `prices` and check they are still there.
- [ ] **Step 5: Run, expect PASS:** `cargo test -p nidoo --lib home && cargo test -p nidoo --test home_settings`
- [ ] **Step 6: Commit** `feat(hub): store and validate price periods (T-060)`

### Task 4: Cost of a grid day

**Files:**
- Modify: `crates/nidoo/src/history/query.rs` (`DayInput`, `build_grid_day`, `grid_day`), `crates/nidoo/src/history/query/tests.rs`, `crates/nidoo/src/http/api/history.rs` (`history_grid_day`), `crates/nidoo/src/mcp/tools.rs` (`get_grid_day` doc and call)

**Interfaces:**
- Consumes: `price_on`, `energy_cost`, `subscription_for_day` (Task 1); `DayCost` (Task 2).
- Produces:
  - `DayInput` gains `prices: &'a [PricePeriod]` and `currency: Option<&'a str>`.
  - `grid_day(…)` gains the same two parameters after `device`.
  - `pub fn day_cost(prices: &[PricePeriod], currency: Option<&str>, date: NaiveDate, totals: &GridTotals) -> Option<DayCost>`: `None` without a currency or a period. Each amount is rounded to 4 decimals with the existing `round3`-style helper (add `round4` beside it).

- [ ] **Step 1: Write the failing tests** in `query/tests.rs`:
  - `day_cost_with_prices`: totals off 2.0, peak 3.0, export 1.0; period HC 0.1387, HP 0.1807, subscription 15.39, export 0; date 2026-02-10. Expect off_peak 0.2774, peak 0.5421, subscription ≈ 0.5496, total ≈ 1.3691.
  - `day_cost_none_without_currency`
  - `day_cost_none_before_first_period`
  - `build_grid_day_carries_cost`: an existing `build_grid_day` fixture, with prices and currency, has `cost.is_some()`.
- [ ] **Step 2: Run, expect FAIL:** `cargo test -p nidoo --lib history::query`
- [ ] **Step 3: Implement.** In both callers pass `s.price_periods()` and `s.currency.as_deref()` from one `hub.home_settings()` snapshot. Add a sentence to the `get_grid_day` tool doc about `cost`.
- [ ] **Step 4: Run, expect PASS:** `cargo test -p nidoo --lib history::query && cargo test -p nidoo --test history_db` (DB tests skip locally)
- [ ] **Step 5: Commit** `feat(hub): cost of a grid day (T-060)`

### Task 5: Cost over a range (pure)

**Files:**
- Create: `crates/nidoo/src/history/cost.rs`, `crates/nidoo/src/history/cost/tests.rs`
- Modify: `crates/nidoo/src/history/mod.rs` (`pub mod cost;`)

**Interfaces:**
- Consumes: Task 1 functions; `EnergyCost`, `CostRow`, `CostTotals`, `CostPer` (Task 2); `windows_for`, `is_off_peak`, `OffPeakEntry` (core tariff); `local_date`, `day_bounds` (from `history::query`).
- Produces:
  - `pub struct HourKwh { pub start: Micros, pub kwh: f64 }` (an hour bucket, already scaled to kWh and summed over counters)
  - `pub struct CostInput<'a> { pub zone: Tz, pub from: NaiveDate, pub to: NaiveDate /* inclusive */, pub per: CostPer, pub now: Micros, pub history: &'a [OffPeakEntry], pub prices: &'a [PricePeriod], pub currency: Option<&'a str>, pub bought: &'a [HourKwh], pub sold: &'a [HourKwh], pub solar: Option<&'a [HourKwh]> }`
  - `pub fn off_peak_share(zone: Tz, history: &[OffPeakEntry], hour_start: Micros) -> f64`: the share of the hour's minutes inside the windows of its local day, counted minute by minute in local time.
  - `pub fn build_cost(input: &CostInput) -> EnergyCost`
  - Rules, from spec §3 and §7:
    - Rows are local days, or months clipped to `[from, to]`; `start` is the first day of each row.
    - Bought kWh × share goes to off-peak and the rest to peak; sold goes to export.
    - `solar_used = max(0, solar − sold)` per hour.
    - Each day uses `price_on(day)`. The subscription counts every day up to today included that has a period.
    - `cost` is `None` when the currency is unset; in a row it is also `None` when no day of the row has a price.
    - `hours_expected` = local hours from the row's start to `min(row end, now)`; `hours_covered` = distinct bought buckets in the row.
    - `supplier` = the period in force on the row's last counted day.
    - `days_without_price` counts days (up to today) with no period, or every day when the currency is unset.

- [ ] **Step 1: Write the failing tests** in `cost/tests.rs` (zone `Europe/Paris`; windows 01:34–07:04 and 12:04–14:34):
  - `off_peak_share_partial_hours`: local hours 01:00 → 26/60, 07:00 → 4/60, 12:00 → 56/60, 14:00 → 34/60, 10:00 → 0, 03:00 → 1.
  - `month_rows_span_two_periods`: January at 1 kWh every hour, period A from 01-01 (HP 0.20) and B from 01-16 (HP 0.30, no off-peak price): row cost = 15 days × A + 16 days × B.
  - `subscription_splits_mid_month`: the same two periods with subscriptions 15 and 16: row subscription = 15/31×15 + 16/31×16.
  - `subscription_whole_month_equals_fee`: one period, full January → 15.39 within 1e-9.
  - `counts_days_without_price`: range from 2025-12-25 with the first period on 2026-01-01 → `days_without_price` 7.
  - `no_currency_has_no_amounts`: every `cost` is `None`, and kWh are filled.
  - `clamps_solar_used`: an hour with solar 0.2 and sold 0.5 → solar_used 0 for that hour.
  - `today_is_not_partial`: `now` at 10:30 on the 14th of a month with every elapsed hour present → `hours_covered == hours_expected`.
  - `dst_day_expected_hours`: per day over 2026-03-29 and 2026-10-25 → `hours_expected` 23 and 25.
  - `day_rows_per_day`: `per=Day` over 3 days → 3 rows with starts `2026-01-01`, `01-02`, `01-03`.
- [ ] **Step 2: Run, expect FAIL:** `cargo test -p nidoo --lib history::cost`
- [ ] **Step 3: Implement** `off_peak_share` and `build_cost`. Use one pass over the buckets keyed by local date, then fold the days into rows. Round amounts to 4 decimals at the end only.
- [ ] **Step 4: Run, expect PASS:** `cargo test -p nidoo --lib history::cost`
- [ ] **Step 5: Commit** `feat(hub): energy cost over a range (T-060)`

### Task 6: Cost endpoint, MCP tool, solar counters, docs

**Files:**
- Modify: `crates/nidoo-core/src/energy/meters.rs` (+ its `meters/tests.rs`), `crates/nidoo/src/home.rs` (`Hub::solar_counters`)
- Modify: `crates/nidoo/src/history/cost.rs` (async `energy_cost`)
- Create: `crates/nidoo/src/http/api/energy.rs`; modify `crates/nidoo/src/http/api.rs` (route `/energy/cost`)
- Modify: `crates/nidoo/src/mcp/tools.rs`, `crates/nidoo/src/mcp/params.rs`, `crates/nidoo/tests/mcp.rs` (`EXPECTED_TOOLS`), `docs/reference/http-api.md`, `docs/reference/mcp-tools.md`
- Test: `crates/nidoo/tests/history_db.rs`, `crates/nidoo/tests/http.rs`

**Interfaces:**
- Consumes: `build_cost`, `CostInput`, `HourKwh` (Task 5); `Db::hourly`; `GridCounters`.
- Produces:
  - `EnergyMeters::solar_counters(all: &[EnergyEntity]) -> Vec<(String, f64)>`: each `Solar`-role entity's `meter_for` counter with its kWh factor, sorted and deduplicated.
  - `Hub::solar_counters(&self) -> Vec<(String, f64)>`
  - `pub async fn energy_cost(h: &History, counters: &GridCounters, solar: &[(String, f64)], history: &[OffPeakEntry], prices: &[PricePeriod], currency: Option<&str>, from: NaiveDate, to: NaiveDate, per: CostPer, now: Micros) -> Result<EnergyCost, HistoryError>`
  - `pub fn check_range(from: NaiveDate, to: NaiveDate, today: NaiveDate) -> Result<NaiveDate, HistoryError>`: returns `to` capped at today. Errors are `BadRequest("to is before from")`, `BadRequest("range over 400 days")` and `BadRequest("from is in the future")`. It runs before any DB access.
  - `GET /api/v1/energy/cost?from=YYYY-MM-DD&to=YYYY-MM-DD&per=day|month` (per defaults to month) → `EnergyCost`.
  - MCP `get_energy_cost` (read-only) with `GetEnergyCostParams { from: String, to: String, per: Option<CostPer> }`.

- [ ] **Step 1: Write the failing tests:**
  - `solar_counters_pick_the_solar_meter` in `meters/tests.rs`.
  - `check_range_*` unit tests in `cost/tests.rs`: reversed, 401 days, `to` capped.
  - `get_energy_cost_is_listed_read_only` in `tests/mcp.rs`, mirroring `get_grid_day_is_listed_read_only`, with `"get_energy_cost"` added to `EXPECTED_TOOLS`.
  - `energy_cost_rejects_reversed_range` in `tests/http.rs` → 400 (parameters are checked before `require_history`).
  - `energy_cost_spans_two_periods` in `tests/history_db.rs` (DB): seed hourly counter rows for January, two periods; check the row totals.
- [ ] **Step 2: Run, expect FAIL:** `cargo test -p nidoo-core meters && cargo test -p nidoo --lib history::cost && cargo test -p nidoo --test mcp && cargo test -p nidoo --test http`
- [ ] **Step 3: Implement.** Read `Db::hourly` for each counter over `[day_start(from), day_end(to))`. Multiply `increase` by the counter's factor and sum per bucket start into `HourKwh` lists. The handler and the tool share `energy_cost`. Document the endpoint and tool in both reference docs in the same style as `grid_day`; `tests/http_docs.rs` checks the coverage.
- [ ] **Step 4: Run, expect PASS:** the Step 2 commands, plus `cargo test -p nidoo --test http_docs` and `cargo test -p nidoo --test history_db`.
- [ ] **Step 5: Commit** `feat(hub): GET /energy/cost and get_energy_cost (T-060)`

### Task 7: Money formatting in the web

**Files:**
- Create: `crates/nidoo-web/src/money.rs`, `crates/nidoo-web/src/money/tests.rs`; modify `crates/nidoo-web/src/lib.rs` (`pub mod money;`)

**Interfaces:**
- Produces:
  - `pub fn money(lang: Lang, amount: f64, currency: &str) -> String`
  - `pub fn unit_price(lang: Lang, price: f64, currency: &str) -> String`
  - `pub fn currency_symbol(code: &str) -> Option<&'static str>` (EUR €, USD $, GBP £; everything else `None`, shown as its code)

- [ ] **Step 1: Write the failing tests:**
  - `money(Fr, 3.42, "EUR")` = `"3,42 €"`; `money(En, 3.42, "EUR")` = `"€3.42"`.
  - `money(Fr, 1234.5, "EUR")` uses the French thousands separator that the crate's existing number formatting already uses.
  - `money(En, 3.42, "CHF")` = `"CHF 3.42"`; `money(Fr, 3.42, "CHF")` = `"3,42 CHF"`.
  - `unit_price(Fr, 0.1807, "EUR")` = `"0,1807 €/kWh"`; `unit_price(En, 0.1807, "EUR")` = `"€0.1807/kWh"`.
  - `money(Fr, -0.2, "EUR")` = `"−0,20 €"` (minus sign U+2212).
- [ ] **Step 2: Run, expect FAIL:** `cargo test -p nidoo-web --lib money`
- [ ] **Step 3: Implement** on top of the crate's existing locale number formatting (the helper `input_number` uses). Use a no-break space before a trailing symbol, matching how the crate prints units.
- [ ] **Step 4: Run, expect PASS**, then **commit** `feat(web): money formatting (T-060)`

### Task 8: Settings › Home price block

**Files:**
- Create: `crates/nidoo-web/src/screens/home_settings_panel/prices.rs`
- Modify: `crates/nidoo-web/src/screens/home_settings_panel.rs` (`Field`, `Draft`, `merge`, `draft_to_settings`, `keep_stored_fields`, `field_of_message`, panel view), `crates/nidoo-web/src/i18n/home.rs`, `crates/nidoo-web/src/screens/home_settings_panel/tests.rs`, `crates/nidoo-web/tests/home_settings_panel.rs`, styles next to the off-peak editor's

**Interfaces:**
- Consumes: `PricePeriod`, `HomeSettings.prices/currency` (Task 2); `unit_price`, `currency_symbol` (Task 7).
- Produces:
  - `Field::Prices`, `Field::Currency`
  - `pub struct PriceRow { pub since: String, pub supplier: String, pub peak: String, pub off_peak: String, pub subscription: String, pub export: String }` (texts as typed)
  - `Draft.prices: Vec<PriceRow>`, `Draft.currency: String`
  - `pub fn price_rows_to_periods(lang: Lang, rows: &[PriceRow]) -> Result<Vec<PricePeriod>, Field>`
  - `#[component] pub fn PriceEditor(draft: RwSignal<Draft>) -> impl IntoView` with a currency picker (EUR, USD, GBP, CHF, plus a three-letter text field), rows (date input, supplier, peak, off-peak shown only when off-peak hours exist or the row has one, subscription, export defaulting to 0), add and delete. It sits in the panel right after the off-peak hours.
  - The web always sends `prices: Some(list)` and the currency once it is chosen.

- [ ] **Step 1: Write the failing unit tests** in `home_settings_panel/tests.rs`:
  - `draft_round_trips_prices`: settings → `Draft::new` → `draft_to_settings` equal, with French decimal commas.
  - `bad_price_points_at_prices_field`: `"0,18x"` → `Err(Field::Prices)`.
  - `empty_off_peak_price_is_single_price`
  - `merge_keeps_other_browser_prices_change`: the base/draft/latest pattern used for `off_peak`.
  - `hub_prices_message_maps_to_field`: `"prices: two periods …"` → `Field::Prices`; `"currency must …"` → `Field::Currency`.
- [ ] **Step 2: Run, expect FAIL:** `cargo test -p nidoo-web --lib home_settings_panel`
- [ ] **Step 3: Implement** the draft logic, then `PriceEditor`. Add the i18n keys (block title, column labels, add/delete, currency, error texts) in both languages.
- [ ] **Step 4: Add the browser test** `adds_a_price_period_and_saves` in `tests/home_settings_panel.rs`: add a row, pick EUR, save; the captured `PUT` body has `currency: "EUR"` and one period with `peak_kwh: 0.1807`.
- [ ] **Step 5: Run, expect PASS:** `cargo test -p nidoo-web --lib home_settings_panel`, then the single browser test file the way the repo's browser tests run (one file at a time), then `cargo test -p nidoo-web --test bare_text`.
- [ ] **Step 6: Commit** `feat(web): electricity prices in Settings › Home (T-060)`

### Task 9: Cost line on the Energy page

**Files:**
- Modify: `crates/nidoo-web/src/energy_day.rs` (+ `energy_day/tests.rs`), `crates/nidoo-web/src/screens/energy_day.rs`, `crates/nidoo-web/src/i18n/energy.rs`, `crates/nidoo-web/tests/energy.rs` (+ fixture)

**Interfaces:**
- Consumes: `GridDay.cost: Option<DayCost>` (Task 2); `money` (Task 7).
- Produces: `pub fn cost_line(lang: Lang, cost: &DayCost, tariffs: bool) -> String`.

- [ ] **Step 1: Write the failing tests** in `energy_day/tests.rs`:
  - `cost_line_fr`: `"3,42 € · HC 1,10 · HP 1,80 · abo 0,52"`
  - `cost_line_en`: `"€3.42 · off-peak 1.10 · peak 1.80 · subscription 0.52"`
  - `cost_line_single_price` (`tariffs == false`): `"2,90 € · énergie 2,38 · abo 0,52"`
  - `cost_line_shows_export_income`: export 0.20 adds `" · revente 0,20"`; export 0.004 adds nothing.
- [ ] **Step 2: Run, expect FAIL:** `cargo test -p nidoo-web --lib energy_day`
- [ ] **Step 3: Implement** `cost_line`. In `GridDayCard` render `<p class="energy-day__cost">` with the line and an `<a href="/energy/report">` "Bilan →" / "Report →". Without a cost, render "Ajoutez vos prix" / "Add your prices" linking to the Settings › Home panel's existing route.
- [ ] **Step 4: Add the browser test** `grid_day_card_shows_cost_line` in `tests/energy.rs`, with a grid-day fixture carrying a `cost`. Set `localStorage nidoo.lang` explicitly: headless Chrome renders French.
- [ ] **Step 5: Run, expect PASS**, then **commit** `feat(web): day cost on the Energy page (T-060)`

### Task 10: Report page `/energy/report`

**Files:**
- Create: `crates/nidoo-web/src/energy_report.rs` (+ `energy_report/tests.rs`), `crates/nidoo-web/src/screens/energy_report.rs`, `crates/nidoo-web/tests/energy_report.rs`
- Modify: `crates/nidoo-web/src/screens/mod.rs`, `crates/nidoo-web/src/app.rs` (route beside `/energy`), `crates/nidoo-web/src/api/` (client `energy_cost(from, to, per)` beside the history client), `crates/nidoo-web/src/i18n/energy.rs`, styles beside `.energy-day` (including `@media print`)

**Interfaces:**
- Consumes: `EnergyCost`, `CostRow` (Task 2); `money` (Task 7); `GET /api/v1/energy/cost` (Task 6).
- Produces:
  - `pub fn is_partial(row_covered: u32, row_expected: u32) -> bool` (covered × 100 < expected × 95)
  - `pub fn year_ranges(year: i32, today: NaiveDate) -> ((NaiveDate, NaiveDate), (NaiveDate, NaiveDate))`: this year from 1 January to `min(today, 31 December)`, and the same dates last year, with 29 February mapped to 28 February.
  - `pub struct ReportTiles { pub cost: Option<f64>, pub kwh: f64, pub avg_price: Option<f64>, pub solar_saving: Option<f64>, pub change_pct: Option<f64> }`
  - `pub fn tiles(this: &EnergyCost, last: Option<&EnergyCost>) -> ReportTiles`. `kwh` = off_peak + peak. `avg_price` = cost total ÷ kWh. `change_pct` compares kWh and is `None` when either year's totals are partial or `last` is missing.
  - `#[component] pub fn EnergyReportScreen() -> impl IntoView`

- [ ] **Step 1: Write the failing tests** in `energy_report/tests.rs`: `partial_threshold_95` (95/100 not partial, 94/100 partial); `year_ranges_handles_feb_29` (today 2028-02-29 → last year ends 2027-02-28); `avg_price_is_total_over_kwh`; `change_is_none_when_last_year_partial`; `change_compares_kwh`.
- [ ] **Step 2: Run, expect FAIL:** `cargo test -p nidoo-web --lib energy_report`
- [ ] **Step 3: Implement the pure part**, then the screen. The screen has:
  - a year picker (previous / next, next disabled at the current year);
  - five tiles (spec §6);
  - monthly stacked SVG bars of cost: off-peak `--tariff-off-peak`, peak `--tariff-peak`, subscription a neutral token. Each bar has a hover tooltip. Months without a price show kWh only, with a "pas de prix" mark;
  - a monthly table with a last-year column and a partial mark ("données incomplètes");
  - a footnote that the figures come from hourly data and the off-peak windows.

  Fetch this year and last year with two calls (`per=month`). Under `@media print`: A4, no tooltips or buttons, tables shown.
- [ ] **Step 4: Add the browser test** `report_renders_months_and_tiles` in `tests/energy_report.rs`, with two `EnergyCost` fixtures. Assert 12 rows (or the months so far), the cost tile text, and the "—" change tile when the last-year fixture is partial.
- [ ] **Step 5: Run, expect PASS** (lib tests, the browser test file, `--test bare_text`), then **commit** `feat(web): energy cost report page (T-060)`

### Task 11: User docs, full verification, PR

**Files:**
- Create: `docs/users/electricity-prices.md` (entering periods, currency, reading the report, printing to PDF, the hourly-data caveat)
- Modify: `docs/users/web-ui.md` (link the new page)

- [ ] **Step 1: Write the user doc** (English, like the other `docs/users` pages; no music-server name).
- [ ] **Step 2: Full checks:** `cargo fmt --all --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test --workspace` (with an empty `crates/nidoo-web/dist` present); `cargo test -p nidoo-web`; `./brand-check.sh` if present in the repo root. Expected: all pass; DB tests may skip locally.
- [ ] **Step 3: Live check** using the local browser pass recipe: the settings block saves a period, the Energy line shows, and `/energy/report` renders and prints to PDF.
- [ ] **Step 4: Commit the docs**, push `feat/electricity-prices` with `GH_TOKEN=$(gh auth token --user Gekkotron)`, and open the PR (body ends with the Claude Code line).
- [ ] **Step 5: Board:** `kanban_link(T-060, "pr", <url>)`, then `kanban_move(T-060, "testing", comment=…)`. Watch CI and fix failures on the branch.
