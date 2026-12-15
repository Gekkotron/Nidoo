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
    /package-ecosystem:/ {
      eco = $0
      sub(/.*package-ecosystem:/, "", eco)
      sub(/#.*/, "", eco)
      gsub(/["\047[:space:]]/, "", eco)
    }
    /^[[:space:]]+directory:/ {
      dir = $2
      sub(/#.*/, "", dir)
      gsub(/["\047]/, "", dir)
      print eco, dir
    }
  ' "$config"
}

# Prints "<group> <problem>" for each group that could take a major bump, which
# should get its own pull request instead:
#   untyped  no update-types, so the group takes every bump, majors included;
#   empty    update-types has no values (a bare key, ~, null or []), which
#            Dependabot reads like no filter at all;
#   major    update-types lists major;
#   inline   the group is a flow mapping ({patterns: [...], update-types: [...]});
#   unclosed update-types opens a flow list ([) it closes on a later line.
# The parser is line-based and reads block-style groups only, with update-types as
# a flow list on one line ([minor, patch]), on the key line or the next, or as a
# block list (- minor). A flow-mapping group or a flow list spread over several
# lines is refused rather than parsed, like the directories: list above.
group_problems() {
  awk '
    function indent(line) { match(line, /^ */); return RLENGTH }
    function value_of(line, key) {
      sub(".*" key ":", "", line); sub(/#.*/, "", line); return line
    }
    function add_types(s,   v, k, i) {
      gsub(/[]["\047,]/, " ", s)
      k = split(s, v, /[[:space:]]+/)
      for (i = 1; i <= k; i++) {
        if (v[i] == "" || v[i] == "~" || v[i] == "null") continue
        values++
        if (v[i] == "major") major = 1
      }
    }
    function open_group(line) {
      group = $1; sub(/:.*/, "", group)
      typed = 0; major = 0; values = 0; unclosed = 0; in_types = 0
      sub(/^[^:]*:/, "", line); sub(/#.*/, "", line)
      inline = (line ~ /[^[:space:]]/)
    }
    function close_group() {
      if (group == "") return
      if (inline) print group, "inline"
      else if (!typed) print group, "untyped"
      else if (unclosed) print group, "unclosed"
      else if (!values) print group, "empty"
      else if (major) print group, "major"
      group = ""; in_types = 0
    }
    /^[[:space:]]*(#|$)/ { next }
    {
      n = indent($0)
      if (in_types && n >= types_indent && $1 ~ /^-/) {
        item = $0; sub(/^[[:space:]]*-/, "", item); sub(/#.*/, "", item)
        add_types(item)
        next
      }
      # A flow list may also start on the line after the key.
      if (in_types && n > types_indent && $1 ~ /^\[/) {
        in_types = 0
        rest = $0; sub(/#.*/, "", rest)
        if (rest !~ /\]/) unclosed = 1
        else add_types(rest)
        next
      }
      in_types = 0
      if (in_groups && n <= groups_indent) { close_group(); in_groups = 0 }
      if (in_groups && n == group_indent) { close_group(); open_group($0); next }
      if (in_groups && group == "" && n > groups_indent) {
        group_indent = n
        open_group($0)
        next
      }
      if (in_groups && group != "" && $1 == "update-types:") {
        typed = 1
        rest = value_of($0, "update-types")
        if (rest ~ /\[/ && rest !~ /\]/) unclosed = 1
        else if (rest ~ /[^[:space:]]/) add_types(rest)
        else { in_types = 1; types_indent = n }
      }
      if ($1 == "groups:") { in_groups = 1; groups_indent = n; group_indent = -1 }
    }
    END { close_group() }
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

while read -r group problem; do
  [ -n "$group" ] || continue
  case "$problem" in
    untyped) echo "$config: group $group has no update-types, so major bumps would be grouped too" ;;
    major) echo "$config: group $group lists major in update-types, so major bumps would be grouped too" ;;
    empty) echo "$config: group $group has an empty update-types, which Dependabot reads as every bump, major included" ;;
    unclosed) echo "$config: group $group writes update-types over several lines, write it on one line ([minor, patch]) or as a block list so it can be checked" ;;
    inline) echo "$config: group $group is written inline, write it in block style so its update-types can be checked" ;;
  esac
  status=1
done <<< "$(group_problems)"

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
