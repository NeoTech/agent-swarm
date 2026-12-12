#!/usr/bin/env bash
# File-length gate of NeoTech/agent-swarm#423: the AGENTS.md 400-line rule and an optional growth limit for each PR, from git(1) and wc(1).
#
# Usage: scripts/file-length.sh   (in the root of a git work tree; scripts/lint.sh calls it)
#
# Settings (environment):
#   LINT_MAX_LINES   a source file with more lines fails (default 400; 0 turns the check off)
#   LINT_MAX_GROWTH  a source file that grew by more lines than this against
#                    LINT_BASE fails (default 0: the check is off). A new file
#                    grows from 0 lines.
#   LINT_BASE        the git revision to compare with (default: the merge base
#                    of HEAD and origin/main)
#
# Exit status: 0 no file fails, 1 a file fails, 2 a bad setting or no base.

set -u

MAX_LINES="${LINT_MAX_LINES:-400}"
MAX_GROWTH="${LINT_MAX_GROWTH:-0}"
BASE="${LINT_BASE:-}"

is_count() {
  case "$1" in
    '' | *[!0-9]*) return 1 ;;
  esac
  # At most 9 digits: bash arithmetic stays far from overflow.
  [ "${#1}" -le 9 ]
}

for setting in "LINT_MAX_LINES=$MAX_LINES" "LINT_MAX_GROWTH=$MAX_GROWTH"; do
  if ! is_count "${setting#*=}"; then
    echo "file length: ${setting%%=*} must be a whole number from 0 to 999999999, not '${setting#*=}'" >&2
    exit 2
  fi
done
MAX_LINES=$((10#$MAX_LINES))
MAX_GROWTH=$((10#$MAX_GROWTH))

# Paths are relative to the root of the work tree, as in "$BASE:<path>".
if ! top="$(git rev-parse --show-toplevel 2>/dev/null)" || ! cd "$top"; then
  echo "file length: not in a git work tree" >&2
  exit 2
fi

source_files() {
  # Tracked and new source files, not ignored ones.
  git ls-files --cached --others --exclude-standard -- \
    '*.rs' '*.ts' '*.mjs' '*.js' '*.sh' | sort -u | while IFS= read -r f; do
    [ -f "$f" ] && echo "$f"
  done
}

line_count() {
  wc -l <"$1" | tr -d ' '
}

base_path() {
  # The path of a file at BASE: the old path of a tracked rename (git mv), else the same path.
  local f="$1" status old new
  while IFS='	' read -r status old new; do
    if [ -n "$new" ] && [ "$new" = "$f" ]; then
      echo "$old"
      return
    fi
  done <<EOF
$renames
EOF
  echo "$f"
}

base_line_count() {
  # The line count of a file at BASE; 0 when the file is not in BASE.
  local f
  f="$(base_path "$1")"
  if git cat-file -e "$BASE:$f" 2>/dev/null; then
    git show "$BASE:$f" | wc -l | tr -d ' '
  else
    echo 0
  fi
}

resolve_base() {
  if [ -n "$BASE" ]; then
    if ! git rev-parse --verify --quiet "$BASE^{commit}" >/dev/null; then
      echo "file length: LINT_BASE '$BASE' is not a commit of this repository" >&2
      return 1
    fi
    return 0
  fi
  if ! BASE="$(git merge-base HEAD origin/main 2>/dev/null)"; then
    echo "file length: LINT_MAX_GROWTH needs a base: fetch origin/main or set LINT_BASE" >&2
    return 1
  fi
}

renames=""
if [ "$MAX_GROWTH" -gt 0 ]; then
  resolve_base || exit 2
  # Tracked renames since BASE ("R<score><TAB>old<TAB>new"): a moved file keeps its line count.
  renames="$(git diff -M --name-status --diff-filter=R "$BASE" --)"
fi

files="$(source_files)"
bad=0
while IFS= read -r f; do
  [ -n "$f" ] || continue
  n="$(line_count "$f")"
  if [ "$MAX_LINES" -gt 0 ] && [ "$n" -gt "$MAX_LINES" ]; then
    echo "$f: $n lines (the limit is $MAX_LINES, LINT_MAX_LINES; split it along the domain seam)"
    bad=1
  fi
  if [ "$MAX_GROWTH" -gt 0 ]; then
    before="$(base_line_count "$f")"
    grown=$((n - before))
    if [ "$grown" -gt "$MAX_GROWTH" ]; then
      echo "$f: grew by $grown lines, from $before to $n (the limit is $MAX_GROWTH for each change, LINT_MAX_GROWTH; base $BASE)"
      bad=1
    fi
  fi
done <<EOF
$files
EOF

exit "$bad"
