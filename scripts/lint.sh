#!/usr/bin/env bash
# Lint gate of NeoTech/agent-swarm#32: format, Clippy, ESLint, dependency audits, cargo-deny, markdownlint and the AGENTS.md repo rules (400-line files, provenance comments).
#
# Usage: scripts/lint.sh   (from any directory; needs `npm ci` in worker/ first)
# Exit status: 0 when no check fails, 1 when one or more checks fail.

set -u

# 1: a format check that finds an unformatted file fails the gate. The
# one-time reformat (branch issue/32-cargo-fmt) set this from 0 to 1.
FORMAT_STRICT=1

# No source file grows past about 400 lines (AGENTS.md, "Layout"). The limit
# and an optional growth limit for each PR are settings of
# scripts/file-length.sh: LINT_MAX_LINES (default 400), LINT_MAX_GROWTH
# (default 0, off) and LINT_BASE (#423).
# The provenance comment must be in the first lines of each source file.
PROVENANCE_LINES=3

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 1

failed=()
warned=()

run() {
  # run <name> <command...>: a failure fails the gate.
  local name="$1"
  shift
  echo "==> $name"
  if "$@"; then
    echo "ok: $name"
  else
    echo "FAIL: $name"
    failed+=("$name")
    return 1
  fi
}

run_format() {
  # run_format <name> <command...>: a failure is a warning until FORMAT_STRICT=1.
  local name="$1"
  shift
  if [ "$FORMAT_STRICT" = "1" ]; then
    run "$name" "$@"
    return
  fi
  echo "==> $name (warning only)"
  if "$@" >/dev/null 2>&1; then
    echo "ok: $name"
  else
    echo "WARN: $name: files are not formatted (run the formatter; see scripts/lint.sh)"
    warned+=("$name")
  fi
}

source_files() {
  # Tracked and new source files, not ignored ones.
  git ls-files --cached --others --exclude-standard -- \
    '*.rs' '*.ts' '*.mjs' '*.js' '*.sh' | sort -u | while read -r f; do
    [ -f "$f" ] && echo "$f"
  done
}

has_provenance() {
  # The first non-empty line after a shebang must be a comment.
  # The lines go into a variable: a process substitution for each file leaks
  # descriptors in bash 3.2 and fails after about 250 files (#177).
  local f="$1" line head_lines
  head_lines="$(head -n "$((PROVENANCE_LINES + 1))" "$f")"
  while IFS= read -r line; do
    case "$line" in
      '#!'*) continue ;;
      '') continue ;;
      '//'* | '#'* | '/*'* | '/**'*) return 0 ;;
      *) return 1 ;;
    esac
  done <<EOF
$head_lines
EOF
  return 1
}

check_provenance() {
  local bad=0 f
  while read -r f; do
    if ! has_provenance "$f"; then
      echo "$f: no provenance comment in the first $PROVENANCE_LINES lines (what it implements, from which public source)"
      bad=1
    fi
  done < <(source_files)
  return "$bad"
}

need_worker_modules() {
  if [ ! -d worker/node_modules ]; then
    echo "worker/node_modules is missing: run 'npm ci' in worker/ first"
    return 1
  fi
}

in_worker() {
  # in_worker <tool> <args...>: run a pinned tool of worker/node_modules in worker/.
  local tool="$1"
  shift
  (cd worker && "node_modules/.bin/$tool" "$@")
}

cargo_deny() {
  if ! command -v cargo-deny >/dev/null 2>&1; then
    echo "cargo-deny is not installed: run 'cargo install --locked cargo-deny'"
    return 1
  fi
  cargo deny check
}

cargo_audit() {
  if ! command -v cargo-audit >/dev/null 2>&1; then
    echo "cargo-audit is not installed: run 'cargo install --locked cargo-audit'"
    return 1
  fi
  cargo audit
}

run_format "cargo fmt --check" cargo fmt --all -- --check
run "cargo clippy" cargo clippy -p coor --all-targets -- -D warnings
run "cargo deny" cargo_deny
run "cargo audit" cargo_audit
run "npm audit" bash -c 'cd worker && npm audit'

if run "worker modules" need_worker_modules; then
  run_format "prettier --check" in_worker prettier --check src
  run "eslint" in_worker eslint .
  run "markdownlint" worker/node_modules/.bin/markdownlint-cli2 "README.md" "SECURITY.md" "docs/**/*.md"
fi

run "CLI for release installer tests" cargo build -p coor --locked
run "repository and installer checks" node --test scripts/repository-protection.test.mjs scripts/install.test.mjs scripts/release.test.mjs scripts/release-workflow.test.mjs scripts/file-length.test.mjs scripts/readme-commands.test.mjs scripts/wrap-live-test.test.mjs scripts/wrap-live-test-screen.test.mjs scripts/wrap-live-test-rare.test.mjs scripts/wrap-docs-tmux.test.mjs
run "file length" bash scripts/file-length.sh
run "provenance comment" check_provenance

echo
if [ "${#warned[@]}" -gt 0 ]; then
  (IFS=','; echo "warnings: ${warned[*]}")
fi
if [ "${#failed[@]}" -gt 0 ]; then
  (IFS=','; echo "lint FAILED: ${failed[*]}")
  exit 1
fi
echo "lint passed"
