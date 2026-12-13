#!/usr/bin/env bash
# Live test protocol of coor wrap on a release build (NeoTech/agent-swarm#482), from tmux(1), script(1) and the mock broker of cli/tests/common; docs/wrap-test.md.
#
# Usage: scripts/wrap-live-test.sh [--coor <path>] [--claude <path>] [--model <name>]
#                                  [--case <name>]... [--keep] [--list] [--help]
#
#   --coor <path>    the coor binary to test (default: build target/release/coor
#                    with `cargo build --release --locked -p coor`)
#   --claude <path>  the Claude Code program (default: claude)
#   --model <name>   the model of each session (default: haiku)
#   --case <name>    run only this case (more than one --case is permitted)
#   --keep           keep the scratch folder (logs, screens, settings folders)
#   --list           print the case names and exit
#
# Needs: bash, tmux, script(1), cargo, and a Claude Code login. It uses tokens.
# It starts its own tmux server (-L coor-wrap-live-<pid>), never the default server,
# and it signals only the processes that it started.
#
# Exit status: 0 each case passed, 1 a case failed, 2 the run could not start.

set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SOCKET="coor-wrap-live-$$"
COOR=""
CLAUDE="claude"
MODEL="haiku"
KEEP=0
ONLY=""
BOSS="gh-1.boss"
STRANGER="gh-1.stranger"
COLS=160
ROWS=45

# The cases in the order of the run. Each name is a function case_<name>
# (with - as _) in scripts/wrap-live-test-cases.sh, and a row of docs/wrap-test.md.
# The sessions: type (direct_from, the default when_busy), hold
# (when_busy = "hold") and ask (manual permission prompt for Bash).
CASES="type:idle-nudge type:idle-direct type:direct-in-turn type:direct-rows
type:direct-1240 type:two-direct-2s type:user-text-held type:stop-9s
type:stop-70s-second-line type:nudge-in-turn type:direct-old type:not-direct-sender
type:broadcast-no-nudge type:monitor-end ask:permission-dialog hold:when-busy-hold"

usage() {
  sed -n '3,20p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
}

die() {
  echo "wrap-live-test: $*" >&2
  exit 2
}

while [ $# -gt 0 ]; do
  case "$1" in
    --coor) [ $# -ge 2 ] || die "--coor needs a path"; COOR="$2"; shift 2 ;;
    --claude) [ $# -ge 2 ] || die "--claude needs a path"; CLAUDE="$2"; shift 2 ;;
    --model) [ $# -ge 2 ] || die "--model needs a name"; MODEL="$2"; shift 2 ;;
    --case)
      [ $# -ge 2 ] || die "--case needs a name"
      case " $(echo $CASES | tr ' ' '\n' | sed 's/^[a-z]*://' | tr '\n' ' ') " in
        *" $2 "*) ONLY="$ONLY $2" ;;
        *) die "unknown case: $2 (see --list)" ;;
      esac
      shift 2
      ;;
    --keep) KEEP=1; shift ;;
    --list) echo $CASES | tr ' ' '\n' | sed 's/^[a-z]*://'; exit 0 ;;
    -h | --help) usage; exit 0 ;;
    *) die "unknown option: $1 (see --help)" ;;
  esac
done

for tool in tmux script cargo "$CLAUDE"; do
  command -v "$tool" >/dev/null 2>&1 || die "$tool is not installed or not in PATH"
done

WORK="$(mktemp -d "${TMPDIR:-/tmp}/coor-wrap-live.XXXXXX")" || die "no scratch folder"
WORK="$(cd "$WORK" && pwd -P)"
BROKER_DIR="$WORK/broker"
# Claude Code names the transcript folder after the work folder: each
# character that is not a letter or a digit becomes -. A name of letters and
# digits only stays the same, so the run finds its own transcripts.
RUN_ID="wl$(date +%s)$$"
CLAUDE_DIR="${CLAUDE_CONFIG_DIR:-$HOME/.claude}"
BROKER_PID=""
STOPPED_PID=""
SEQ=0
RESULTS=""
PASSED=0
FAILED=0
LAST_NUDGE=0
MARK=0
WHY=""

cleanup() {
  [ -n "$STOPPED_PID" ] && kill -CONT "$STOPPED_PID" 2>/dev/null
  tmux -L "$SOCKET" kill-server >/dev/null 2>&1
  exec 3>&-
  if [ -n "$BROKER_PID" ]; then
    printf 'stop\n' >"$BROKER_DIR/control/99999.cmd" 2>/dev/null
    sleep 1
    kill "$BROKER_PID" 2>/dev/null
    wait "$BROKER_PID" 2>/dev/null
  fi
  if [ "$KEEP" = 1 ]; then
    echo "wrap-live-test: the scratch folder stays: $WORK" >&2
  else
    rm -rf "$WORK"
  fi
}
trap cleanup EXIT
trap 'exit 2' INT TERM HUP

# --- the mock broker ---------------------------------------------------------

agent_of() { echo "gh-1.wrap-$1"; }
home_of() { echo "$BROKER_DIR/homes/$(agent_of "$1")"; }
log_of() { echo "$(home_of "$1")/wrap/monitor.log"; }

start_broker() {
  mkdir -p "$BROKER_DIR" || return 1
  echo "wrap-live-test: build the mock broker (cargo test --no-run)" >&2
  (cd "$ROOT" && cargo test --release --locked -p coor --test wrap_live_broker --no-run) \
    >"$WORK/broker-build.out" 2>&1 || { cat "$WORK/broker-build.out" >&2; return 1; }
  (cd "$ROOT" && COOR_WRAP_LIVE_DIR="$BROKER_DIR" \
    COOR_WRAP_LIVE_AGENTS="$(agent_of type),$(agent_of hold),$(agent_of ask)" \
    exec cargo test --release --locked -p coor --test wrap_live_broker -- \
    --ignored --exact wrap_live_broker) >"$WORK/broker.out" 2>&1 &
  BROKER_PID=$!
  wait_for 120 test -f "$BROKER_DIR/ready" || { cat "$WORK/broker.out" >&2; return 1; }
}

# broker_cmd <fields...>: one command file for the broker (fields joined with
# a tab). Waits for the answer; a refused command fails.
broker_cmd() {
  local file answer
  SEQ=$((SEQ + 1))
  file="$(printf '%s/control/%05d' "$BROKER_DIR" "$SEQ")"
  (IFS="$(printf '\t')"; printf '%s\n' "$*") >"$file.new" && mv "$file.new" "$file.cmd" || return 1
  wait_for 15 test -f "$file.done" || { WHY="the broker did not answer a command"; return 1; }
  answer="$(cat "$file.done")"
  case "$answer" in
    error*) WHY="the broker refused a command: $answer"; return 1 ;;
  esac
}

# push <from> <to> <body> [age in seconds]
push() { broker_cmd push "$1" "$2" "${4:-0}" "$3"; }

# --- the sessions --------------------------------------------------------------

wait_for() {
  local end=$(($(date +%s) + $1))
  shift
  until "$@"; do
    [ "$(date +%s)" -ge "$end" ] && return 1
    sleep 1
  done
}

screen() { tmux -L "$SOCKET" capture-pane -p -t "$1" 2>/dev/null; }
field_shows() { screen "$1" | grep -q '^❯'; }
is_busy() { screen "$1" | grep -qi 'esc to interrupt'; }
dialog_shows() { screen "$1" | grep -Eq 'Do you want to|Esc to cancel|Enter to confirm|enter to confirm'; }
is_idle() { field_shows "$1" && ! is_busy "$1" && ! dialog_shows "$1"; }

# attach_client <session>: a tmux client on a pseudo-terminal of script(1),
# as a person who looks at the session. Its input is the FIFO on fd 3, which
# stays open and quiet until the end of the run.
attach_client() {
  if script --version 2>/dev/null | grep -q util-linux; then
    TERM=xterm-256color script -qfec "tmux -L $SOCKET attach -t $1" /dev/null \
      <"$WORK/client-in" >/dev/null 2>&1 &
  else
    TERM=xterm-256color script -q /dev/null tmux -L "$SOCKET" attach -t "$1" \
      <"$WORK/client-in" >/dev/null 2>&1 &
  fi
}

clean_env_args() {
  local v val
  CLEAN_ENV=(env -i "TERM=xterm-256color" "COOR_WRAP_TRACE=1")
  for v in PATH HOME USER LOGNAME SHELL LANG LC_ALL LC_CTYPE TMPDIR XDG_CONFIG_HOME XDG_DATA_HOME XDG_STATE_HOME XDG_CACHE_HOME XDG_RUNTIME_DIR DBUS_SESSION_BUS_ADDRESS CLAUDE_CONFIG_DIR ANTHROPIC_API_KEY ANTHROPIC_BASE_URL ANTHROPIC_AUTH_TOKEN HTTP_PROXY HTTPS_PROXY NO_PROXY http_proxy https_proxy no_proxy SSL_CERT_FILE SSL_CERT_DIR NODE_EXTRA_CA_CERTS; do
    val="${!v-}"
    [ -n "$val" ] && CLEAN_ENV+=("$v=$val")
  done
}

# start_session <session> <tool arguments...>
start_session() {
  local name="$1" work="$WORK/$RUN_ID$1"
  shift
  mkdir -p "$work" || return 1
  clean_env_args
  tmux -L "$SOCKET" -f "$WORK/tmux.conf" new-session -d -s "$name" -x "$COLS" -y "$ROWS" -c "$work" \
    "${CLEAN_ENV[@]}" \
    "$COOR" wrap --home "$(home_of "$name")" -- "$CLAUDE" --model "$MODEL" "$@" || return 1
  attach_client "$name"
}

# ready <session>: the input field shows. The script answers the folder trust
# question of a new folder with its default (yes) as the person would. It does
# not accept the warning of --dangerously-skip-permissions: that is a choice of
# the person, made once by hand.
ready() {
  local name="$1" end=$(($(date +%s) + 120)) text
  while [ "$(date +%s)" -lt "$end" ]; do
    text="$(screen "$name")"
    case "$text" in
      *"Yes, I accept"*)
        screen "$name" >"$WORK/$name-start.txt"
        echo "wrap-live-test: accept the --dangerously-skip-permissions warning once by hand, then run again" >&2
        return 1
        ;;
      *"trust the files"* | *"trust this folder"*)
        # Claude Code 2.1.346 marks "No, exit" first: move to the yes item.
        if printf '%s\n' "$text" | grep -Eq '❯ *([0-9]\. *)?Yes'; then
          tmux -L "$SOCKET" send-keys -t "$name" Enter
        else
          tmux -L "$SOCKET" send-keys -t "$name" Down
        fi
        ;;
    esac
    if field_shows "$name" && ! dialog_shows "$name"; then
      sleep 3
      return 0
    fi
    sleep 1
  done
  screen "$name" >"$WORK/$name-start.txt"
  echo "wrap-live-test: the $name session showed no input field in 120 s (no login?)" >&2
  return 1
}

# tool_pid <session>: the process of the tool, a child of coor wrap.
tool_pid() {
  local wrap
  wrap="$(tmux -L "$SOCKET" display-message -p -t "$1" '#{pane_pid}')" || return 1
  pgrep -P "$wrap" | head -n 1
}

# --- evidence ------------------------------------------------------------------

log_size() {
  local f
  f="$(log_of "$1")"
  if [ -f "$f" ]; then wc -c <"$f" | tr -d ' '; else echo 0; fi
}
mark() { MARK="$(log_size "$1")"; }
# The log lines since the mark.
window() { tail -c "+$((MARK + 1))" "$(log_of "$1")" 2>/dev/null; }
log_has() { window "$1" | grep -qF -- "$2"; }
typed_has() { window "$1" | grep -F 'coor wrap: typed: ' | grep -qF -- "$2"; }
typed_nudge() { typed_has "$1" '[coor nudge]'; }
no_enter() { window "$1" | grep -q '^coor wrap: no Enter'; }
# The number of the first window line that has the text.
line_of() { window "$1" | grep -nF -- "$2" | head -n 1 | cut -d: -f1; }

transcripts() { cat "$CLAUDE_DIR"/projects/*"$RUN_ID$1"/*.jsonl 2>/dev/null; }
# A line of the user, or a line that Claude Code queued during a turn.
transcript_has() { transcripts "$1" | grep -F -- "$2" | grep -Eq '"type":"(user|queue-operation)"'; }
queued_has() { transcripts "$1" | grep -F -- "$2" | grep -q '"type":"queue-operation"'; }
transcript_count() { transcripts "$1" | grep -F -- "$2" | grep -Ec '"type":"(user|queue-operation)"'; }

# The first line of the wrap log that tells the failure.
first_line() {
  local line
  line="$(window "$1" | grep -E '^coor wrap: (no Enter|no late Enter|the monitor ended|the Enter of the typed line stays owed|.*fail)' | head -n 1)"
  [ -n "$line" ] || line="$(window "$1" | grep '^coor wrap:' | grep -v -e '^coor wrap: input:' -e '^coor wrap: trace' | tail -n 1)"
  [ -n "$line" ] || line="(no coor wrap line in the log)"
  echo "$line" | sed "s|$WORK|<scratch>|g" | cut -c 1-200
}

tok() { echo "$RUN_ID$1$RANDOM"; }

# --- run -----------------------------------------------------------------------

record() {
  RESULTS="$RESULTS$1
"
}

run_case() {
  local session="$1" name="$2" fn
  fn="case_$(echo "$name" | tr - _)"
  if [ -n "$ONLY" ]; then
    case " $ONLY " in *" $name "*) ;; *) return 0 ;; esac
  fi
  echo "wrap-live-test: $session: $name" >&2
  # A case starts only on an idle session: no idle field in 180 s is a FAIL
  # of this case, and the case does not run (#489 review).
  if ! wait_for 180 is_idle "$session"; then
    FAILED=$((FAILED + 1))
    record "FAIL $name: the $session session was not idle in 180 s | log: $(first_line "$session")"
    return 0
  fi
  mark "$session"
  WHY=""
  if "$fn" "$session"; then
    PASSED=$((PASSED + 1))
    record "PASS $name"
  else
    FAILED=$((FAILED + 1))
    record "FAIL $name: ${WHY:-failed} | log: $(first_line "$session")"
  fi
  if [ -n "$STOPPED_PID" ]; then
    kill -CONT "$STOPPED_PID" 2>/dev/null
    STOPPED_PID=""
  fi
}

# shellcheck source=scripts/wrap-live-test-cases.sh
. "$ROOT/scripts/wrap-live-test-cases.sh"

if [ -z "$COOR" ]; then
  echo "wrap-live-test: build target/release/coor" >&2
  (cd "$ROOT" && cargo build --release --locked -p coor) >&2 || die "the release build failed"
  COOR="$ROOT/target/release/coor"
fi
[ -x "$COOR" ] || die "no coor binary at $COOR"
COOR="$(cd "$(dirname "$COOR")" && pwd -P)/$(basename "$COOR")"

start_broker || die "the mock broker did not start"
for session in type hold ask; do
  {
    printf '\n[wrap]\ndirect_from = ["%s"]\n' "$BOSS"
    [ "$session" = hold ] && printf 'when_busy = "hold"\n'
  } >>"$(home_of "$session")/config.toml"
done
printf 'set -g window-size manual\nset -g default-size %sx%s\nset -g exit-empty off\n' \
  "$COLS" "$ROWS" >"$WORK/tmux.conf"
mkfifo "$WORK/client-in" || die "no FIFO for the clients"
exec 3<>"$WORK/client-in"

# Each session starts only when one of its cases runs.
needed() {
  local c
  for c in $CASES; do
    [ "${c%%:*}" = "$1" ] || continue
    [ -z "$ONLY" ] && return 0
    case " $ONLY " in *" ${c#*:} "*) return 0 ;; esac
  done
  return 1
}
for session in type hold ask; do
  needed "$session" || continue
  if [ "$session" = ask ]; then
    printf '{"permissions":{"defaultMode":"manual","ask":["Bash","Bash(*)"]}}\n' >"$WORK/ask-settings.json"
    start_session ask --permission-mode manual --settings "$WORK/ask-settings.json" || die "the ask session did not start"
  else
    start_session "$session" --dangerously-skip-permissions || die "the $session session did not start"
  fi
done
for session in type hold ask; do
  needed "$session" || continue
  ready "$session" || die "the $session session is not ready"
done

stop_sessions() {
  local s end
  [ -n "$STOPPED_PID" ] && kill -CONT "$STOPPED_PID" 2>/dev/null
  STOPPED_PID=""
  for s in type hold ask; do
    tmux -L "$SOCKET" has-session -t "$s" 2>/dev/null || continue
    is_idle "$s" || { tmux -L "$SOCKET" send-keys -t "$s" Escape 2>/dev/null; wait_for 10 is_idle "$s" >/dev/null 2>&1; }
    tmux -L "$SOCKET" send-keys -t "$s" C-u 2>/dev/null
    tmux -L "$SOCKET" send-keys -t "$s" -l /exit 2>/dev/null
    sleep 1
    tmux -L "$SOCKET" send-keys -t "$s" Enter 2>/dev/null
  done
  for s in type hold ask; do
    end=$(($(date +%s) + 15))
    while tmux -L "$SOCKET" has-session -t "$s" 2>/dev/null; do
      [ "$(date +%s)" -lt "$end" ] || { tmux -L "$SOCKET" send-keys -t "$s" C-d 2>/dev/null; sleep 2; break; }
      sleep 1
    done
  done
}

wrap_exit_report() {
  local s log line
  for s in type hold ask; do
    log="$(log_of "$s")"
    [ -f "$log" ] || continue
    line="$(grep '^coor wrap: .*line(s) were not sent to the program:' "$log" | tail -n 1)"
    if tmux -L "$SOCKET" has-session -t "$s" 2>/dev/null; then echo "exit $s: did not exit cleanly"
    elif [ -n "$line" ]; then echo "exit $s: $(echo "$line" | sed "s|$WORK|<scratch>|g")"
    else echo "exit $s: 0 not typed, 0 typed with no Enter"; fi
  done
}

for c in $CASES; do
  run_case "${c%%:*}" "${c#*:}"
done

stop_sessions

echo
echo "== coor wrap live test =="
echo "coor: $("$COOR" --version 2>/dev/null | head -n 1)"
echo "tool: $("$CLAUDE" --version 2>/dev/null | head -n 1) (model $MODEL)"
printf '%s' "$RESULTS"
wrap_exit_report
echo "== $PASSED PASS, $FAILED FAIL =="
[ "$FAILED" -eq 0 ] && [ "$PASSED" -gt 0 ]
