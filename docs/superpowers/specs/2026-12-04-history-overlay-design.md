# History: several sensors on one time axis — design

Date: 2026-12-04

## Why

Diagnosing the living room getting warm at night (2026-12-04) took a database script: the room
thermometer, the living-room Daikin's own reading and target, the bedrooms' thermometers and
the AC power clamp, side by side over the same night. Seen together they showed the cause at
once (each compressor run for a bedroom warmed the living room). The app can only chart one
entity at a time. The user wants a history page where they pick several entities, from
different sensors, and compare their curves on one time axis.

## Goals

- A new page, **History** (`/history`), reached from the sidebar (Home list, after Energy) and
  from a "Compare with other sensors" link on every `/history/:id` page (that link opens the
  new page with that entity already picked and the same period).
- Pick up to **8** entities with the existing multi-select picker field (chips + add button,
  `EntityPickListField`). Remove one with its chip's ✕.
- The same period bar as `/history/:id` (1 h, 6 h, day, week, month, year, custom, ‹ › steps,
  back to now), **without** the compare-with-another-year selector.
- **One panel per unit**, stacked, all on the same x axis (same window, same ticks): °C series
  together, W series together, % together, and so on. On/off entities (light, switch, binary
  sensor) share one "on/off" panel drawn as step lines with On/Off labels. A climate or water
  heater without a unit (the Daikin units report none) goes with the °C thermometers, since its
  series is its current temperature. Unitless numbers share one panel.
- Each entity has its own colour (8 colour slots from the theme's CSS variables), shown in its
  panel's legend (colour line + name).
- **One cursor for the whole stack**: hovering (or touching) any panel puts a vertical line at
  that time across all panels and shows one tooltip with the time and each visible entity's
  value with its unit.
- The URL carries the state: `/history?period=day&at=2026-12-04&id=<id>&id=<id>` (and
  `from`/`to` for custom). Each id is its own percent-encoded `id` parameter, in pick order
  (a comma-joined list would split wrongly once the router decodes an id holding a comma).
  Back and bookmarks work; changes replace the history entry like the single page does.
- Empty state (no entity picked): a short sentence inviting to pick sensors, above the add
  button.

## Non-goals

- Comparing with another year, or with the previous period, on this page.
- Several fields of one entity (a climate entity is drawn by its main number, its current
  temperature, as the single page does; its target stays on the single page's chip).
- Word-only entities (text, alarm panel, vacuum, media player, select): they have no series and
  are not offered in the picker.
- Energy counters (Wh/kWh/MWh): a running total makes a meaningless line; they are not offered
  (their power sensor is).
- A hub endpoint returning several entities at once. The page asks `/history/series` once per
  entity, in parallel; for the same range or window the hub returns the same bucket
  timestamps, so the series line up.
- Saving views, dashboard widgets, the Android app.

## Anti-goals

- The existing `/history/:id` page, its URLs (`?range=`, `?period=`, `vs`, `show`) and its
  tests change behaviour.
- A late reply for an older selection or period overwrites the current one.
- One entity that is not recorded or fails hides the others: it shows "Not recorded" (or the
  error) in its legend entry and the rest is drawn.
- Bare UI strings: every word goes through `src/i18n` (FR and EN).

## Approach (my calls)

- Pure logic in a new `crates/nidoo-web/src/history_overlay.rs` (URL state, grouping into
  panels, colours, y scales, values under the cursor), unit-tested natively.
- The URL query for a period is shared with `history_period::state_path` through a new
  `period_query(&PeriodState)` helper; `state_path` keeps its exact output.
- A new component `components/overlay_chart.rs` reusing the pure geometry of the single chart
  (`history_chart::geom`: `y_scale`, `nice_scale`, `smooth_path`, `step_path`,
  `step_decimals`, `nearest_index`) and its x ticks (`format::tick_labels` for 1 h / 6 h,
  `ticks::window_ticks` for date windows). `SystemChart` is the model for two lines on one
  scale. Lines are drawn without the min/max band (means only).
- A new screen `screens/history_overlay.rs`; route `/history` in `app.rs`; sidebar entry;
  `shell/route.rs` gives `/history` its own section and breadcrumb ("History") while
  `/history/:id` keeps inheriting the section it came from.
- Styles in `styles/main.css` under `.overlay-chart*`; series colours from `tokens.css`
  variables (`--accent-mint`, `--accent-cyan`, `--accent-amber`, `--accent-violet`,
  `--accent-rose`, `--ring-cool`, `--compare`, and one more existing accent).

## Left to the builder

- Exact panel heights, spacing and tooltip placement on narrow screens.
- Whether the x tick labels show under every panel or only under the last one.
- The "first date" for the period bar's back limit: the earliest `first_date` among the picked
  entities' extents (or the first entity's while the others load).
