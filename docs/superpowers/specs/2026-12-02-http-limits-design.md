# Generic HTTP limits (design)

TODOS.md, "Project review (2026-11-27)", P3 "Generic HTTP limits".

## Intent

Hardening, not a fix for an observed incident: a slow handler or a runaway client must not leave the
hub stuck or overloaded over HTTP. Today `/api/v1` has CORS and nothing else: no time limit, no cap on
concurrent requests, and a body cap only by axum's implicit 2 MB default on `Json`/`Bytes`/`String`
(the restore and TTS uploads disable it and enforce their own).

## Goals

- Every `/api/v1` route is time-limited and counted against a concurrency cap by default, so a new
  route is protected without anyone remembering to opt in.
- Over a limit the client gets a JSON error at once (same shape as the other API errors), never a
  hang or an unbounded queue.
- The 2 MB body cap is explicit and tested.

## Non-goals

- Per-outbound-call timeouts (Frigate, geocoding, Solcast, MQTT replies): the request time limit
  drops the handler future, which cancels whatever it awaited.
- `/ws`, `/mcp`, the setup routes (`/api/v1/setup/...`, merged outside the `/api/v1` nest) and the
  web UI: they keep their own lifecycles and are untouched.
- Showing the rejections on the System page.
- Auth or per-client rate limiting.

## Approaches

- **A. Default limits on `/api/v1` with long routes opted out** (picked by the user): a short group
  with a time limit and a concurrency cap, a long group without them, explicit body cap. Protects new
  routes by default; costs classifying the routes once.
- B. Targeted outbound timeouts only: precise, but new routes stay unprotected and nothing guards
  against overload.
- C. A plus B: little beyond A, since A's time limit already cancels a hung outbound call.

## Design

- **Two groups in `api::routes()`** (and the merged `tts`, `sound`, `stt`, `backup` routers):
  - *Long* (no time limit, no cap): `GET /cameras/{id}/stream` (Frigate MJPEG, never ends),
    `GET /backup/download`, `POST /backup/restored-z2m/download`,
    `PUT /assist/tts/uploads/{id}/files/{name}`, `POST /backup/test` (the FTP probe bounds its own
    steps), `POST /ambiances/{id}/apply` (spawned, bounded by `RunLock`) (moved after the final
    review).
  - *Short*: everything else, `/assist` included (it is local, no model call).
- **One middleware** on the short group (`axum::middleware::from_fn_with_state`, no new crate):
  - `Semaphore::try_acquire` on a shared semaphore of **64** permits; none free → `503` JSON
    `"the hub is busy, try again"`.
  - `tokio::time::timeout(30 s, next.run(req))`; elapsed → `503` JSON
    `"the request took too long"`. 30 s matches the history read limit (PR #256).
  - A `warn!` log line for each rejection (route path, which limit).
  - Both limits cover the time until the response starts: the permit is released and the clock stops
    once the handler returns its response, so a streamed body is never cut and never holds a permit.
    The long group still matters for handlers that read a large request body themselves (the TTS
    upload) or may wait before answering (Frigate connect for the stream, building a download).
    *(Builder's note, found while planning.)*
- **Body cap**: `DefaultBodyLimit::max(2 MiB)` on the `/api/v1` nest; the two upload routes keep their
  route-level override (innermost layer wins).
- The limits are constants in `http/`, not config keys.

## Tests

- A route over the time limit answers 503 JSON (a test-only short limit).
- With all permits held, the next short request answers 503 at once; every long route still answers
  (checked on the real router with zero permits).
- A JSON body over 2 MiB on a normal route answers 413; the TTS upload still accepts a large file.

## Left to the builder

- Decided while planning: a public `Limits` and `router_with_limits` constructor (same pattern as
  `router_with` / `router_with_solcast`) let tests inject a shorter limit or fewer permits; each
  merged sub-router exposes a `long_routes()` beside its `routes()`.
- Branch from `origin/main`; rebase over #255/#256 if they merge first.
