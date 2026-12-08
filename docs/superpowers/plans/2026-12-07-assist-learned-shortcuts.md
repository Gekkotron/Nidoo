# Assistant learned shortcuts Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The hub's assistant learns shortcuts (a phrase standing for a sentence it already understands), taught from the Assistant page and managed in Settings → Assistant → Shortcuts, matched for every client.

**Architecture:** `nidoo-assist` (pure) owns the matching key, the shortcut types and the lookup. The `nidoo` hub keeps the list as one retained MQTT document `{ui_prefix}/_assist_shortcuts`, checks shortcuts in `Hub::assist_at` before the rules, and serves three REST routes. `nidoo-web` adds Teach on a turn and a settings page.

**Tech Stack:** Rust, axum, tokio, serde, Leptos (wasm32).

**Spec:** `docs/superpowers/specs/2026-12-07-assist-learned-shortcuts-design.md`

## Global Constraints

- `nidoo-assist` stays pure: no I/O, builds for wasm32.
- `phrase` and `means`: trimmed, non-empty, at most 200 characters each; different matching keys.
- At most 200 shortcuts; `422` beyond.
- Retained topic `{ui_prefix}/_assist_shortcuts`, payload `{"v":1,"shortcuts":[…]}`, newest first.
- A shortcut is never followed through another shortcut.
- Every new web string in `src/i18n` (FR + EN); none in `tests/bare_text_allow.txt` unless it is not user text.
- No house-specific word in code, tables or tests.
- Brand check: never name the music server anywhere.

## Review Focus

1. A sentence that answers an open question but is also a taught phrase → it answers the question (Task 2 test `pending_answer_beats_a_shortcut`).
2. A French shortcut said on an English request → not matched, rules run (Task 2 test `a_shortcut_only_matches_its_language`).
3. Old turns in the DB or memory without `lang`/`tapped`/`shortcut` in their trace → still decode (Task 1 test `old_trace_json_still_reads`).
4. A retained document that does not decode (hand-edited, other version) → ignored with a warning, list unchanged (Task 2 test `an_undecodable_document_is_ignored`).
5. Teaching a phrase whose `means` is itself another taught phrase → accepted only if the rules understand `means`; hearing it runs the rules on `means`, not the other shortcut (Task 2 test `shortcuts_never_chain`).

---

### Task 1: Matching key, shortcut types and trace fields (`nidoo-assist`)

**Files:**
- Create: `crates/nidoo-assist/src/shortcut.rs`
- Modify: `crates/nidoo-assist/src/lib.rs` (add `pub mod shortcut;`)
- Modify: `crates/nidoo-assist/src/view.rs` (Trace fields, wire types)

**Interfaces:**
- Produces, in `shortcut.rs`:
  - `pub const MAX_LEN: usize = 200;` `pub const MAX_SHORTCUTS: usize = 200;`
  - `pub fn key(sentence: &str) -> String` — `text::words`, each `Word::Text` as is, `Word::Number(n)` as `number_text(n)`, `Word::Signed(n)` as `+`/`-` then `number_text(n.abs())`; the word `?` dropped; joined with `' '`.
  - `pub fn shortcut_id(lang: Lang, key: &str) -> String` — 16 lowercase hex chars of FNV-1a 64 over `"{lang_code}:{key}"` (stable across builds; no `DefaultHasher`).
  - `pub fn find<'a>(shortcuts: &'a [AssistShortcut], lang: Lang, sentence: &str) -> Option<&'a AssistShortcut>`
- Produces, in `view.rs`:
  - `pub struct AssistShortcut { pub id: String, pub lang: Lang, pub phrase: String, pub means: String, pub at: u64 }` (camelCase, schemars like the others)
  - `pub struct ShortcutsDocument { pub v: u32, pub shortcuts: Vec<AssistShortcut> }` (`v` = 1)
  - `pub struct AssistShortcuts { pub shortcuts: Vec<AssistShortcut> }` (GET body)
  - `pub struct TeachShortcut { pub lang: Lang, pub phrase: String, pub means: String }` (PUT body)
  - `pub struct ShortcutTrace { pub phrase: String, pub means: String }`
  - `Trace` gains `pub lang: Option<Lang>`, `pub tapped: bool`, `pub shortcut: Option<ShortcutTrace>` (the struct already has `#[serde(default)]`; add `skip_serializing_if = "Option::is_none"` on the two options).

- [ ] **Step 1: Write the failing tests** in `shortcut.rs` `#[cfg(test)]`:
  - `key_ignores_case_accents_punctuation_and_question_mark`: `key("Il fait SOMBRE, dans le salon ?") == key("il fait sombre dans le salon")`, and `== "il fait sombre dans le salon"`.
  - `key_reads_number_forms_alike`: `key("à 19,5") == key("a 19.5")`.
  - `key_keeps_the_sign`: `key("+1") != key("1")`, `key("+1") == "+1"`.
  - `key_differs_by_any_word`: `key("bonne nuit") != key("bonne nuit maison")`.
  - `id_is_stable_and_per_language`: `shortcut_id(Lang::Fr, "bonne nuit")` equals a pinned literal (compute once, paste), and differs from `shortcut_id(Lang::En, "bonne nuit")`.
  - `find_matches_by_key_and_language`: a list with a FR "bonne nuit" → `find(&l, Lang::Fr, "Bonne nuit !")` is it; `find(&l, Lang::En, "bonne nuit")` is `None`.
  - In `view.rs` tests: `old_trace_json_still_reads`: `serde_json::from_str::<Trace>(r#"{"words":["a"],"intent":null,"room":null,"roomHow":null,"entities":[],"value":null,"gate":null,"actions":[],"elapsedUs":3}"#)` is Ok with `lang == None`, `!tapped`, `shortcut == None`.

- [ ] **Step 2: Run** `cargo test -p nidoo-assist shortcut` and `cargo test -p nidoo-assist old_trace` → FAIL (not defined).
- [ ] **Step 3: Implement** the items above.
- [ ] **Step 4: Run** `cargo test -p nidoo-assist` → PASS; `cargo check -p nidoo-assist --target wasm32-unknown-unknown` → ok.
- [ ] **Step 5: Commit** `feat(assist): shortcut matching key and wire types`.

### Task 2: Hub store, matching and REST routes (`nidoo`)

**Files:**
- Create: `crates/nidoo/src/assist/shortcuts.rs` (store, ingest, teach, forget)
- Modify: `crates/nidoo/src/assist/mod.rs`, `crates/nidoo/src/hub.rs` (field + `ingest` routing next to `_home`), `crates/nidoo/src/assist/hub.rs` (`assist_at`: lookup, trace `lang`/`tapped`/`shortcut`), `crates/nidoo/src/http/api.rs` (routes), `crates/nidoo-api/src/events.rs` (`WsEvent::AssistShortcutsChanged`), `crates/nidoo-web/src/house.rs` + `house_state.rs` (match arm for the new event)
- Modify: `docs/reference/http-api.md` § Assist
- Test: `crates/nidoo/tests/assist_hub.rs`, `crates/nidoo/tests/http.rs`

**Interfaces:**
- Consumes: Task 1.
- Produces on `Hub`:
  - `pub fn assist_shortcuts(&self) -> Vec<AssistShortcut>` (newest first)
  - `pub async fn teach_shortcut(self: &Arc<Self>, req: TeachShortcut) -> Result<AssistShortcut, HubError>` — `HubError::Rejected(msg)` for every validation failure (maps to `422`).
  - `pub fn forget_shortcut(&self, id: &str) -> Result<(), HubError>` — unknown id → the existing not-found variant pattern (`404`), add `HubError::UnknownShortcut(String)` next to the unknown-turn one.
  - `pub fn shortcuts_topic(ui_prefix: &str) -> String` → `"{ui_prefix}/_assist_shortcuts"`.
  - `pub(crate) fn ingest_shortcuts(&self, payload: &[u8])` — empty payload = empty list; undecodable or `v != 1` → `tracing::warn!` and keep the current list; a change broadcasts `WsEvent::AssistShortcutsChanged`.
- Routes: `GET /api/v1/assist/shortcuts` → `AssistShortcuts`; `PUT /api/v1/assist/shortcuts` body `TeachShortcut` → `200 AssistShortcut`; `DELETE /api/v1/assist/shortcuts/{id}` → `204`.
- Teach: one `tokio::sync::Mutex<()>` (or the store's own lock) held across read-modify-publish; the new shortcut goes first with `at = clock::now()`, any one with the same id removed; then publish retained and `ingest_shortcuts` the same bytes. Validation order: lengths and emptiness → same key → planning `means` with `nidoo_assist::plan` against the current `House` (same building code as `assist_at`, factor it into a `fn house_view(&self, lang, now)` helper) with no satellite room; `Plan::NotUnderstood` → reject with `« {means} » : je ne comprends pas cette phrase.` / `"{means}": I don't understand that sentence.` by `lang` → cap (count excluding a replaced id) `Il y a déjà 200 raccourcis.` / `There are already 200 shortcuts.`
- `assist_at`: in the `(None, Some(text))` branch, when no pending answer applies: `if let Some(s) = shortcut::find(&self.assist_shortcuts(), lang, text)` → `plan_heard(&s.means, …)` and remember `ShortcutTrace { phrase: s.phrase, means: s.means }`; else as today. After `run_plan`, set `turn.trace.lang = Some(lang)`, `turn.trace.tapped = req.reply.is_some() || <answered a pending question by text>`, `turn.trace.shortcut = …`.

- [ ] **Step 1: Write the failing tests** in `crates/nidoo/tests/assist_hub.rs` (use its `house()`, `echo`, `say`, `text`, `english` helpers):
  - `a_taught_shortcut_runs_its_sentence`: teach FR `{phrase:"il fait sombre ici", means:"allume la lumière du salon"}`; `say(&hub,"Il fait sombre ici !")` → outcome `Acted`, the LED command published, `turn.text == "Il fait sombre ici !"`, `turn.trace.shortcut == Some(ShortcutTrace{phrase:"il fait sombre ici", means:"allume la lumière du salon"})`, `turn.trace.lang == Some(Lang::Fr)`, `!turn.trace.tapped`.
  - `a_shortcut_only_matches_its_language`: same FR shortcut; `english("il fait sombre ici")` → `NotUnderstood`, no shortcut in trace.
  - `pending_answer_beats_a_shortcut`: teach FR `{phrase:"salon", means:"éteins la lumière du bureau"}`; open a room choice question that offers Salon; `say("salon")` answers the question (outcome of the choice), `trace.shortcut == None`, and the reply turn's trace `tapped == true`.
  - `a_shortcut_whose_sentence_asks_still_asks`: teach `{phrase:"il fait froid", means:"mets 25 degrés au salon"}` → saying it gives `Confirming`, nothing published.
  - `shortcuts_never_chain`: teach A `{phrase:"bonne nuit", means:"éteins la lumière du salon"}`, teach B `{phrase:"dodo", means:"bonne nuit"}` → `Rejected` (rules do not understand "bonne nuit").
  - `teach_rejects_bad_input`: empty phrase, 201-char phrase, `means` with the same key as `phrase`, `means` not understood → each `HubError::Rejected`.
  - `teaching_again_replaces_and_moves_first`: teach X then Y then X with another `means` → list `[X', Y]`, X' has the new `means`.
  - `teach_caps_at_200`: 200 distinct phrases ok, the 201st rejected, re-teaching an existing one still ok.
  - `forget_removes_and_unknown_is_404`.
  - `the_document_is_retained_and_reread`: teach → the published `Publish` on `nidoo/ui/_assist_shortcuts` has `retain: true` and `"v":1`; a fresh hub `ingest`ing that payload lists the same shortcut.
  - `an_undecodable_document_is_ignored`: teach one, then `ingest(topic, b"{not json")` → list unchanged.
  - `a_satellite_keeps_its_room_through_a_shortcut`: reuse the existing satellite-room test's setup; a shortcut whose `means` is `"baisse le son"` said by `satellite:<id>` acts in that satellite's room.
  - In `crates/nidoo/tests/http.rs`: `assist_shortcut_routes`: PUT → 200 with body, GET lists it, PUT bad → 422, DELETE → 204, DELETE again → 404.
- [ ] **Step 2: Run** `cargo test -p nidoo --test integration assist_hub` and `… http::assist_shortcut` → FAIL.
- [ ] **Step 3: Implement** the interfaces above; document the routes, the trace fields and the retained topic in `docs/reference/http-api.md` § Assist.
- [ ] **Step 4: Run** `cargo test -p nidoo --test integration assist_hub`, `cargo test -p nidoo --test integration http`, `cargo test -p nidoo-api` → PASS (DB tests skip without Postgres: expected).
- [ ] **Step 5: Commit** `feat(assist): the hub learns shortcuts`.

### Task 3: Teach on the Assistant page (`nidoo-web`)

**Files:**
- Modify: `crates/nidoo-web/src/api/assist.rs` (`get_shortcuts() -> Result<AssistShortcuts, ApiError>`, `teach(req: &TeachShortcut) -> Result<AssistShortcut, ApiError>`, `forget(id: &str) -> Result<(), ApiError>`)
- Modify: `crates/nidoo-web/src/screens/assistant.rs` (Teach button + form, trace row), `crates/nidoo-web/src/i18n/assistant.rs`
- Test: `crates/nidoo-web/src/screens/assistant/tests.rs` (pure fns), `crates/nidoo-web/tests/assistant.rs` (browser)

**Interfaces:**
- Produces `pub fn can_teach(turn: &AssistTurn) -> bool` — `!turn.simulate && !turn.trace.tapped && (turn.outcome == OutcomeKind::NotUnderstood || turn.wrong)`.
- `trace_rows` gains a first row `(Shortcut label, "« phrase » → « means »")` when `trace.shortcut` is set (EN uses `"phrase" → "means"`).
- New `AssistantText` keys: `Teach` ("Teach"/"Apprendre"), `TeachMeans` ("Means:"/"Ça veut dire :"), `TeachSave` ("Teach"/"Apprendre"), `TeachCancel` ("Cancel"/"Annuler"), `Taught` ("Shortcut learned"/"Raccourci appris"), `Shortcut` ("Shortcut"/"Raccourci").
- The form sends `TeachShortcut { lang: turn.trace.lang.unwrap_or(page lang), phrase: turn.text, means }`; a `422` shows `ApiError`'s message under the field and keeps the form; success closes it and shows `Taught` on that turn (page-local state, keyed by turn id).

- [ ] **Step 1: Write the failing tests**: `can_teach` for not-understood typed (true), wrong acted (true), acted not wrong (false), tapped not-understood (false), simulated not-understood (false); `trace_rows` with a shortcut starts with the Shortcut row in FR and EN. Browser test `teach_from_a_not_understood_turn`: mocked turns list with one not-understood turn → the Teach button exists; click → the field appears; a mocked `422` body shows its message (follow the file's existing fetch-mock helpers; set `localStorage nidoo.lang=en` before asserting English).
- [ ] **Step 2: Run** `cargo test -p nidoo-web --lib assistant` → FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p nidoo-web` (lib + bare-text test) → PASS; browser file alone per project memory (`wasm-pack` builds every test: run the one file through cargo with the cached runner) → PASS, or leave to CI and say so.
- [ ] **Step 5: Commit** `feat(web): teach a shortcut from a turn`.

### Task 4: Settings → Assistant → Shortcuts (`nidoo-web`)

**Files:**
- Create: `crates/nidoo-web/src/screens/assist_shortcuts.rs`, `crates/nidoo-web/src/i18n/assist_shortcuts.rs` (or extend `assistant.rs` i18n if that is the local pattern)
- Modify: `crates/nidoo-web/src/screens/mod.rs`, `crates/nidoo-web/src/screens/settings.rs` (`SettingsPage::AssistantShortcuts`, slug `assistant-shortcuts`, title key `AssistantShortcuts` "Shortcuts"/"Raccourcis", hint, icon, in the Assistant group after Listening), `crates/nidoo-web/src/i18n/mod.rs`
- Test: `settings.rs` unit tests (slug round-trip, titles), `crates/nidoo-web/tests/assist_shortcuts.rs` (browser, new file)

**Interfaces:**
- Consumes: Task 3's API functions; `WsEvent::AssistShortcutsChanged` bumps a revision signal in `house.rs` (add `assist_shortcuts_rev`) that the page refetches on.
- Produces `pub fn in_tab(all: &[AssistShortcut], lang: Lang) -> Vec<AssistShortcut>` (keeps the hub's newest-first order).
- Page: intro line, FR/EN tabs (screen language first), rows `« phrase » → « means »  date  [Delete]`, delete asks to confirm (existing confirm component), `+ Add` form (phrase, means, Teach) with the same `422` handling, empty text "No shortcuts yet. Teach one from a turn on the Assistant page." / « Aucun raccourci. Apprends-en un depuis une réponse de la page Assistant. »

- [ ] **Step 1: Write the failing tests**: `SettingsPage::from_slug("assistant-shortcuts") == Some(AssistantShortcuts)`, titles FR/EN; `in_tab` filters by language and keeps order. Browser test: mocked GET with one FR and one EN shortcut → FR tab shows one row; Delete → confirm → DELETE sent; empty list shows the empty text.
- [ ] **Step 2: Run** `cargo test -p nidoo-web --lib settings` → FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p nidoo-web`, `cargo check -p nidoo-web --target wasm32-unknown-unknown` → PASS.
- [ ] **Step 5: Commit** `feat(web): Settings → Assistant → Shortcuts`.

### Task 5: User docs, TODO, full verification

**Files:**
- Modify: `docs/users/assistant.md` (front-matter description mentions shortcuts; new "## Shortcuts" section after "Simulation and Wrong": teaching from a turn, the settings page, exact-word matching per language, a shortcut follows its sentence's rules and questions, the phone and satellites use them, no chaining, 200 max; "Simulation and Wrong" mentions Teach)
- Modify: `TODOS.md` line 27 → `- [x] **P3** Learned shortcuts shared with the Android app; English sentences. Spec: \`docs/superpowers/specs/2026-12-07-assist-learned-shortcuts-design.md\`. Shortcuts live on the hub, so the phone (which sends its text to the hub) shares them; English sentences had already shipped.`

- [ ] **Step 1: Edit** both files.
- [ ] **Step 2: Run** `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo clippy -p nidoo --no-default-features --all-targets -- -D warnings`, `cargo check -p nidoo-web --target wasm32-unknown-unknown`, `tools/ci/brand-check.sh`, `cargo test -p nidoo-assist -p nidoo-api -p nidoo-web`, `cargo test -p nidoo --test integration assist_hub http` → all PASS.
- [ ] **Step 3: Commit** `docs(assist): learned shortcuts`.
