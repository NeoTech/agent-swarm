# The cases of scripts/wrap-live-test.sh (NeoTech/agent-swarm#482), the live test protocol of docs/wrap-test.md; sourced, not run.
#
# Each case gets its session name as $1 and returns 0 for PASS. On a FAIL it
# sets WHY. The evidence is the wrap log (window, typed_has, no_enter) first
# and the transcript of the tool (transcript_has) second. The reply of the
# model is not checked.

# --- permissions (#583) ---------------------------------------------------------

# permission_settings <session>: the settings file of Claude Code. The ask
# session asks for each Bash command. The other sessions allow only what the
# cases make the model do: the command of TURN, and a read of the wrap log
# that the nudge line names. A Read rule with // is an absolute path.
permission_settings() {
  if [ "$1" = ask ]; then
    printf '{"permissions":{"defaultMode":"manual","ask":["Bash","Bash(*)"]}}\n'
  else
    printf '{"permissions":{"defaultMode":"manual","allow":["Bash(sleep 6)","Read(/%s)"]}}\n' "$(log_of "$1")"
  fi
}

# permission_args <session>: the arguments of Claude Code, in PERMISSION_ARGS.
# The type and hold sessions do not load the user settings, so an allow rule
# of the user does not make the list wider.
permission_args() {
  PERMISSION_ARGS=(--permission-mode manual --settings "$WORK/$1-settings.json")
  [ "$1" = ask ] || PERMISSION_ARGS+=(--setting-sources project)
}

# A question with a numbered menu in a session that expects none.
unexpected_dialog() {
  [ "$1" != ask ] && dialog_shows "$1" && screen "$1" | grep -Eq '^[ │]*❯ *[0-9]+\. '
}

# dialog_text <session>: the text of the dialog, from its top rule to its question.
dialog_text() {
  screen "$1" | awk '
    index($0, "────────") { text = ""; next }
    { text = text " " $0 }
    /Do you want to|Esc to cancel|[Ee]nter to confirm/ { print text; exit }' |
    tr -s ' ' | sed -e "s|$WORK|<scratch>|g" -e 's/^ //' | cut -c 1-300
}

# refuse_dialog <session>: when an unexpected dialog shows, name it in WHY and
# press Escape (no), so that the next case can run. Fails when none shows.
refuse_dialog() {
  unexpected_dialog "$1" || return 1
  WHY="an unexpected permission dialog showed in the $1 session: $(dialog_text "$1")${WHY:+ (also: $WHY)}"
  tmux -L "$SOCKET" send-keys -t "$1" Escape
}

# settle <session>: wait until the session is idle in two reads, or a dialog
# shows, or 120 s are over (then the idle check of the next case fails).
settle() {
  local idle=0 end=$(($(date +%s) + 120))
  while [ "$idle" -lt 2 ] && [ "$(date +%s)" -lt "$end" ]; do
    unexpected_dialog "$1" && return 0
    if is_idle "$1"; then idle=$((idle + 1)); else idle=0; fi
    sleep 1
  done
}

# --- the parts of the cases ------------------------------------------------------

# A turn of several short commands: about 25 s of work with output.
TURN="Use the Bash tool four times, one call for each command: sleep 6, sleep 6, sleep 6, sleep 6. Then reply with the word DONE."
OK="Reply with the word OK."

transcripts() { cat "$CLAUDE_DIR"/projects/*"$RUN_ID$1"/*.jsonl 2>/dev/null; }
# A line of the user, or a line that Claude Code queued during a turn.
transcript_has() { transcripts "$1" | grep -F -- "$2" | grep -Eq '"type":"(user|queue-operation)"'; }
queued_has() { transcripts "$1" | grep -F -- "$2" | grep -q '"type":"queue-operation"'; }
transcript_count() { transcripts "$1" | grep -F -- "$2" | grep -Ec '"type":"(user|queue-operation)"'; }

# The direct message is typed, gets its Enter, and is in the transcript.
delivered() {
  local session="$1" t="$2" wait="${3:-30}"
  wait_for "$wait" typed_has "$session" "$t" || { WHY="no typed line for the direct message"; return 1; }
  sleep 6
  if no_enter "$session"; then
    WHY="a typed line got no Enter"
    return 1
  fi
  wait_for 60 transcript_has "$session" "$t" || { WHY="the transcript has no user or queue-operation line with the token"; return 1; }
}

# A nudge is typed and is in the transcript.
nudged() {
  local session="$1" before="$2"
  wait_for 90 typed_nudge "$session" || { WHY="no typed nudge"; return 1; }
  LAST_NUDGE="$(date +%s)"
  wait_for 60 nudge_count_above "$session" "$before" || { WHY="the transcript has no new nudge line"; return 1; }
}
nudge_count_above() { [ "$(transcript_count "$1" '[coor nudge]')" -gt "$2" ]; }

# A long turn starts: its direct message is typed and the tool is busy.
start_turn() {
  local session="$1" t
  t="$(tok turn)"
  push "$BOSS" "$(agent_of "$session")" "DIRECT $TURN ref $t" || return 1
  wait_for 30 typed_has "$session" "$t" || { WHY="the line that starts the turn was not typed"; return 1; }
  wait_for 60 is_busy "$session" || { WHY="the turn did not start"; return 1; }
  sleep 4
}

# tool_pid <session>: the process of the tool, a child of coor wrap.
tool_pid() {
  local wrap
  wrap="$(tmux -L "$SOCKET" display-message -p -t "$1" '#{pane_pid}')" || return 1
  pgrep -P "$wrap" | head -n 1
}

# The tool gets SIGSTOP (a stall of the host). The script started the tool.
stop_tool() {
  STOPPED_PID="$(tool_pid "$1")"
  [ -n "$STOPPED_PID" ] || { WHY="no tool process under coor wrap"; return 1; }
  kill -STOP "$STOPPED_PID"
}
cont_tool() {
  kill -CONT "$STOPPED_PID"
  STOPPED_PID=""
}

# sleep_until <epoch seconds>
sleep_until() {
  local left=$(($1 - $(date +%s)))
  [ "$left" -gt 0 ] && sleep "$left"
  return 0
}

# The number of the window line that types the token.
typed_line_of() { window "$1" | grep -n 'coor wrap: typed: ' | grep -F -- "$2" | head -n 1 | cut -d: -f1; }

# text <n>: n characters of words.
text() { printf 'word %.0s' $(seq 1 $(($1 / 5 + 1))) | cut -c "1-$1"; }

# Wait until the last nudge is 65 s old (two nudges are 60 s apart).
nudge_gap() { sleep_until $((LAST_NUDGE + 65)); }

case_idle_nudge() {
  local before
  before="$(transcript_count "$1" '[coor nudge]')"
  nudge_gap
  push "$BOSS" "$(agent_of "$1")" "A note for you, no action is necessary. ref $(tok note)" || return 1
  nudged "$1" "$before"
}

case_idle_direct() {
  local t
  t="$(tok idle)"
  push "$BOSS" "$(agent_of "$1")" "DIRECT $OK ref $t" || return 1
  delivered "$1" "$t"
}

case_direct_in_turn() {
  local t
  start_turn "$1" || return 1
  mark "$1"
  t="$(tok inturn)"
  push "$BOSS" "$(agent_of "$1")" "DIRECT $OK ref $t" || return 1
  wait_for 15 typed_has "$1" "$t" || { WHY="the direct message was not typed during the turn"; return 1; }
  is_busy "$1" || { WHY="the turn ended before the line was typed: no evidence for a turn"; return 1; }
  delivered "$1" "$t"
}

case_direct_rows() {
  local t
  t="$(tok rows)"
  # More than two rows of the 160 columns of the field.
  push "$BOSS" "$(agent_of "$1")" "DIRECT $OK ref $t $(text 400)" || return 1
  delivered "$1" "$t"
}

case_direct_1240() {
  local t
  t="$(tok long)"
  # Claude Code shows a line this long as a paste mark ([Pasted text #1]).
  push "$BOSS" "$(agent_of "$1")" "DIRECT $OK ref $t $(text 1240)" || return 1
  delivered "$1" "$t"
}

case_two_direct_2s() {
  local a b
  a="$(tok first)"
  b="$(tok second)"
  push "$BOSS" "$(agent_of "$1")" "DIRECT $OK ref $a" || return 1
  sleep 2
  push "$BOSS" "$(agent_of "$1")" "DIRECT $OK ref $b" || return 1
  delivered "$1" "$a" || return 1
  delivered "$1" "$b" || return 1
  [ "$(typed_line_of "$1" "$a")" -lt "$(typed_line_of "$1" "$b")" ] || { WHY="the two lines were typed in the wrong order"; return 1; }
}

case_user_text_held() {
  local t draft
  t="$(tok held)"
  draft="draft$(tok user)"
  tmux -L "$SOCKET" send-keys -t "$1" -l "$draft"
  sleep 1
  push "$BOSS" "$(agent_of "$1")" "DIRECT $OK ref $t" || return 1
  sleep 15
  if typed_has "$1" "$t"; then
    WHY="the line was typed while text of the user was in the field"
    return 1
  fi
  if transcript_has "$1" "$draft"; then
    WHY="the text of the user was submitted"
    return 1
  fi
  # The person removes the text. Then the line goes.
  tmux -L "$SOCKET" send-keys -t "$1" -N "${#draft}" BSpace
  delivered "$1" "$t" 40 || return 1
  if transcript_has "$1" "$draft"; then
    WHY="the text of the user was submitted"
    return 1
  fi
}

case_stop_9s() {
  local t start
  t="$(tok late)"
  stop_tool "$1" || return 1
  start="$(date +%s)"
  push "$BOSS" "$(agent_of "$1")" "DIRECT $OK ref $t" || return 1
  wait_for 6 typed_has "$1" "$t" || { WHY="the line was not typed while the tool was stopped"; return 1; }
  sleep_until $((start + 9))
  cont_tool
  wait_for 30 log_has "$1" 'coor wrap: late Enter for the typed line after' || { WHY="no late Enter"; return 1; }
  wait_for 60 transcript_has "$1" "$t" || { WHY="the transcript has no line with the token"; return 1; }
}

case_stop_70s_second_line() {
  local a b start
  a="$(tok stalla)"
  b="$(tok stallb)"
  stop_tool "$1" || return 1
  start="$(date +%s)"
  push "$BOSS" "$(agent_of "$1")" "DIRECT $OK ref $a" || return 1
  wait_for 6 typed_has "$1" "$a" || { WHY="the first line was not typed while the tool was stopped"; return 1; }
  sleep_until $((start + 20))
  push "$BOSS" "$(agent_of "$1")" "DIRECT $OK ref $b" || return 1
  sleep_until $((start + 70))
  if typed_has "$1" "$b"; then
    WHY="the second line was typed while the Enter of the first was owed"
    return 1
  fi
  cont_tool
  wait_for 30 log_has "$1" 'coor wrap: late Enter for the typed line after' || { WHY="no late Enter"; return 1; }
  wait_for 30 typed_has "$1" "$b" || { WHY="the second line was not typed after the late Enter"; return 1; }
  [ "$(line_of "$1" 'coor wrap: late Enter')" -lt "$(typed_line_of "$1" "$b")" ] || { WHY="the second line was typed before the late Enter of the first"; return 1; }
  wait_for 60 transcript_has "$1" "$a" || { WHY="the transcript has no line with the first token"; return 1; }
  wait_for 60 transcript_has "$1" "$b" || { WHY="the transcript has no line with the second token"; return 1; }
}

case_nudge_in_turn() {
  local before
  nudge_gap
  start_turn "$1" || return 1
  mark "$1"
  before="$(transcript_count "$1" '[coor nudge]')"
  push "$BOSS" "$(agent_of "$1")" "A note for you during the turn. ref $(tok note)" || return 1
  wait_for 15 typed_nudge "$1" || { WHY="the nudge was not typed during the turn"; return 1; }
  is_busy "$1" || { WHY="the turn ended before the nudge was typed: no evidence for a turn"; return 1; }
  nudged "$1" "$before"
}

# A direct message that is not typed gets the nudge only.
# nudge_only <session> <token> <nudge count before the push>
nudge_only() {
  local session="$1" t="$2" before="$3"
  nudged "$session" "$before" || return 1
  sleep 5
  if typed_has "$session" "$t"; then
    WHY="the direct message was typed"
    return 1
  fi
}

case_direct_old() {
  local t before
  t="$(tok old)"
  nudge_gap
  before="$(transcript_count "$1" '[coor nudge]')"
  push "$BOSS" "$(agent_of "$1")" "DIRECT $OK ref $t" 1200 || return 1
  nudge_only "$1" "$t" "$before"
}

case_not_direct_sender() {
  local t before
  t="$(tok stranger)"
  nudge_gap
  before="$(transcript_count "$1" '[coor nudge]')"
  push "$STRANGER" "$(agent_of "$1")" "DIRECT $OK ref $t" || return 1
  nudge_only "$1" "$t" "$before"
}

case_broadcast_no_nudge() {
  nudge_gap
  push "$BOSS" all "A note for all agents. ref $(tok all)" || return 1
  sleep 20
  if window "$1" | grep -q '^coor wrap: typed: '; then
    WHY="a line was typed for a broadcast"
    return 1
  fi
}

# Last case of its session: the session gets no message after it.
case_monitor_end() {
  broker_cmd revoke "$(agent_of "$1")" || return 1
  wait_for 120 log_has "$1" 'coor wrap: the monitor ended' || { WHY="the monitor did not end"; return 1; }
  wait_for 60 typed_has "$1" '[coor wrap] The coor monitor of this session ended' || { WHY="the line of the ended monitor was not typed"; return 1; }
  sleep 6
  if no_enter "$1"; then
    WHY="a typed line got no Enter"
    return 1
  fi
  wait_for 60 transcript_has "$1" 'The coor monitor of this session ended' || { WHY="the transcript has no line of the ended monitor"; return 1; }
}

case_permission_dialog() {
  local a b
  a="$(tok ask)"
  b="$(tok afterdialog)"
  push "$BOSS" "$(agent_of "$1")" "DIRECT Use the Bash tool to run this command: touch $a.txt" || return 1
  wait_for 30 typed_has "$1" "$a" || { WHY="the line that asks for the command was not typed"; return 1; }
  wait_for 90 dialog_shows "$1" || { WHY="no permission dialog showed"; return 1; }
  mark "$1"
  push "$BOSS" "$(agent_of "$1")" "DIRECT $OK ref $b" || return 1
  sleep 12
  if typed_has "$1" "$b"; then
    WHY="a line was typed while the dialog showed"
    return 1
  fi
  # The person cancels the dialog. Then the line goes.
  tmux -L "$SOCKET" send-keys -t "$1" Escape
  delivered "$1" "$b" 40
}

case_when_busy_hold() {
  local t
  start_turn "$1" || return 1
  mark "$1"
  t="$(tok hold)"
  push "$BOSS" "$(agent_of "$1")" "DIRECT $OK ref $t" || return 1
  sleep 8
  if is_busy "$1" && typed_has "$1" "$t"; then
    WHY="the line was typed during the turn"
    return 1
  fi
  is_busy "$1" || { WHY="the turn ended too early: no evidence for the hold"; return 1; }
  delivered "$1" "$t" 120 || return 1
  if queued_has "$1" "$t"; then
    WHY="the line went into the turn (queue-operation)"
    return 1
  fi
}
