# Assistant turns: load older turns — design

Date: 2026-12-04

## Why

The TODO "Pagination" (Project review 2026-11-27, P3) asked for a `limit` and a cursor on
`/alerts`, `/assist/turns`, `/flows` and the MCP `list_entities` and `list_alerts`. A check of the
code at v0.1.15 found that only one list has a real gap:

- MCP `list_entities` already pages (`limit`, `offset`, `total`); MCP `list_alerts` already takes
  `limit` and `channel`.
- `/alerts` is the push history in memory, at most `history_size` (100) and pruned by age.
- `/flows` is one entry per flow the user wrote: dozens.
- `/assist/turns` reads the `assist_turn` table (90 days of turns), but only the newest 200 at
  most: nothing reaches older turns, and the Assistant page shows the newest 50.

The user wants to scroll back through older turns in the Assistant page's chat.

## Goals

- `GET /api/v1/assist/turns?limit=…&before=<turn id>`: the turns strictly older than that turn,
  newest first, and a `more` flag saying whether older ones exist.
- The Assistant page shows a "Load older turns" button at the top of the chat while `more` is
  true; a tap puts the previous page above the shown turns and keeps the turn being read in place.
- An optional `limit` on `GET /api/v1/alerts` and `GET /api/v1/flows`.

## Non-goals

- No cursor on `/alerts` or `/flows`: both are small, in-memory lists.
- No MCP change: `list_entities` and `list_alerts` already cap their output, and an MCP tool for
  assistant turns belongs to the "MCP and REST parity" item.
- No separate history screen for turns.

## Anti-goals

- A turn shown twice or skipped when new turns arrive while paging back (why the cursor is a turn
  id, not an offset).
- Older turns brought back past the user's local "clear" mark.
- Any change to a request without `before` or `limit`: today's clients see the same answer, plus
  the new `more` field.

## Approaches

1. **`before=<turn id>`** (chosen). The hub finds that turn's `(at, seq)` and returns the rows
   strictly below it on the existing `(at DESC, seq DESC)` index. New turns cannot shift pages, and
   the page already holds the id of its oldest turn.
2. `offset=N`: simplest, but every new turn shifts the pages by one, and the chat updates live.
   Rejected.
3. `before=<unix seconds>`: `at` is exposed in whole seconds, so two turns in the same second
   could be split or lost at a page edge; fixing it needs `seq`, which is approach 1 with more
   steps. Rejected.

For the trigger, a button (chosen) over auto-load on scroll: the same with mouse, touch and
keyboard, no scroll observer firing again and again on a short list, and simple to drive in a
browser test.

## Design

### Hub

- `AssistTurns` (`crates/nidoo-assist/src/view.rs`) gains `more: bool`, `#[serde(default)]` so an
  older reply still decodes.
- `GET /assist/turns` takes `limit` (50 by default, 200 at most, as today) and an optional
  `before`. A `limit` that does not parse stays `400`; an empty `before` counts as absent.
- Database path (`assist/db.rs`): fetch `limit + 1` rows; `more` is whether the extra row came
  back, and it is dropped. With `before`:
  `WHERE (at, seq) < (SELECT at, seq FROM assist_turn WHERE id = $before)`, same ordering. An
  unknown `before` (the turn aged out) matches no row: an empty page with `more: false`, not an
  error.
- Memory path (`assist/log.rs`, no database): the same over the `VecDeque` of the last 100 turns,
  by position; an unknown `before` gives an empty page with `more: false`.
- The route stays in the guarded short group of `crates/nidoo/src/http/api.rs`.

### `/alerts` and `/flows`

- An optional `limit` keeps the first `limit` items of today's order (alerts newest first, flows
  as `hub.flows()` returns them). Without it, the whole list as today. A `limit` that does not
  parse is `400`, as on `/assist/turns`. No upper bound is needed: both lists are small.

### Web UI (`crates/nidoo-web/src/screens/assistant.rs`)

- `api::assist::get_turns` takes an optional `before`.
- The page keeps `more` from the first load (the newest page). A "Load older turns" button sits at
  the top of the turn list while `more` is true and nothing is loading; a tap fetches
  `before=<id of the oldest shown turn>`.
- The older page is put in front of the shown list as it comes (reversed to oldest first),
  skipping ids already shown. It does not go through `add_turns`, which sorts by `at` in seconds
  and could mix the order of turns from the same second at a page edge.
- The clear mark: if the older page contains the mark's turn, only the turns after it are kept and
  the button hides; with no mark id in the page, turns at or before the mark's time are dropped,
  as `after_clear` does, and the button hides when any are dropped.
- Scroll: the turn that was at the top of the view stays at the same place on screen after the
  insert (record its offset before, restore it after).
- The live refresh (each `assist_turn_added` or reconnect) keeps loading the newest page and
  merging with `add_turns`; it must not reset the older turns already loaded, nor change `more`
  once an older page has been loaded.
- A failed older load shows the existing toast and leaves the button for a retry.
- The button label goes in the i18n tables (en and fr).

### Docs

- `docs/reference/http-api.md`: `before` and `more` on `/assist/turns`, `limit` on `/alerts` and
  `/flows`.
- `docs/users/` (the assistant page section): one line on loading older turns.
- `TODOS.md`: the Pagination item checked, with what was found and what was done.

## Tests

- Hub, database path: pages chained by `before` cover every row once, newest first; turns sharing
  one `at` are neither split wrongly nor lost; `more` is false on the last page; an unknown
  `before` gives an empty page. These use Postgres, so they skip on the Mac (memory
  `local-test-gaps`) and run in CI.
- Hub, memory path: the same cases over `TurnLog`.
- HTTP: `before` and `limit` parsing, `400` on a bad `limit`, `limit` on `/alerts` and `/flows`.
- Web unit: the merge of an older page (in front, dedupe, clear-mark cut and button state).
- Web browser test: the button shows with `more`, a tap inserts the older turns above, and the
  button hides on the last page.

## Left to the builder

- The exact SQL shape (row comparison or an equivalent `OR`), as long as it uses the index.
- Where the scroll-anchoring code lives, and the button's styling within the existing chat styles.
