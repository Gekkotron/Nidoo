#!/usr/bin/env bash
# Upgrade a Docker install: pull the latest code, move a legacy ./secrets/
# into ./data/, then pull the prebuilt images and restart.
#
# Usage: tools/update.sh [--hub-only|--all] [--build]
#   --hub-only  update and restart only the hub (you run your own broker and database)
#   --all       update and restart the whole compose stack (hub, Mosquitto, TimescaleDB)
#   --build     build the images from this checkout instead of pulling them (compiles
#               the whole workspace: long on a small machine)
#
# The hub and nidoo-sound images come from ghcr.io (`latest`, or the release
# NIDOO_VERSION pins in .env). When the pull fails the script builds them here
# instead.
#
# Without a flag the script picks: the whole stack when data/bundled.json or
# compose.override.yml exists, the hub only when data/hub.json
# exists (own broker and database), the whole stack otherwise.
#
# Either way, nidoo-sound (the `sound` profile) is updated too when this
# install has its container: restarted if it was running, image only if it
# was stopped. An install that never started it is left alone.
#
# Runs from the repo root whatever the current directory, so compose.yml and
# ./data are the ones next to this checkout.
set -euo pipefail

# Everything lives in main so bash has read the whole script before
# `git pull` rewrites this file; the pulled version then runs the rest.
usage_error() {
  echo "$1" >&2
  echo "usage: tools/update.sh [--hub-only|--all] [--build]" >&2
  exit 2
}

main() {
  ROOT="$(cd "$(dirname "$0")/.." && pwd)"
  cd "$ROOT"

  # Check the arguments before touching anything. --pulled is internal: the
  # re-exec after `git pull` sets it, so the new version skips the pull.
  mode=""
  pulled=0
  BUILD=0
  for arg in "$@"; do
    case "$arg" in
      --build) BUILD=1 ;;
      --hub-only|--all)
        new=hub
        [ "$arg" = --all ] && new=all
        if [ -n "$mode" ] && [ "$mode" != "$new" ]; then
          usage_error "--hub-only and --all are mutually exclusive"
        fi
        mode="$new"
        ;;
      --pulled) pulled=1 ;;
      *) usage_error "unknown option: $arg" ;;
    esac
  done

  if [ "$pulled" = 0 ]; then
    echo "==> git pull --rebase"
    git pull --rebase
    exec "$ROOT/tools/update.sh" --pulled "$@"
  fi

  migrate_legacy_files

  reason=""
  if [ -n "$mode" ]; then
    reason="requested on the command line"
  elif [ -e data/bundled.json ] || [ -e compose.override.yml ]; then
    mode=all
    reason="bundled stack or compose.override.yml found"
  elif [ -e data/hub.json ]; then
    mode=hub
    reason="own broker and database"
  else
    mode=all
    reason="fresh install"
  fi

  if [ "$mode" = hub ]; then
    echo "==> $reason: updating the hub only"
    services=(hub)
  else
    echo "==> $reason: updating the whole stack"
    services=()
  fi
  if [ "$BUILD" = 0 ] && pull ${services[@]+"${services[@]}"}; then
    echo "==> docker compose up -d${services[*]+ ${services[*]}}"
    docker compose up -d ${services[@]+"${services[@]}"}
    check_image_version
  else
    echo "==> docker compose up -d --build${services[*]+ ${services[*]}}"
    docker compose up -d --build ${services[@]+"${services[@]}"}
  fi

  # init may have added a login or the ACL to the bundled broker's files; a
  # running Mosquitto only reads them again on SIGHUP, which keeps every
  # client connected. Before nidoo-sound restarts, so the broker already
  # knows its login.
  if [ "$mode" = all ] && [ -e data/bundled.json ]; then
    echo "==> docker compose kill -s HUP mosquitto"
    docker compose kill -s HUP mosquitto || echo "could not reload Mosquitto; restart it with: docker compose restart mosquitto"
  fi

  update_sound

  echo "==> docker compose logs --tail 20 hub"
  docker compose logs --tail 20 hub
}

# Usage: pull [--profile NAME] [service...]
# Pulls the images of the given services (all of them when none is given).
# Fails when --build was asked for or an image cannot be pulled, so the caller
# builds.
#
# One `docker pull` per image rather than `docker compose pull`: compose exits
# 0 when the image of a service that has a `build:` section (hub, init, sound)
# cannot be pulled, it only warns that it must be built. The `up -d` that
# follows would then keep an older local image and look successful.
pull() {
  [ "$BUILD" = 0 ] || return 1
  local profile=() images image
  if [ "${1:-}" = --profile ]; then
    profile=(--profile "$2")
    shift 2
  fi
  if ! images="$(docker compose ${profile[@]+"${profile[@]}"} config --images "$@" | sort -u)" || [ -z "$images" ]; then
    echo "==> could not list the images; building them from this checkout instead"
    return 1
  fi
  for image in $images; do
    echo "==> docker pull $image"
    if ! docker pull "$image"; then
      echo "==> could not pull $image; building the images from this checkout instead"
      return 1
    fi
  done
}

# Right after a merge, CI is still publishing the new release: the `latest`
# image is then older than this checkout. Say so instead of looking updated.
check_image_version() {
  local pin want got
  pin="$(sed -n 's/^NIDOO_VERSION=//p' .env 2>/dev/null | tail -n 1 || true)"
  if [ -n "$pin" ]; then
    echo "==> NIDOO_VERSION in .env pins the images to $pin"
    return
  fi
  want="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml 2>/dev/null | head -n 1 || true)"
  got="$(docker image inspect --format '{{ index .Config.Labels "org.opencontainers.image.version" }}' ghcr.io/gekkotron/nidoo:latest 2>/dev/null || true)"
  if [ -n "$want" ] && [ -n "$got" ] && [ "$want" != "$got" ]; then
    echo "==> the newest published image is $got but this checkout is $want:"
    echo "    its images are probably still being built. Run tools/update.sh again"
    echo "    in a while, or tools/update.sh --build to build them here now."
  fi
}

# nidoo-sound sits behind the `sound` profile, so the `up` above never
# touches it: update it here when this install has its container.
update_sound() {
  if [ -n "$(docker compose --profile sound ps --quiet sound)" ]; then
    echo "==> nidoo-sound is running: updating and restarting it"
    if pull --profile sound sound; then
      echo "==> docker compose --profile sound up -d sound"
      docker compose --profile sound up -d sound
    else
      echo "==> docker compose --profile sound up -d --build sound"
      docker compose --profile sound up -d --build sound
    fi
  elif [ -n "$(docker compose --profile sound ps --all --quiet sound)" ]; then
    echo "==> nidoo-sound is stopped: updating its image, leaving it stopped"
    if ! pull --profile sound sound; then
      echo "==> docker compose --profile sound build sound"
      docker compose --profile sound build sound
    fi
  fi
}

# Runs a command through sudo when data/ is not writable by this user.
SUDO=""
priv() {
  if [ -n "$SUDO" ]; then
    sudo "$@"
  else
    "$@"
  fi
}

# Old installs kept ./secrets/*; the hub now reads ./data/.
# Never overwrite anything already in ./data/.
migrate_legacy_files() {
  # The old compose bind-mounted ./data, so Docker created it as root.
  if [ -d data ] && [ ! -w data ]; then
    echo "data/ is owned by root; using sudo to move files into it"
    SUDO=sudo
  fi

  if [ -d secrets ]; then
    for f in secrets/*; do
      [ -f "$f" ] || continue
      name="$(basename "$f")"
      [ "$name" = README.md ] && continue
      if [ -e "data/secrets/$name" ]; then
        echo "data/secrets/$name already exists; $f left in place"
      else
        priv mkdir -p -m 700 data/secrets
        priv mv -n "$f" "data/secrets/$name"
        echo "moved $f -> data/secrets/$name"
      fi
    done
  fi
}

main "$@"
