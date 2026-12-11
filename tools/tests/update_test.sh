#!/usr/bin/env bash
# Tests for tools/update.sh. Each test builds a throwaway repo layout, puts
# stub `git` and `docker` first on PATH (they only log their arguments) and
# asserts on the files and the log afterwards.
#
# Usage: tools/tests/update_test.sh
set -euo pipefail

SRC="$(cd "$(dirname "$0")/../.." && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

T=""
OUT=""
LOG=""

fail() { echo "FAIL: $*" >&2; [ -n "$OUT" ] && echo "--- output ---" >&2 && echo "$OUT" >&2; [ -n "$LOG" ] && [ -f "$LOG" ] && echo "--- log ---" >&2 && cat "$LOG" >&2; exit 1; }

# Fresh layout in $T with the stubs; sets T, LOG.
setup() {
  T="$(mktemp -d "$WORK/case.XXXXXX")"
  LOG="$T/calls.log"
  OUT=""
  mkdir -p "$T/repo/tools" "$T/bin"
  cp "$SRC/tools/update.sh" "$T/repo/tools/update.sh"
  : > "$LOG"
  cat > "$T/bin/git" <<STUB
#!/usr/bin/env bash
echo "git \$*" >> "$LOG"
if [ "\${1:-}" = pull ] && [ -n "\${STUB_GIT_NEW_SCRIPT:-}" ]; then
  printf '%s\n' '#!/usr/bin/env bash' 'echo "NEW VERSION \$*"' > "$T/repo/tools/update.sh"
fi
STUB
  # STUB_SOUND: unset (no nidoo-sound container), "running" or "stopped".
  # STUB_UNPULLABLE=TEXT: `docker pull` fails for the images whose name holds
  # TEXT. `docker compose pull` would still exit 0, as the real one does for a
  # service that has a `build:` section. STUB_IMAGE_VERSION: the version label
  # `image inspect` reports.
  cat > "$T/bin/docker" <<STUB
#!/usr/bin/env bash
echo "docker \$*" >> "$LOG"
case "\$*" in
  *" ps "*" sound")
    case "\${STUB_SOUND:-}:\$*" in
      running:*|stopped:*--all*) echo 0123abcd ;;
    esac
    ;;
  *"config --images"*)
    case "\$*" in
      *" sound") echo ghcr.io/gekkotron/nidoo-sound:latest ;;
      *" hub") echo ghcr.io/gekkotron/nidoo:latest ;;
      *) printf '%s\n' ghcr.io/gekkotron/nidoo:latest eclipse-mosquitto:2.0.22 \\
           timescale/timescaledb:2.30.2-pg17 ghcr.io/gekkotron/nidoo:latest ;;
    esac
    ;;
  "pull "*)
    case "\$2" in
      *"\${STUB_UNPULLABLE:-no such image}"*) exit 1 ;;
    esac
    ;;
  "image inspect"*)
    [ -n "\${STUB_IMAGE_VERSION:-}" ] || exit 1
    echo "\$STUB_IMAGE_VERSION"
    ;;
esac
STUB
  chmod +x "$T/bin/git" "$T/bin/docker"
}

run_update() {
  OUT="$(cd "$T/repo" && PATH="$T/bin:$PATH" bash tools/update.sh "$@" 2>&1)" || fail "update.sh exited non-zero"
}

assert_log() { grep -Fxq -- "$1" "$LOG" || fail "log lacks line: $1"; }
assert_no_log() { ! grep -Fxq -- "$1" "$LOG" || fail "log has unexpected line: $1"; }
assert_file() { [ -f "$1" ] || fail "missing file: $1"; }
assert_content() { [ "$(cat "$1")" = "$2" ] || fail "$1 is '$(cat "$1")', expected '$2'"; }
assert_out() { case "$OUT" in *"$1"*) ;; *) fail "output lacks: $1" ;; esac; }

HUB_PULL='docker pull ghcr.io/gekkotron/nidoo:latest'
HUB='docker compose up -d hub'
ALL='docker compose up -d'
HUB_BUILD='docker compose up -d --build hub'
ALL_BUILD='docker compose up -d --build'

test_moves_legacy_files() {
  setup
  mkdir -p "$T/repo/secrets" "$T/repo/data"
  echo '{}' > "$T/repo/data/hub.json"
  echo fb > "$T/repo/secrets/firebase.json"
  echo sc > "$T/repo/secrets/solcast.key"
  echo readme > "$T/repo/secrets/README.md"
  run_update
  assert_content "$T/repo/data/secrets/firebase.json" fb
  assert_content "$T/repo/data/secrets/solcast.key" sc
  [ ! -e "$T/repo/secrets/firebase.json" ] || fail "firebase.json not moved"
  assert_file "$T/repo/secrets/README.md"
  [ ! -e "$T/repo/data/secrets/README.md" ] || fail "README.md was moved"
  assert_out "moved "
  assert_log "$HUB"
  assert_no_log "$ALL"
  assert_log "docker compose logs --tail 20 hub"
}

test_never_overwrites_data() {
  setup
  mkdir -p "$T/repo/secrets" "$T/repo/data/secrets"
  echo oldkey > "$T/repo/secrets/firebase.json"
  echo newkey > "$T/repo/data/secrets/firebase.json"
  run_update
  assert_content "$T/repo/data/secrets/firebase.json" newkey
  assert_content "$T/repo/secrets/firebase.json" oldkey
  assert_out "data/secrets/firebase.json already exists; secrets/firebase.json left in place"
}

test_bundled_runs_everything() {
  setup
  mkdir -p "$T/repo/data"
  echo '{}' > "$T/repo/data/bundled.json"
  run_update
  assert_log "$ALL"
  assert_no_log "$HUB"
}

test_override_runs_everything() {
  setup
  mkdir -p "$T/repo/data"
  echo '{}' > "$T/repo/data/hub.json"
  echo 'services: {}' > "$T/repo/compose.override.yml"
  run_update
  assert_log "$ALL"
  assert_no_log "$HUB"
}

test_flags_win() {
  setup
  mkdir -p "$T/repo/data"
  echo '{}' > "$T/repo/data/hub.json"
  run_update --all
  assert_log "$ALL"
  assert_no_log "$HUB"
  setup
  mkdir -p "$T/repo/data"
  echo '{}' > "$T/repo/data/bundled.json"
  run_update --hub-only
  assert_log "$HUB"
  assert_no_log "$ALL"
}

test_reexecs_after_pull() {
  setup
  STUB_GIT_NEW_SCRIPT=1 run_update
  assert_out "NEW VERSION"
  [ "$(grep -c '^git pull --rebase$' "$LOG")" = 1 ] || fail "pull should run exactly once"
  assert_no_log "$ALL"
}

test_uses_sudo_when_data_is_not_writable() {
  if [ "$(id -u)" = 0 ]; then echo "    skipped: running as root"; return; fi
  setup
  mkdir -p "$T/repo/secrets" "$T/repo/data"
  echo fb > "$T/repo/secrets/firebase.json"
  cat > "$T/bin/sudo" <<STUB
#!/usr/bin/env bash
echo "sudo \$*" >> "$LOG"
chmod u+w "$T/repo/data"
"\$@"
STUB
  chmod +x "$T/bin/sudo"
  chmod a-w "$T/repo/data"
  run_update || { chmod u+w "$T/repo/data"; exit 1; }
  chmod -R u+w "$T/repo/data"
  assert_out "data/ is owned by root; using sudo to move files into it"
  assert_log "sudo mv -n secrets/firebase.json data/secrets/firebase.json"
  assert_content "$T/repo/data/secrets/firebase.json" fb
}

HUP='docker compose kill -s HUP mosquitto'

test_reloads_the_bundled_broker() {
  setup
  mkdir -p "$T/repo/data"
  echo '{}' > "$T/repo/data/bundled.json"
  run_update
  assert_log "$ALL"
  [ "$(grep -n -Fx -- "$HUP" "$LOG" | cut -d: -f1)" -gt "$(grep -n -Fx -- "$ALL" "$LOG" | cut -d: -f1)" ] \
    || fail "the reload must come after the rebuild"
  setup
  mkdir -p "$T/repo/data"
  echo '{}' > "$T/repo/data/bundled.json"
  STUB_SOUND=running run_update
  [ "$(grep -n -Fx -- "$HUP" "$LOG" | cut -d: -f1)" -lt "$(grep -n -Fx -- "$SOUND_UP" "$LOG" | cut -d: -f1)" ] \
    || fail "the reload must come before nidoo-sound restarts"
}

test_no_reload_without_the_bundled_broker() {
  setup
  mkdir -p "$T/repo/data"
  echo '{}' > "$T/repo/data/hub.json"
  run_update
  assert_no_log "$HUP"
  setup
  touch "$T/repo/compose.override.yml"
  run_update
  assert_log "$ALL"
  assert_no_log "$HUP"
  setup
  mkdir -p "$T/repo/data"
  echo '{}' > "$T/repo/data/bundled.json"
  run_update --hub-only
  assert_no_log "$HUP"
}

SOUND_PULL='docker pull ghcr.io/gekkotron/nidoo-sound:latest'
SOUND_UP='docker compose --profile sound up -d sound'
SOUND_UP_BUILD='docker compose --profile sound up -d --build sound'
SOUND_BUILD='docker compose --profile sound build sound'

test_updates_a_running_sound() {
  for flag in --all --hub-only; do
    setup
    STUB_SOUND=running run_update "$flag"
    assert_log "$SOUND_PULL"
    assert_log "$SOUND_UP"
    assert_no_log "$SOUND_BUILD"
    assert_no_log "$SOUND_UP_BUILD"
    assert_out "nidoo-sound is running: updating and restarting it"
  done
  [ "$(grep -n -Fx -- "$SOUND_UP" "$LOG" | cut -d: -f1)" -gt "$(grep -n -Fx -- "$HUB" "$LOG" | cut -d: -f1)" ] \
    || fail "sound must be updated after the hub"
}

test_updates_a_stopped_sound_without_starting_it() {
  setup
  STUB_SOUND=stopped run_update
  assert_log "$SOUND_PULL"
  assert_no_log "$SOUND_BUILD"
  assert_no_log "$SOUND_UP"
  assert_out "nidoo-sound is stopped: updating its image, leaving it stopped"
}

test_leaves_sound_alone_when_not_installed() {
  setup
  run_update
  assert_no_log "$SOUND_PULL"
  assert_no_log "$SOUND_UP"
  assert_no_log "$SOUND_BUILD"
}

test_pulls_before_restarting() {
  setup
  mkdir -p "$T/repo/data"
  echo '{}' > "$T/repo/data/hub.json"
  run_update
  assert_log "$HUB_PULL"
  assert_log "$HUB"
  assert_no_log "$HUB_BUILD"
  [ "$(grep -n -Fx -- "$HUB" "$LOG" | cut -d: -f1)" -gt "$(grep -n -Fx -- "$HUB_PULL" "$LOG" | cut -d: -f1)" ] \
    || fail "the restart must come after the pull"
  setup
  run_update --all
  assert_log "$HUB_PULL"
  assert_log "docker pull eclipse-mosquitto:2.0.22"
  assert_log "docker pull timescale/timescaledb:2.30.2-pg17"
  [ "$(grep -c -Fx -- "$HUB_PULL" "$LOG")" = 1 ] || fail "the image init and hub share must be pulled once"
  assert_log "$ALL"
  assert_no_log "$ALL_BUILD"
  ! grep -q '^docker compose .*pull' "$LOG" || fail "docker compose pull hides a failed pull of a buildable image"
}

test_build_flag_compiles_here() {
  setup
  STUB_SOUND=running run_update --all --build
  assert_log "$ALL_BUILD"
  assert_log "$SOUND_UP_BUILD"
  ! grep -q '^docker .*pull' "$LOG" || fail "--build must not pull"
  setup
  STUB_SOUND=stopped run_update --hub-only --build
  assert_log "$HUB_BUILD"
  assert_log "$SOUND_BUILD"
}

test_a_failed_pull_builds_instead() {
  setup
  STUB_SOUND=running STUB_UNPULLABLE=gekkotron run_update --hub-only
  assert_log "$HUB_PULL"
  assert_log "$HUB_BUILD"
  assert_no_log "$HUB"
  assert_log "$SOUND_PULL"
  assert_log "$SOUND_UP_BUILD"
  assert_no_log "$SOUND_UP"
  assert_out "could not pull ghcr.io/gekkotron/nidoo:latest; building the images from this checkout instead"
  # Whole stack: the third-party images pull, the hub's does not.
  setup
  STUB_UNPULLABLE=gekkotron/nidoo: run_update --all
  assert_log "$ALL_BUILD"
  assert_no_log "$ALL"
  # Only nidoo-sound's image is missing: the hub still uses the pulled one.
  setup
  STUB_SOUND=stopped STUB_UNPULLABLE=nidoo-sound run_update --hub-only
  assert_log "$HUB"
  assert_no_log "$HUB_BUILD"
  assert_log "$SOUND_BUILD"
}

test_warns_when_the_image_lags_the_checkout() {
  setup
  printf '[workspace.package]\nversion = "0.1.30"\n' > "$T/repo/Cargo.toml"
  STUB_IMAGE_VERSION=0.1.29 run_update --all
  assert_out "the newest published image is 0.1.29 but this checkout is 0.1.30"
  setup
  printf '[workspace.package]\nversion = "0.1.30"\n' > "$T/repo/Cargo.toml"
  STUB_IMAGE_VERSION=0.1.30 run_update --all
  case "$OUT" in *"newest published image"*) fail "warned about an image that is current" ;; esac
  setup
  printf '[workspace.package]\nversion = "0.1.30"\n' > "$T/repo/Cargo.toml"
  echo 'NIDOO_VERSION=0.1.20' > "$T/repo/.env"
  STUB_IMAGE_VERSION=0.1.29 run_update --all
  assert_out "NIDOO_VERSION in .env pins the images to 0.1.20"
  case "$OUT" in *"newest published image"*) fail "warned despite a pin" ;; esac
}

test_rejects_bad_arguments() {
  setup
  if (cd "$T/repo" && PATH="$T/bin:$PATH" bash tools/update.sh --bogus >/dev/null 2>&1); then fail "--bogus accepted"; fi
  if (cd "$T/repo" && PATH="$T/bin:$PATH" bash tools/update.sh --all --hub-only >/dev/null 2>&1); then fail "--all --hub-only accepted"; fi
  [ ! -s "$LOG" ] || fail "git or docker ran despite bad arguments"
}

for t in test_moves_legacy_files test_never_overwrites_data test_bundled_runs_everything \
  test_override_runs_everything test_flags_win test_reexecs_after_pull \
  test_uses_sudo_when_data_is_not_writable test_reloads_the_bundled_broker \
  test_no_reload_without_the_bundled_broker test_updates_a_running_sound \
  test_updates_a_stopped_sound_without_starting_it test_leaves_sound_alone_when_not_installed \
  test_pulls_before_restarting test_build_flag_compiles_here test_a_failed_pull_builds_instead \
  test_warns_when_the_image_lags_the_checkout test_rejects_bad_arguments; do
  echo "==> $t"
  "$t"
done
echo "all update.sh tests passed"
