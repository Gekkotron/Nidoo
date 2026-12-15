#!/usr/bin/env bash
# Tests for tools/ci/dependabot-check.sh. Each case builds a throwaway git repo
# with a dependabot.yml and lock files, copies the script in, and asserts on its
# exit status and output.
#
# Usage: tools/tests/dependabot-check_test.sh
set -euo pipefail

SRC="$(cd "$(dirname "$0")/../.." && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

T=""
OUT=""
CODE=0

fail() { echo "FAIL: $*" >&2; [ -n "$OUT" ] && echo "--- output ---" >&2 && echo "$OUT" >&2; exit 1; }

# Fresh repo in $T with the script; the root holds Cargo.lock and Cargo.toml.
setup() {
  T="$(mktemp -d "$WORK/case.XXXXXX")"
  mkdir -p "$T/tools/ci" "$T/.github/workflows"
  cp "$SRC/tools/ci/dependabot-check.sh" "$T/tools/ci/"
  : > "$T/Cargo.toml"
  : > "$T/Cargo.lock"
  : > "$T/.github/workflows/ci.yml"
  git -C "$T" init -q
  git -C "$T" add -A
  OUT=""
}

run() {
  set +e
  OUT="$(cd "$T" && bash tools/ci/dependabot-check.sh 2>&1)"
  CODE=$?
  set -e
}

expect_pass() {
  run
  [ "$CODE" -eq 0 ] || fail "$1: expected exit 0, got $CODE"
}

expect_fail() {
  run
  [ "$CODE" -ne 0 ] || fail "$1: expected a failure, got exit 0"
}

# 1. The plain layout passes.
setup
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo
    directory: /
    schedule:
      interval: weekly
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
YML
git -C "$T" add -A
expect_pass "plain layout"

# 2. A quoted directory resolves to the real path.
setup
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo
    directory: "/"
    schedule:
      interval: weekly
  - package-ecosystem: github-actions
    directory: '/'
    schedule:
      interval: weekly
YML
git -C "$T" add -A
expect_pass "quoted directory"

# 3. A trailing comment does not become part of the directory.
setup
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo
    directory: / # the hub workspace
    schedule:
      interval: weekly
  - package-ecosystem: github-actions
    directory: /   # actions
    schedule:
      interval: weekly
YML
git -C "$T" add -A
expect_pass "trailing comment"

# 4. A directory that does not exist is still caught, quoted or not.
setup
mkdir -p "$T/website"
: > "$T/website/package-lock.json"
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo
    directory: /
    schedule:
      interval: weekly
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
  - package-ecosystem: npm
    directory: "/website" # covered
    schedule:
      interval: weekly
YML
git -C "$T" add -A
run
[ "$CODE" -ne 0 ] || fail "quoted npm entry: the manifest is missing, expected failure"
# The npm entry is covered by its lock file but its manifest is missing: the
# error must name the directory, not a mangled path.
case "$OUT" in *"npm entry for /website"*) ;; *) fail "quoted npm entry: message should name /website" ;; esac

# 5. An uncovered lock file is reported.
setup
mkdir -p "$T/satellite/mac"
: > "$T/satellite/mac/Cargo.lock"
: > "$T/satellite/mac/Cargo.toml"
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo
    directory: /
    schedule:
      interval: weekly
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
YML
git -C "$T" add -A
expect_fail "uncovered satellite/mac lock file"

# 6. The multi-directory form is rejected loudly instead of failing falsely.
setup
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo
    directories:
      - /
      - /satellite/mac
    schedule:
      interval: weekly
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
YML
git -C "$T" add -A
expect_fail "directories: list"
case "$OUT" in *"directories"*) ;; *) fail "directories: list should be named in the message" ;; esac

# 7. A directory with regex characters matches exactly (grep -F), not as a pattern.
setup
mkdir -p "$T/web.app"
: > "$T/web.app/package-lock.json"
: > "$T/web.app/package.json"
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo
    directory: /
    schedule:
      interval: weekly
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
  - package-ecosystem: npm
    directory: /webXapp
    schedule:
      interval: weekly
YML
git -C "$T" add -A
# webXapp has a manifest, so only the lock-file lookup can fail: a regex match
# (/web.app matching /webXapp) would wrongly pass.
mkdir -p "$T/webXapp"
: > "$T/webXapp/package.json"
git -C "$T" add -A
expect_fail "regex lookalike must not cover web.app"
case "$OUT" in *"no npm entry for /web.app"*) ;; *) fail "regex lookalike: message should name /web.app" ;; esac

# 8. A trailing comment does not become the ecosystem.
setup
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo # the hub
    directory: /
    schedule:
      interval: weekly
  - package-ecosystem: "github-actions"   # actions
    directory: /
    schedule:
      interval: weekly
YML
git -C "$T" add -A
expect_pass "trailing comment on the ecosystem"

# 9. A group without update-types would fold major bumps in with the rest.
setup
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo
    directory: /
    schedule:
      interval: weekly
    groups:
      cargo-minor-patch:
        update-types: [minor, patch]
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
    groups:
      actions:
        patterns: ["*"]
YML
git -C "$T" add -A
expect_fail "group without update-types"
case "$OUT" in *"group actions"*) ;; *) fail "group without update-types: message should name the group" ;; esac

# 10. Groups that all list update-types pass, patterns or not.
setup
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo
    directory: /
    schedule:
      interval: weekly
    groups:
      cargo-minor-patch:
        update-types: [minor, patch]
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
    groups:
      actions:
        patterns: ["*"]
        update-types:
          - minor
          - patch
YML
git -C "$T" add -A
expect_pass "groups with update-types"

# 11. A group whose update-types lets major in is caught, inline list.
setup
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo
    directory: /
    schedule:
      interval: weekly
    groups:
      cargo-all:
        update-types: [major, "minor", patch] # everything
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
YML
git -C "$T" add -A
expect_fail "inline update-types with major"
case "$OUT" in *"group cargo-all lists major"*) ;; *) fail "inline major: message should name the group and major" ;; esac

# 12. The same with a block list.
setup
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo
    directory: /
    schedule:
      interval: weekly
    groups:
      cargo-minor-patch:
        update-types: [minor, patch]
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
    groups:
      actions:
        update-types:
          - minor
          - 'major' # oops
YML
git -C "$T" add -A
expect_fail "block update-types with major"
case "$OUT" in *"group actions lists major"*) ;; *) fail "block major: message should name the group and major" ;; esac
case "$OUT" in *"cargo-minor-patch"*) fail "block major: the minor/patch group must not be reported" ;; esac

# 13. A group written as a flow mapping is refused with a message saying so,
# not reported as having no update-types.
setup
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo
    directory: /
    schedule:
      interval: weekly
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
    groups:
      actions: {patterns: ["*"], update-types: [minor, patch]}
YML
git -C "$T" add -A
expect_fail "flow-mapping group"
case "$OUT" in *"group actions is written inline"*) ;; *) fail "flow-mapping group: message should say it is inline" ;; esac
case "$OUT" in *"no update-types"*) fail "flow-mapping group: must not claim the group has no update-types" ;; esac

# 14. A semver-major ignore rule next to the groups is not read as a group's
# update-types.
setup
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo
    directory: /
    schedule:
      interval: weekly
    groups:
      cargo-minor-patch:
        update-types: [minor, patch]
    ignore:
      - dependency-name: "*"
        update-types: ["version-update:semver-major"]
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
YML
git -C "$T" add -A
expect_pass "ignore rule beside groups"

# 15. A flow list of update-types spread over several lines is refused, not read
# as an empty list (its major would slip through).
setup
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo
    directory: /
    schedule:
      interval: weekly
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
    groups:
      actions:
        update-types: [
          minor, major
        ]
YML
git -C "$T" add -A
expect_fail "multi-line flow list"
case "$OUT" in *"group actions writes update-types over several lines"*) ;; *) fail "multi-line flow list: message should say so" ;; esac
# 16. An update-types key with no value (YAML null) counts as no filter, so
# majors would be grouped too.
setup
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo
    directory: /
    schedule:
      interval: weekly
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
    groups:
      actions:
        update-types:
        patterns: ["*"]
YML
git -C "$T" add -A
expect_fail "bare update-types"
case "$OUT" in *"group actions has an empty update-types"*) ;; *) fail "bare update-types: message should say update-types is empty" ;; esac
# 17. The same with an empty list.
setup
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo
    directory: /
    schedule:
      interval: weekly
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
    groups:
      actions:
        update-types: []
YML
git -C "$T" add -A
expect_fail "empty update-types list"
case "$OUT" in *"group actions has an empty update-types"*) ;; *) fail "empty update-types list: message should say update-types is empty" ;; esac
# 18. The same with an explicit null.
setup
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo
    directory: /
    schedule:
      interval: weekly
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
    groups:
      actions:
        update-types: ~ # nothing
YML
git -C "$T" add -A
expect_fail "null update-types"
case "$OUT" in *"group actions has an empty update-types"*) ;; *) fail "null update-types: message should say update-types is empty" ;; esac
# 19. A flow list on the line after the key is read like one on the key line, so
# a valid [minor, patch] there passes.
setup
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo
    directory: /
    schedule:
      interval: weekly
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
    groups:
      actions:
        update-types:
          [minor, patch]
YML
git -C "$T" add -A
expect_pass "next-line flow list"

# 20. The same list with major is reported as listing major, not as empty.
setup
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo
    directory: /
    schedule:
      interval: weekly
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
    groups:
      actions:
        update-types:
          [minor, major] # too wide
YML
git -C "$T" add -A
expect_fail "next-line flow list with major"
case "$OUT" in *"group actions lists major in update-types"*) ;; *) fail "next-line flow list with major: message should say it lists major" ;; esac
case "$OUT" in *"empty update-types"*) fail "next-line flow list with major: must not claim update-types is empty" ;; esac

# 21. A flow list opened on the line after the key and closed later is refused as
# written over several lines.
setup
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo
    directory: /
    schedule:
      interval: weekly
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
    groups:
      actions:
        update-types:
          [minor,
           patch]
YML
git -C "$T" add -A
expect_fail "next-line multi-line flow list"
case "$OUT" in *"group actions writes update-types over several lines"*) ;; *) fail "next-line multi-line flow list: message should say so" ;; esac
case "$OUT" in *"empty update-types"*) fail "next-line multi-line flow list: must not claim update-types is empty" ;; esac

# 22. An empty flow list on the next line still counts as empty.
setup
cat > "$T/.github/dependabot.yml" <<'YML'
version: 2
updates:
  - package-ecosystem: cargo
    directory: /
    schedule:
      interval: weekly
  - package-ecosystem: github-actions
    directory: /
    schedule:
      interval: weekly
    groups:
      actions:
        update-types:
          []
YML
git -C "$T" add -A
expect_fail "next-line empty flow list"
case "$OUT" in *"group actions has an empty update-types"*) ;; *) fail "next-line empty flow list: message should say update-types is empty" ;; esac
echo "dependabot-check tests: all passed"
