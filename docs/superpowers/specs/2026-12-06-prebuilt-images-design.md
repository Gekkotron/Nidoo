# Prebuilt images and "update available"

Kanban T-037, from TODOS.md ("Home Assistant gaps", P1). Approved 2026-12-06.

## Why

CI only tests and builds the docs, so every install and every `tools/update.sh` compiles the
whole workspace on the home server. The last update on the GEEKOM took 12 minutes, almost all
of it compiling. On a Raspberry Pi it takes far longer. Users also have no way to tell from the
web UI that a newer version exists.

## Goals

- Every release publishes multi-arch (amd64, arm64) images of the hub and of nidoo-sound to
  `ghcr.io`.
- `compose.yml` pulls those images by default; building from source stays possible.
- `tools/update.sh` pulls instead of compiling.
- The hub checks for a newer release and the web UI says so.

## Non-goals

- A one-click update from the web UI. The hub would need the Docker socket, which hands it root
  on the host.
- 32-bit ARM (armv7) images.
- Changelogs inside the web UI: the GitHub Release page carries the notes.

## Anti-goals

- An update check that cannot be turned off, or that sends anything about the house.
- Telling a user to update to a version whose images cannot be pulled yet.
- Filling the GitHub Actions cache (10 GB, shared with CI's rust-cache and sccache) with image
  layers.

## Constraints found

- A "release" is the tag `vX.Y.Z` that `version.yml` pushes after every merge to main. A tag
  pushed with `GITHUB_TOKEN` starts no workflow, so the image build cannot trigger on `push: tags`.
- The repo is public: `ubuntu-24.04-arm` runners are free. Rust plus the wasm UI under QEMU
  takes hours and risks the 6 h job limit.
- There are no GitHub Releases yet.
- The hub reads only the bootstrap `NIDOO_*` keys (`mqtt.`, `history.url`, `http.`, `log.`) from
  the environment, so a `NIDOO_VERSION` in `.env` (also the hub's `env_file`) is ignored by it.

## Approaches

1. **Native runner per architecture, merged into one manifest (picked).** Each platform builds
   on its own runner, pushes by digest, and a last job writes the multi-arch tags. As fast as one
   native build.
2. QEMU emulation on one runner: simplest YAML, but hours per arm64 build.
3. Cross-compiling in the Dockerfile (`--platform=$BUILDPLATFORM`): fast, but reshapes the
   Dockerfile around native deps (sherpa-onnx, OpenSSL). Too risky for the gain.

## Decisions

Human's decisions:

- The update check is **on by default**, with a switch in Settings to turn it off.
- `compose.yml` pulls **`latest`**; an optional `NIDOO_VERSION` in `.env` pins a version.
- Approach 1.

### Publishing (`.github/workflows/images.yml`)

- Triggers: `workflow_run` of "Version bump" (completed, success), and `workflow_dispatch` with
  a `tag` input to publish (or republish) a given tag.
- A `tag` job picks the newest `v*` tag on main (or the dispatched one) and skips when a GitHub
  Release already exists for it (a bump-skipped run, a rerun).
- `build` matrix: image {hub = target `runtime`, sound = target `sound`} × platform {amd64 on
  `ubuntu-24.04`, arm64 on `ubuntu-24.04-arm`}. buildx pushes by digest; the digest goes up as
  an artifact.
- Layer cache: a registry cache in ghcr (`<image>:buildcache-<arch>`, `mode=max`), never the
  GitHub Actions cache.
- `merge` (per image): `docker buildx imagetools create` with tags `X.Y.Z` and `latest`, OCI
  labels from `docker/metadata-action` (source, version, revision).
- `release`: once both images are merged, `gh release create vX.Y.Z --generate-notes`. The
  Release is the signal that the images can be pulled.
- Pull requests that touch `Dockerfile` or `images.yml` run the `build` matrix without pushing,
  so Dockerfile changes are checked before merge.
- Image names: `ghcr.io/<owner lowercased>/nidoo` and `…/nidoo-sound`.

### Compose and update script

- `compose.yml`: `hub` and `init` use `ghcr.io/gekkotron/nidoo:${NIDOO_VERSION:-latest}`,
  `sound` uses `ghcr.io/gekkotron/nidoo-sound:${NIDOO_VERSION:-latest}`. The `build:` sections
  stay: with both, Compose pulls first and builds only when the pull fails, and `up --build`
  still builds from source.
- `tools/update.sh`: after `git pull`, `docker compose pull` then `docker compose up -d`
  (same hub-only/all choice as today, same sound handling). A new `--build` flag keeps the old
  compile-on-host path. When the pull fails it says so and falls back to a build. After pulling,
  it compares the image's `org.opencontainers.image.version` label with the checkout's version
  and warns when the image is older (CI still publishing).

### Update check (hub)

- `SystemSection.update_check` / `SystemConfig.update_check`, default **true**, saved live like
  `notify` (no restart).
- A task asks `https://api.github.com/repos/Gekkotron/Nidoo/releases/latest` one minute after
  start, then every 6 hours, and right away when the switch is turned on. Nothing is sent but
  the request itself (User-Agent `nidoo/<version>`). While the switch is off nothing leaves the
  LAN.
- The result is compared with the hub's own `CARGO_PKG_VERSION` as `major.minor.patch`
  numbers; a tag that does not parse is never "newer".
- `GET /api/v1/system/update` → `ReleaseView { current, enabled, latest, available, url,
  checkedAt, error }`. `PUT /api/v1/system/update` with `{"enabled": bool}` saves the switch
  and returns the view (`422` bad body, `503` database down, as for `notify`).

### Web UI

- Settings → About: a "Check for updates" switch with a one-line hint (asks GitHub every 6 hours,
  nothing about the house is sent), and, when a newer release exists, a note "vX.Y.Z is
  available" with a link to the release and the command `tools/update.sh`.
- The About row in the Settings list shows "vA.B.C · update available" when one is.
- Strings in English and French.

## Left to the builder

- Exact copy and styling, in the existing Settings patterns.
- Back-off on a failed check (keep the 6-hour period; store the error for the view).
- Docs: install-on-linux (install, upgrade, pinning, building from source), http-api, web-ui.
- After the first publish the ghcr packages may be created private: the PR says to check that
  both are Public in the package settings.
