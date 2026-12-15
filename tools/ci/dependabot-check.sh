#!/usr/bin/env bash
# Fails when .github/dependabot.yml points at a directory without the manifest its
# ecosystem reads, or when a manifest in the repo has no entry (a new workspace or
# package that would silently never get update pull requests).
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

config=.github/dependabot.yml
status=0

# The parser reads one "directory:" per entry. The multi-directory form would be
# silently skipped, so refuse it instead of failing later with a false report.
if grep -qE '^[[:space:]]*directories:' "$config"; then
  echo "$config: the directories: list is not supported, write one entry per directory" >&2
  exit 1
fi

# Prints "<ecosystem> <directory>" for each update entry. Quotes and trailing
# comments are stripped from the values.
entries() {
  awk '
    /package-ecosystem:/ { eco = $NF; gsub(/["\047]/, "", eco) }
    /^[[:space:]]+directory:/ {
      dir = $2
      sub(/#.*/, "", dir)
      gsub(/["\047]/, "", dir)
      print eco, dir
    }
  ' "$config"
}

manifest_for() {
  case "$1" in
    cargo) echo Cargo.toml ;;
    npm) echo package.json ;;
    github-actions) echo .github/workflows ;;
    *) echo "dependabot-check: unknown ecosystem $1" >&2; return 1 ;;
  esac
}

declared=$(entries)
[ -n "$declared" ] || { echo "dependabot-check: no update entries in $config" >&2; exit 1; }

while read -r eco dir; do
  m=$(manifest_for "$eco")
  if [ "$eco" = github-actions ]; then
    path=".github/workflows"
  else
    path="${dir#/}/$m"
    path="${path#/}"
  fi
  if [ ! -e "$path" ]; then
    echo "$config: $eco entry for $dir, but $path does not exist"
    status=1
  fi
done <<< "$declared"

# Every tracked lock file needs an entry, except the throwaway wake spike (macOS only,
# never built by CI).
while read -r file; do
  [ "$file" = satellite/mac/spike/Cargo.lock ] && continue
  dir=$(dirname "$file")
  [ "$dir" = . ] && dir=/ || dir=/$dir
  case "$file" in
    Cargo.lock|*/Cargo.lock) eco=cargo ;;
    package-lock.json|*/package-lock.json) eco=npm ;;
  esac
  if ! grep -qxF "$eco $dir" <<< "$declared"; then
    echo "$config: no $eco entry for $dir (it has $(basename "$file"))"
    status=1
  fi
done < <(git ls-files 'Cargo.lock' '**/Cargo.lock' 'package-lock.json' '**/package-lock.json')

exit "$status"
