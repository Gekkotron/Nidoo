# Assistant turns: load older turns — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Page back through the assistant's turns (`before=<turn id>` and `more` on
`GET /api/v1/assist/turns`), with a "Load older turns" button in the Assistant chat, and an
optional `limit` on `GET /api/v1/alerts` and `GET /api/v1/flows`.

**Architecture:** The cursor is a turn id. The database path compares `(at, seq)` against that
turn's row; the memory path (`TurnLog`, no database) finds it by position. Both fetch one row
more than `limit` to set `more`. The web page puts each older page in front of the shown list
and hides the button at the end or at the browser's clear mark.

**Tech Stack:** Rust, axum (hub), sqlx/Postgres (TimescaleDB), Leptos 0.8 (wasm web UI),
wasm-bindgen-test browser tests.

**Spec:** `docs/superpowers/specs/2026-12-04-assist-turn-pagination-design.md`

## Global Constraints

- `limit` on `/assist/turns`: 50 by default, 200 at most, as today. A `limit` that does not parse
  is `400` on all three routes. No upper bound on `/alerts` and `/flows`.
- An empty `before` counts as absent. An unknown `before` is an empty page with `more: false`,
  never an error.
- Requests without `before` or `limit` answer as today, plus `more` on `/assist/turns`.
- `AssistTurns.more` is `#[serde(default)]`; the JSON is camelCase (`more`).
- The route stays in the guarded short group of `crates/nidoo/src/http/api.rs`.
- Every user-facing web string goes through `crates/nidoo-web/src/i18n/` (en and fr); run
  `cargo test -p nidoo-web` (all native targets), not only `--lib` (memory
  `web-bare-text-allowlist`).
- Browser tests run one file at a time with wasm-pack's cached runner, never
  `wasm-pack test` (memory `wasm-pack-builds-all-tests`).
- DB tests skip on the Mac (no Postgres): write them anyway; they run in CI.
- Commits as Gekkotron: `git -c user.name=Gekkotron -c user.email=60887050+Gekkotron@users.noreply.github.com commit …`,
  message ending with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review Focus

1. **The newest page already holds the clear mark.** The first load cuts at the mark, so the
   button must not show even when the hub says `more: true`. Test in Task 3 (`newest_shows_more`).
2. **A live refresh after paging back.** A new turn arriving (`assist_turn_added`) reloads the
   newest 50; the older turns already shown must stay and `more` must keep the older page's value.
   Test in Task 4 (`a_new_turn_keeps_the_older_turns`).
3. **Turns sharing one second at a page edge.** Chaining pages must neither repeat nor drop a turn
   whose `at` equals the cursor's. Tests in Task 1 (DB and memory).
4. **A double tap on the button.** A second tap while the first load is pending must not fire a
   second request. The button is disabled while loading; test in Task 4.
5. **The cursor turn aged out between two taps** (the 90-day purge, or rotated out of the memory
   log). Empty page, `more: false`, the button hides, no toast. Tests in Task 1 and Task 2.

---

### Task 1: Turn pages in the database and the memory log

**Files:**
- Modify: `crates/nidoo/src/assist/db.rs:41-70` (`assist_turns`)
- Modify: `crates/nidoo/src/assist/log.rs:23-26` (`newest` → `page`)
- Modify: `crates/nidoo/src/assist/hub.rs:759-772` (callers only, to keep it compiling)
- Test: `crates/nidoo/tests/assist_db.rs`, unit tests in `crates/nidoo/src/assist/log.rs`

**Interfaces:**
- Produces:
  - `Db::assist_turns(&self, limit: i64, before: Option<&str>) -> Result<(Vec<AssistTurn>, bool), sqlx::Error>`:
    up to `limit` turns strictly older than `before` (all turns without it), newest first, and
    whether older ones exist.
  - `TurnLog::page(&self, limit: usize, before: Option<&str>) -> (Vec<AssistTurn>, bool)`: the
    same over memory. Replaces `TurnLog::newest`.

- [ ] **Step 1: Write the failing DB tests** in `crates/nidoo/tests/assist_db.rs` (reuse `turn(id, at)` and `fresh_db()`; update the existing `assist_turns(n)` calls to `assist_turns(n, None)` and take `.0`):

```rust
#[tokio::test]
async fn pages_chain_by_before_without_repeat_or_gap() {
    let Some(tdb) = fresh_db().await else { return };
    // b, c, d share one second: insertion order breaks the tie, as in assist_turns_newest_first.
    for (id, at) in [("a", 100), ("b", 200), ("c", 200), ("d", 200), ("e", 300)] {
        tdb.db.insert_assist_turn(&turn(id, at)).await.unwrap();
    }
    let (p1, more1) = tdb.db.assist_turns(2, None).await.unwrap();
    assert_eq!(ids(&p1), ["e", "d"]);
    assert!(more1);
    let (p2, more2) = tdb.db.assist_turns(2, Some("d")).await.unwrap();
    assert_eq!(ids(&p2), ["c", "b"]);
    assert!(more2);
    let (p3, more3) = tdb.db.assist_turns(2, Some("b")).await.unwrap();
    assert_eq!(ids(&p3), ["a"]);
    assert!(!more3);
    tdb.drop_db().await;
}

#[tokio::test]
async fn an_exact_last_page_says_no_more() {
    // 2 rows, limit 2: more is false (the limit + 1 probe found nothing).
}

#[tokio::test]
async fn an_unknown_before_is_an_empty_last_page() {
    // assist_turns(10, Some("gone")) == (vec![], false) with rows present.
}
```

`ids(&[AssistTurn]) -> Vec<&str>` is a small helper in the test file.

- [ ] **Step 2: Write the failing memory tests** in a `#[cfg(test)] mod tests` at the bottom of `crates/nidoo/src/assist/log.rs`, the same three cases over a `TurnLog` filled with `push` (build `AssistTurn` with `..` from a minimal constructor in the test module), plus:

```rust
#[test]
fn a_turn_rotated_out_is_an_unknown_before() {
    // Push KEEP + 1 turns: the first pushed id as `before` gives (vec![], false).
}
```

- [ ] **Step 3: Run them to see them fail**

Run: `cargo test -p nidoo --lib assist::log` and `cargo test -p nidoo --test integration assist_db`
Expected: compile errors (`page` and the two-argument `assist_turns` don't exist). The DB tests
print `skipping: TEST_DATABASE_URL unset` on the Mac once they compile.

- [ ] **Step 4: Implement `Db::assist_turns(limit, before)`**

Bind `limit + 1` and `before`; keep the same `SELECT` columns and `ORDER BY at DESC, seq DESC`,
with `WHERE $2::text IS NULL OR (at, seq) < (SELECT at, seq FROM assist_turn WHERE id = $2)`
(an unknown id makes the subquery NULL, so no row matches). `more` = the extra row came back; drop
it. Any equivalent shape that uses the `(at DESC, seq DESC)` index is fine.

- [ ] **Step 5: Implement `TurnLog::page(limit, before)`**

Newest first from the end of the `VecDeque`; with `before`, start just below its position, and
return `(vec![], false)` when it isn't kept. `more` = turns remain past the page. Remove `newest`.

- [ ] **Step 6: Keep `Hub::assist_turns` compiling**: call `db.assist_turns(wanted, None)` and `self.assist.turns().page(limit, None)`, taking the turns only. Task 2 wires `before` and `more`.

- [ ] **Step 7: Run the tests and see them pass**

Run: `cargo test -p nidoo --lib assist::log` → PASS. `cargo test -p nidoo --test integration assist_db` → compiles, DB tests skip locally.
Run: `cargo clippy -p nidoo --all-targets -- -D warnings` → clean.

- [ ] **Step 8: Commit** — `feat(assist): page the turn log by turn id`

---

### Task 2: `before` and `more` on the hub and HTTP; `limit` on `/alerts` and `/flows`

**Files:**
- Modify: `crates/nidoo-assist/src/view.rs:152-159` (`AssistTurns`)
- Modify: `crates/nidoo/src/assist/hub.rs:759-772`
- Modify: `crates/nidoo/src/http/api.rs` (`alerts` at ~432, `flows` at ~596, `assist_turns` at ~1171)
- Modify: callers of `hub.assist_turns(n)`: `crates/nidoo/src/assist/stt/service/tests.rs`, `crates/nidoo/tests/assist_hub.rs` → `assist_turns(n, None)`
- Modify: `docs/reference/http-api.md:180,199,367`
- Test: `crates/nidoo/tests/http.rs`, `crates/nidoo/tests/assist_hub.rs`

**Interfaces:**
- Consumes: Task 1's `Db::assist_turns(limit, before)` and `TurnLog::page(limit, before)`.
- Produces:
  - `AssistTurns { turns, kept, #[serde(default)] more: bool }`, where `more` means "older turns exist".
  - `Hub::assist_turns(&self, limit: usize, before: Option<&str>) -> AssistTurns`.
  - `GET /api/v1/assist/turns?limit=&before=` → `{turns, kept, more}`.
  - `GET /api/v1/alerts?limit=` and `GET /api/v1/flows?limit=` → the first `limit` items of today's list.

- [ ] **Step 1: Write the failing tests**

In `crates/nidoo/tests/assist_hub.rs` (memory path, no DB):

```rust
#[tokio::test]
async fn turns_page_back_by_before() {
    let (hub, _rx) = house().await;
    let a = say(&hub, "fais-moi un café").await;
    let b = say(&hub, "il fait combien dehors ?").await;
    let c = say(&hub, "fais-moi un café").await;
    let first = hub.assist_turns(2, None).await;
    assert_eq!(ids(&first.turns), [c.id.as_str(), b.id.as_str()]);
    assert!(first.more);
    let next = hub.assist_turns(2, Some(&b.id)).await;
    assert_eq!(ids(&next.turns), [a.id.as_str()]);
    assert!(!next.more);
    let gone = hub.assist_turns(2, Some("nope")).await;
    assert!(gone.turns.is_empty() && !gone.more);
}
```

In `crates/nidoo/tests/http.rs`, next to `assist_turns_lists`:

```rust
#[tokio::test]
async fn assist_turns_page_with_before() {
    // Post three sentences. ?limit=2 → 2 turns, more == true.
    // ?limit=2&before=<2nd id> → 1 turn (the 1st posted), more == false.
    // ?before=nope → turns == [], more == false, status 200.
    // ?before= (empty) → same as no before.
}

#[tokio::test]
async fn alerts_and_flows_take_a_limit() {
    // Server::start_with_flows(): GET /api/v1/flows?limit=1 → array of length 1;
    // without limit → the full length as today; ?limit=abc → 400.
    // GET /api/v1/alerts?limit=abc → 400; ?limit=0 → [].
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p nidoo --test integration assist_hub http::assist_turns http::alerts_and_flows`
Expected: compile error (`assist_turns` takes one argument) or a missing `more`.

- [ ] **Step 3: Implement**
  - `AssistTurns.more` with `#[serde(default)]` and a doc line ("older turns exist").
  - `Hub::assist_turns(limit, before)` passes `before` to both paths and returns their `more`.
  - The `assist_turns` handler reads `before` with `get_one(&params, "before")`, treats `""` as
    `None`, and keeps `limit` parsing as it is.
  - `alerts` and `flows` take `RawQuery`, parse an optional `limit` the same way (`400` on a bad
    one) and `truncate` the list. One shared `fn optional_limit(params) -> Result<Option<usize>, HttpError>`
    in `api.rs`, used by all three handlers.
  - Update the `hub.assist_turns(n)` callers to `(n, None)`.

- [ ] **Step 4: Run the tests and see them pass**

Run: the command from Step 2, then `cargo test -p nidoo --lib` and `cargo clippy -p nidoo -p nidoo-assist --all-targets -- -D warnings`.
Expected: PASS, clean. (`tts_speech::expired_or_unknown_is_404` is a known flake: memory `local-test-gaps`.)

- [ ] **Step 5: Docs** in `docs/reference/http-api.md`:
  - Line 367: `GET /api/v1/assist/turns?limit=…&before=…` → `{turns, kept, more}`. `before` is a
    turn id: only older turns. `more` says whether older turns exist. An unknown `before` gives an
    empty page with `more: false`.
  - Lines 180 and 199: an optional `limit` keeps the first `limit` items.

- [ ] **Step 6: Commit** — `feat(http): before and more on /assist/turns, limit on /alerts and /flows`

---

### Task 3: Web API and the merge of an older page

**Files:**
- Modify: `crates/nidoo-web/src/api/assist.rs:15-20` (`get_turns`)
- Modify: `crates/nidoo-web/src/screens/assistant.rs` (new pure fns beside `add_turns` and `after_clear`, ~150-181)
- Test: `crates/nidoo-web/src/screens/assistant/tests.rs` (reuse `turn(id, at)` and `ids`)

**Interfaces:**
- Consumes: Task 2's `AssistTurns.more`.
- Produces:
  - `api::assist::get_turns(limit: u32, before: Option<&str>) -> Result<AssistTurns, ApiError>`:
    `before` added as `&before=<encode_id(id)>` when `Some`.
  - `pub fn add_older(list: &mut Vec<AssistTurn>, older: Vec<AssistTurn>, mark: Option<&ClearMark>) -> bool`:
    `older` is newest first, as the hub sends it. Puts its turns not already in `list` in front of
    `list`, oldest first, cut at `mark` with `after_clear`'s rule. Returns whether the mark cut
    the page, meaning nothing older may be shown.
  - `pub fn newest_shows_more(fresh_len: usize, kept_len: usize, more: bool) -> bool`: whether the
    button shows after a newest-page load (`more && fresh_len == kept_len`, so no clear cut).

- [ ] **Step 1: Write the failing unit tests**

```rust
#[test]
fn an_older_page_goes_in_front_oldest_first() {
    let mut list = vec![turn("c", 300), turn("d", 300)];
    let cut = add_older(&mut list, vec![turn("b", 300), turn("a", 100)], None);
    assert_eq!(ids(&list), ["a", "b", "c", "d"]); // same-second b stays before c
    assert!(!cut);
}

#[test]
fn an_older_page_skips_turns_already_shown() {
    // list [b, c], older [b, a] → [a, b, c]
}

#[test]
fn an_older_page_stops_at_the_clear_mark() {
    // mark {id: "b"}: list [c], older [b, a] → list [c], returns true.
    // mark {id: "zz", at: 150} (not in the page): older [b@200, a@100] → [b, c], returns true.
    // mark {at: 50}, no id match, nothing dropped → returns false.
}

#[test]
fn newest_shows_more() {
    assert!(newest_shows_more(50, 50, true));
    assert!(!newest_shows_more(50, 50, false));
    assert!(!newest_shows_more(50, 12, true)); // the clear mark cut the newest page
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p nidoo-web --lib screens::assistant`
Expected: compile error (`add_older` and `newest_shows_more` undefined).

- [ ] **Step 3: Implement** `get_turns(limit, before)` (update the one caller to `get_turns(LIMIT, None)`), `add_older` and `newest_shows_more` in `assistant.rs`, with doc comments like their neighbours'. Don't sort by `at` in `add_older`.

- [ ] **Step 4: Run them and see them pass**

Run: `cargo test -p nidoo-web` (all native targets, including `bare_text`) → PASS.
Run: `cargo clippy -p nidoo-web --all-targets -- -D warnings` → clean.

- [ ] **Step 5: Commit** — `feat(web): merge an older page of assistant turns`

---

### Task 4: The "Load older turns" button, docs and TODOS

**Files:**
- Modify: `crates/nidoo-web/src/screens/assistant.rs` (`AssistChat`, ~331-720)
- Modify: `crates/nidoo-web/src/i18n/assistant.rs` (new `AssistantText::LoadOlder`, in the enum, the match at ~85 and the list at ~151)
- Modify: `crates/nidoo-web/styles/assist.css` (the button, near `.assist__turns` at line 73)
- Modify: `docs/users/web-ui.md:39`, `TODOS.md:124`
- Test: `crates/nidoo-web/tests/assistant.rs`

**Interfaces:**
- Consumes: Task 3's `get_turns(limit, before)`, `add_older`, `newest_shows_more`.
- Produces: a `<button class="assist__older">` as the first thing above `<ol class="assist__turns">`, in the page and in the compact panel (one component).

- [ ] **Step 1: Write the failing browser tests** in `crates/nidoo-web/tests/assistant.rs`, with the harness (`TURNS`, `turn`, `mount`, `wait_for`, `find`, `all`, `settle`). The older-page URL is `/api/v1/assist/turns?limit=50&before=<id>&`. Check the exact string the stub receives, as the `TURNS` comment explains for the trailing `&`.

```rust
#[wasm_bindgen_test]
async fn load_older_puts_turns_above_and_hides_at_the_end() {
    // TURNS → {turns: [t3, t2], kept: true, more: true}  (newest first)
    // ...before=t2& → {turns: [t1], kept: true, more: false}
    // Mount, wait for .assist__older, click it, settle.
    // .assist__said texts in DOM order: [t1, t2, t3]; .assist__older is gone.
}

#[wasm_bindgen_test]
async fn no_button_without_more() {
    // TURNS → more: false → no .assist__older after settle.
}

#[wasm_bindgen_test]
async fn a_pending_load_disables_the_button() {
    // stub.hang the before= URL; click → the button is disabled; a second click sends no
    // second request (count GETs to the before URL in the stub == 1).
}

#[wasm_bindgen_test]
async fn a_new_turn_keeps_the_older_turns() {
    // After loading t1 (more: false), send a sentence (POST /api/v1/assist → t4) and let the
    // page reload TURNS (now [t4, t3, t2], more: true). t1 is still shown first, and
    // .assist__older stays hidden.
}
```

- [ ] **Step 2: Run them to see them fail**

Run (memory `wasm-pack-builds-all-tests`: list `~/Library/Caches/.wasm-pack/chromedriver-*`, pick the one whose `--version` major matches Chrome's, and check the runner version against `wasm-bindgen` in `Cargo.lock`):

```
C=~/Library/Caches/.wasm-pack
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=$C/wasm-bindgen-cargo-install-<ver>/wasm-bindgen-test-runner \
CHROMEDRIVER=$C/chromedriver-<dir>/chromedriver \
cargo test -p nidoo-web --target wasm32-unknown-unknown --test assistant
```

Expected: the four new tests FAIL (no `.assist__older`); the existing ones pass.

- [ ] **Step 3: Implement in `AssistChat`**
  - Signals: `more: RwSignal<bool>`, `loading_older: RwSignal<bool>`, `paged_back: StoredValue<bool>`.
  - The newest-page effect (~451): after `after_clear`, set `more` to `newest_shows_more(fresh_len, kept_len, list.more)` only while `paged_back` is false.
  - The button shows while `more` is true, is `disabled` while `loading_older` is true, and has
    the label `t(AssistantText::LoadOlder)` (en "Load older turns", fr "Afficher les échanges
    précédents"). On click: set `loading_older`, call `get_turns(LIMIT, Some(<id of turns[0]>))`,
    then `add_older`. Set `paged_back` to true and `more` to `page.more && !cut`, then clear
    `loading_older`. On error, push `t(AssistantText::Failed)` ("The hub did not answer.") with the existing toast pattern
    (`toasts.push(...)`) and leave `more` alone so the button stays for a retry.
  - Scroll anchoring: before the update, note the first `.assist__turn` element and its
    `get_bounding_client_rect().top()`. In `request_animation_frame` after the update, add the
    difference to the `scroll_top` of its nearest scrolling ancestor (the first ancestor whose
    computed `overflow-y` is `auto` or `scroll`, which is `.assist__turns` in the panel; otherwise
    `document.scrolling_element()`). Don't call `show_newest()` here.
  - Style `.assist__older` as a quiet text button centred above the list, using the existing
    chat tokens.

- [ ] **Step 4: Run them and see them pass**

Run: the Step 2 command → all `assistant` browser tests PASS.
Run: `cargo test -p nidoo-web` and `cargo clippy -p nidoo-web --all-targets -- -D warnings` → PASS, clean.
Then free the test wasm: `rm ~/dev-scratch/cargo-target/wasm32-unknown-unknown/debug/deps/*.wasm`.

- [ ] **Step 5: Docs and TODOS**
  - `docs/users/web-ui.md`, the Assistant paragraph (line 39): add one sentence saying that
    **Load older turns**, at the top of the conversation, shows the previous turns (kept 90 days),
    up to where you last cleared it.
  - `TODOS.md:124`: check the item and replace its text with what was found and done: MCP
    `list_entities` already paged and `list_alerts` already had a `limit`; `/alerts` and `/flows`
    got an optional `limit`; `/assist/turns` got `before`/`more` and the chat got a "Load older
    turns" button. Spec: `docs/superpowers/specs/2026-12-04-assist-turn-pagination-design.md`.

- [ ] **Step 6: Commit** — `feat(web): load older assistant turns in the chat`

---

## Finish

- [ ] `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace --no-fail-fast` (with `crates/nidoo-web/dist` present). Report which
  DB tests skipped.
- [ ] Push and open the PR as Gekkotron (memory `push-as-gekkotron`), watch CI, fix until green.
