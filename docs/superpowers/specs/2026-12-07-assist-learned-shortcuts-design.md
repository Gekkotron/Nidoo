# Assistant: learned shortcuts

Date: 2026-12-07. Source: TODOS.md, Assistant v1, "Learned shortcuts shared with the Android app; English sentences" (kanban T-004).

## Intent

The phone used to understand sentences itself and could be taught shortcuts: a phrase the rules did not understand, or understood wrongly, was tied to the right action and published on `nidoo/voice/shortcut/*` so every phone shared it. When the app became a microphone for the hub (Nidoo-app `docs/superpowers/specs/2026-11-04-hub-assist-voice-design.md`), every understanding rule left the phone, shortcuts included, and the hub's assistant has no way to learn. This design gives the hub's assistant learned shortcuts.

"Shared with the Android app" comes for free: the app sends its text to `POST /api/v1/assist`, so a shortcut the hub knows works from the phone, from a satellite and from the web page alike. "English sentences", the other half of the TODO line, has already shipped (`docs/users/assistant.md` § Languages); the TODO line is closed with that note.

## What a shortcut is (decided)

**An alias for a sentence the assistant already understands** (human's choice, 2026-12-07, option A of three). You teach "il fait sombre dans le salon" = "allume la lumière du salon". When the shortcut is heard, the hub plans the linked sentence exactly as if it had been said: its questions, confirmations, refusals and safety checks all apply, and it follows renamed or replaced devices. A shortcut can never reach anything a sentence cannot.

## Goals

- Teach a shortcut from the Assistant page, straight from the turn that went wrong.
- A heard shortcut runs its linked sentence through the normal plan and safety layer, from every client.
- See, add and delete shortcuts in Settings → Assistant → Shortcuts.
- Shortcuts survive a hub restart and do not need the history database.
- French and English: a shortcut belongs to one language and only matches in it.

## Non-goals

- Shortcuts tied to fixed actions or device ids (options B and C, declined).
- Teaching from the phone or by voice ("retiens que…"). The phone has no Wrong button by design; the page sees the phone's and the satellites' turns and can teach from them.
- Importing the old phone shortcuts from `nidoo/voice/shortcut/*`: their payload is an action plus entity ids, which this design does not have. The hub keeps ignoring that topic.
- MCP tools for shortcuts.
- Fuzzy matching or partial phrases ("il fait sombre" inside a longer sentence).

## Anti-goals

- A shortcut that acts when the sentence it stands for would have asked or refused.
- A shortcut that silently does nothing: a linked sentence the assistant does not understand is refused when it is taught.
- A shortcut that breaks an open question: a sentence that answers the pending question is an answer first.
- Any house-specific word in code, tables or tests.

## Constraints

- `nidoo-assist` stays pure (no I/O, builds for wasm32): the matching key and the lookup live there; storage and HTTP live in the `nidoo` hub crate.
- Hub-owned documents are retained MQTT messages under the ui prefix, ingested at start (pattern: home settings, `{ui_prefix}/_home`).
- The web crate's string rules (i18n or `tests/bare_text_allow.txt`), both languages for every new string.

## Approaches considered

- **A. Alias for a sentence (picked).** Small: one lookup before the rules, one validation at teach time. Inherits every safety rule. Cannot express what no sentence can.
- **B. Fixed action** (phrase → action + entity ids + value, taught with an action → devices → value picker, like the old phone). Reaches anything, but needs a picker UI, breaks when a device is replaced, and needs its own path through the safety layer. Declined.
- **C. Both.** The cost of B plus two kinds of shortcut to explain. Declined.

## Design

### The shortcut

`AssistShortcut { id, lang, phrase, means, at }`:

- `phrase`: what is said, stored as typed (trimmed, at most 200 characters).
- `means`: the sentence it stands for, stored as typed (trimmed, at most 200 characters).
- `lang`: `fr` or `en`, the language of the turn it was taught from (see Teaching), or the tab it was added in on the Shortcuts page.
- `at`: Unix seconds when it was taught.
- `id`: a stable hash of `lang` + the phrase's matching key, so teaching the same phrase again replaces the old shortcut.

**The matching key** of a sentence: `nidoo_assist::text::words`, then each word as text (numbers through `number_text`, a signed number keeps its sign: `+1`, `-0.5`), `?` dropped, joined with single spaces. So case, accents, punctuation, `?` and "19,5" vs "19.5" do not matter; every other word does. *(My call: exact words, no filler-word list, so a shortcut never swallows a sentence it was not taught for.)*

### Storage

One retained JSON document, `{ui_prefix}/_assist_shortcuts`: `{"v":1,"shortcuts":[…]}`, newest first. The hub ingests it at start like `_home` and republishes the whole document on each change; teach and delete go through one lock, so two changes never lose each other. Teaching a phrase again puts it first with a new `at`. At most 200 shortcuts (`422` beyond). An unreadable document is logged and treated as empty; it is not overwritten until the next change. *(My call: one document, not one topic per shortcut, so a change is atomic and the list is one read.)*

### Hearing a shortcut

In `Hub::assist_at`, for a typed or heard sentence (not a tapped reply):

1. An open question still comes first: if the sentence answers it, it is an answer (unchanged).
2. Otherwise, if a shortcut of the request's language has the sentence's matching key, the hub plans its `means` instead of the sentence (with the same client, so a satellite's room still applies).
3. Otherwise, the rules as today.

The turn keeps the sentence as said in `text`. A shortcut hit closes the open question like any new sentence; if `means` asks, its question is the one now open for that client. `plan_heard` runs on `means` unchanged, and `assist_at` then sets the trace's `shortcut: Option<{phrase, means}>`, and the page's **How it understood** panel shows a row "Raccourci / Shortcut: « phrase » → « means »" above the normalised words of `means`. A shortcut is never followed through another shortcut: `means` always goes to the rules.

Shortcuts are tried before the rules, so a shortcut taught on a turn marked **Wrong** wins over the rules' reading of that phrase.

### What a turn records

The trace (stored as JSON, so new optional fields need no migration; old rows read as defaults) gains:

- `lang`: the request's language (`fr` when the request named none, as satellites do).
- `tapped`: true when the turn is a tapped or typed answer to a pending question, not a new sentence.
- `shortcut`: above.

### Teaching

`PUT /api/v1/assist/shortcuts` with `{lang, phrase, means}`:

- `phrase` and `means` must be non-empty after trimming, at most 200 characters, and have different matching keys (`422` otherwise).
- `means` is planned against the current house without running anything and without a client (so no satellite room: "baisse le son" asks for the room here and resolves it when heard); a `not_understood` plan is refused with `422` and the assistant's own reply ("« … » : je ne comprends pas cette phrase."). A plan that asks or confirms is accepted: it will ask when the shortcut is heard.
- `200` with the stored shortcut; it replaces any shortcut with the same id.

`DELETE /api/v1/assist/shortcuts/{id}`: `204`, `404` when unknown.
`GET /api/v1/assist/shortcuts`: `{shortcuts:[…]}`, newest first.

A change is broadcast to the open pages (a new `WsEvent::AssistShortcutsChanged`) so the Shortcuts page refreshes.

### The Assistant page

A turn whose sentence was typed or heard (trace `tapped` false, `simulate` false) and that is **not understood** or **marked Wrong** shows **Teach** (« Apprendre ») next to Wrong. It opens a small form under the turn:

```
« il fait sombre dans le salon »
Ça veut dire : [ allume la lumière du salon        ]  [Apprendre] [Annuler]
```

Save sends the turn's sentence as `phrase`, the field as `means`, and the turn's trace `lang` as `lang` (so a satellite's French turn teaches a French shortcut even on an English page). On success the form closes and the turn shows « Raccourci appris » / "Shortcut learned"; a `422` shows the hub's message under the field and keeps it open. Teaching does not re-run anything: the user says the phrase again.

### Settings → Assistant → Shortcuts

A new page in the Assistant group (`/settings/assistant-shortcuts`, « Raccourcis »), next to Voice, Listening and Sound:

```
Raccourcis
Une phrase apprise fait la même chose qu'une phrase que l'assistant comprend déjà.

[Français] [English]
« il fait sombre dans le salon »  →  « allume la lumière du salon »   7 déc.   [Supprimer]
« bonne nuit »                    →  « éteins tout »                  3 déc.   [Supprimer]

+ Ajouter   (phrase, ça veut dire, Apprendre)
```

One tab per language (the screen's language first). Delete asks for a confirmation. The add form is the same validation as Teach. Empty: "No shortcuts yet. Teach one from a turn on the Assistant page."

### Docs and TODO

- `docs/users/assistant.md`: a "Shortcuts" section (teach, hear, the settings page, the rules above); Simulation and Wrong mentions Teach.
- `docs/reference/http-api.md`: the three endpoints and the trace's `shortcut` field.
- `TODOS.md`: the item marked `[x]`, noting English had already shipped and the phone shares the hub's shortcuts.

### Testing

- `nidoo-assist`: matching key (case, accents, punctuation, `?`, number forms, `+1` differs from `1`, different words differ); lookup by language.
- Hub: a heard shortcut plans `means` with the trace row; trace `lang` and `tapped` are set; old turns without them still read; a pending answer wins over a shortcut; a satellite client keeps its room through a shortcut; a shortcut whose `means` asks still asks; teach validation (empty, too long, same key, not understood, cap); replace by same phrase; delete; the retained document round-trips and an unreadable one is ignored.
- Web: Teach appears only on not-understood or wrong typed turns; a `422` keeps the form with the message; the Shortcuts page lists per language and deletes after confirm (browser tests, one file at a time).

## Left to the builder

Exact wording of replies and labels in both languages; the module layout; the hash function for the id; where the new settings page sits in the Assistant group's order; the WebSocket event's exact name.
