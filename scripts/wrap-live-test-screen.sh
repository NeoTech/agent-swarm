# The screen checks and the end of the sessions of scripts/wrap-live-test.sh (NeoTech/agent-swarm#583), from tmux(1) and the field rules of cli/src/wrap/screen.rs; sourced, not run.
#
# The key rule: the script sends Enter, a digit or "y" only to a session whose
# screen shows the idle input prompt and no numbered menu. Each other screen
# gets Escape, or no key. When the prompt does not come back, the script ends
# the program that it started (end_session).

# --- the screen ------------------------------------------------------------------

NBSP="$(printf '\302\240')"

# The rows of the screen. A no-break space (after the prompt) is a space.
# Inside one_screen, the rows of its one capture.
screen() {
  if [ "${SHOT_OF:-}" = "$1" ]; then
    printf '%s\n' "$SHOT"
    return 0
  fi
  tmux -L "$SOCKET" capture-pane -p -t "$1" 2>/dev/null | LC_ALL=C sed "s/$NBSP/ /g"
}

# one_screen <session> <check> <args>: run the check on one capture of the
# screen. A check of several parts then cannot see two different screens, for
# example no menu in one part and a field with /exit in the next (#584 review).
one_screen() {
  local s="$1" rc
  shift
  if [ "${SHOT_OF:-}" = "$s" ]; then
    "$@"
    return
  fi
  SHOT="$(screen "$s")"
  SHOT_OF="$s"
  "$@"
  rc=$?
  SHOT_OF=""
  SHOT=""
  return "$rc"
}

# field_text <session>: the rows of the input field: a prompt at the left edge
# below a frame line, down to the closing frame line. Fails when none shows.
# A line of the user in the transcript has the same prompt but no frame.
field_text() {
  screen "$1" | awk '
    function frame(s) { return index(s, "──────────") == 1 }
    { row[NR] = $0 }
    END {
      for (i = NR; i > 1; i--) {
        if (index(row[i], "❯") != 1 || !frame(row[i - 1])) continue
        for (end = i + 1; end <= NR; end++) if (frame(row[end])) break
        if (end > NR) continue
        for (j = i; j < end; j++) print row[j]
        exit 0
      }
      exit 1
    }'
}
field_shows() { field_text "$1" >/dev/null; }
is_busy() { screen "$1" | grep -qi 'esc to interrupt'; }
dialog_shows() { screen "$1" | grep -Eq 'Do you want to|Esc to cancel|Enter to confirm|enter to confirm'; }
# The selected option of a numbered menu, with or without its question.
menu_shows() { screen "$1" | grep -Eq '^[ │]*❯ *[0-9]+\.'; }
# A row that starts with a number: an option of a menu, or a list of the model.
numbered_row() { screen "$1" | grep -Eq '^[ │]*(❯ *)?[0-9]+\.'; }
# The checks of several parts read one capture (one_screen).
is_idle() {
  [ "${SHOT_OF:-}" = "$1" ] || { one_screen "$1" is_idle "$1"; return; }
  field_shows "$1" && ! is_busy "$1" && ! dialog_shows "$1" && ! menu_shows "$1"
}
# The check before Enter. It also refuses a numbered row with no selection.
may_enter() {
  [ "${SHOT_OF:-}" = "$1" ] || { one_screen "$1" may_enter "$1"; return; }
  is_idle "$1" && ! numbered_row "$1"
}

# --- the start -------------------------------------------------------------------

# ready <session>: the input prompt shows. The script presses no key here: it
# does not answer the folder trust question, and it never accepts the warning
# of the bypass mode and does not run in that mode.
ready() {
  local name="$1" end=$(($(date +%s) + 120)) why="showed no input field in 120 s (no login?)"
  while [ "$(date +%s)" -lt "$end" ]; do
    case "$(screen "$name")" in
      *"Yes, I accept"*)
        why="shows the warning of the bypass mode; this script never accepts it"
        break
        ;;
      *"trust the files"* | *"trust this folder"*)
        why="asks for trust in its work folder; this script does not answer. Trust a parent folder by hand and set TMPDIR to it (docs/wrap-test.md, Folder trust)"
        break
        ;;
    esac
    if is_idle "$name"; then
      sleep 3
      screen "$name" | grep -qi 'bypass permissions on' || return 0
      why="runs in the bypass mode; the script stops"
      break
    fi
    sleep 1
  done
  screen "$name" >"$WORK/$name-start.txt"
  echo "wrap-live-test: the $name session $why" >&2
  return 1
}

# --- a dialog that no case expects -------------------------------------------------

# A numbered menu, or a dialog text. A numbered row with no selection counts
# too, and so does a dialog text above a field: the field can be a stale one.
# A numbered list of the model, or a reply with such a text, then also fails
# the case, and the FAIL line names it (docs/wrap-test.md, Limits).
unexpected_dialog() {
  [ "$1" != ask ] || return 1
  [ "${SHOT_OF:-}" = "$1" ] || { one_screen "$1" unexpected_dialog "$1"; return; }
  menu_shows "$1" || numbered_row "$1" || dialog_shows "$1"
}

# may_start <session>: the idle prompt with no numbered row and no dialog text.
# The check at the start of a case and after a refusal, in each session: the
# ask session expects its dialog only during its case (#584 review).
may_start() {
  [ "${SHOT_OF:-}" = "$1" ] || { one_screen "$1" may_start "$1"; return; }
  may_enter "$1" && ! unexpected_dialog "$1"
}

# dialog_text <session>: the text of the dialog: from the frame line above it to
# its question, or to the next frame line when no question shows.
dialog_text() {
  screen "$1" | awk '
    index($0, "────────") { if (hit) exit; text = ""; next }
    { text = text " " $0 }
    /Do you want to|Esc to cancel|[Ee]nter to confirm/ { exit }
    /^[ │]*(❯ *)?[0-9]+\./ { hit = 1 }
    END { print text }' |
    tr -s ' ' | sed -e "s|$WORK|<scratch>|g" -e 's/^ //' | cut -c 1-300
}

# see_dialog <session>: an unexpected dialog shows. Its text, from the same
# capture, goes into SEEN and stays there for refuse_dialog (#607).
see_dialog() {
  [ "${SHOT_OF:-}" = "$1" ] || { one_screen "$1" see_dialog "$1"; return; }
  unexpected_dialog "$1" || return 1
  SEEN="$(dialog_text "$1")"
  SEEN="${SEEN:-(no text)}"
}

# refuse_dialog <session>: when an unexpected dialog shows, or settle saw one,
# name it in WHY and press Escape (no), so that the next case can run. A dialog
# that is gone from an idle session gets no key. When Escape cannot be sent or
# the prompt does not come back, the session ends. Fails when none showed.
refuse_dialog() {
  [ -n "$SEEN" ] || see_dialog "$1" || return 1
  WHY="an unexpected permission dialog showed in the $1 session: $SEEN${WHY:+ (also: $WHY)}"
  SEEN=""
  may_start "$1" && return 0
  if ! tmux -L "$SOCKET" send-keys -t "$1" Escape; then
    WHY="$WHY; the refusal could not be sent, the script stopped the session"
    end_session "$1"
  elif ! wait_for 15 may_start "$1"; then
    WHY="$WHY; the prompt did not come back after Escape, the script stopped the session"
    end_session "$1"
  fi
  return 0
}

# dialog_or_idle <session>: on one capture, 0 for an unexpected dialog (its text
# is in SEEN), 1 for an idle session, 2 for each other screen.
dialog_or_idle() {
  [ "${SHOT_OF:-}" = "$1" ] || { one_screen "$1" dialog_or_idle "$1"; return; }
  see_dialog "$1" && return 0
  is_idle "$1" && return 1
  return 2
}

# settle <session>: wait until the session is idle in two reads, or an
# unexpected dialog shows (SEEN). Fails when neither comes in 120 s.
settle() {
  local idle=0 end=$(($(date +%s) + 120))
  SEEN=""
  while [ "$(date +%s)" -lt "$end" ]; do
    dialog_or_idle "$1"
    case $? in
      0) return 0 ;;
      1) idle=$((idle + 1)) ;;
      *) idle=0 ;;
    esac
    [ "$idle" -ge 2 ] && return 0
    sleep 1
  done
  return 1
}

# --- the end of a session ----------------------------------------------------------

session_gone() { ! tmux -L "$SOCKET" has-session -t "$1" 2>/dev/null; }

# ended <session>: the script ended the program of this session.
ended() { case " $ENDED " in *" $1 "*) return 0 ;; esac; return 1; }

# tool_pid <session>: the process of the tool, a child of coor wrap.
tool_pid() {
  local wrap
  wrap="$(tmux -L "$SOCKET" display-message -p -t "$1" '#{pane_pid}')" || return 1
  pgrep -P "$wrap" | head -n 1
}

# end_session <session>: end the program with a signal and no key. coor wrap
# then writes its exit counts. The session itself is the second try.
end_session() {
  local pid
  ENDED="$ENDED $1"
  pid="$(tool_pid "$1")"
  [ -n "$pid" ] && kill "$pid" 2>/dev/null
  wait_for 10 session_gone "$1" || tmux -L "$SOCKET" kill-session -t "$1" 2>/dev/null
}

# exit_typed <session>: on one capture, the idle prompt with only /exit in it.
exit_typed() {
  [ "${SHOT_OF:-}" = "$1" ] || { one_screen "$1" exit_typed "$1"; return; }
  may_enter "$1" && [ "$(field_text "$1" | tr -d ' ')" = "❯/exit" ]
}

# exit_session <session>: Escape first, then /exit with Enter, only when the
# screen shows the idle prompt, and the Enter only when the field has /exit.
exit_session() {
  tmux -L "$SOCKET" send-keys -t "$1" Escape 2>/dev/null || return 1
  sleep 2
  wait_for 15 may_enter "$1" || return 1
  tmux -L "$SOCKET" send-keys -t "$1" C-u 2>/dev/null || return 1
  tmux -L "$SOCKET" send-keys -t "$1" -l /exit 2>/dev/null || return 1
  sleep 1
  exit_typed "$1" || return 1
  tmux -L "$SOCKET" send-keys -t "$1" Enter 2>/dev/null || return 1
  wait_for 15 session_gone "$1"
}

stop_sessions() {
  local s
  [ -n "$STOPPED_PID" ] && kill -CONT "$STOPPED_PID" 2>/dev/null
  STOPPED_PID=""
  for s in type hold ask; do
    session_gone "$s" && continue
    exit_session "$s" || end_session "$s"
  done
}

wrap_exit_report() {
  local s log line note
  for s in type hold ask; do
    log="$(log_of "$s")"
    [ -f "$log" ] || continue
    note=""
    ended "$s" && note=" (the script ended the program: no idle prompt, or no exit)"
    line="$(grep '^coor wrap: .*line(s) were not sent to the program:' "$log" | tail -n 1)"
    if ! session_gone "$s"; then echo "exit $s: did not exit cleanly$note"
    elif [ -n "$line" ]; then echo "exit $s: $(echo "$line" | sed "s|$WORK|<scratch>|g")$note"
    else echo "exit $s: 0 not typed, 0 typed with no Enter$note"; fi
  done
}
