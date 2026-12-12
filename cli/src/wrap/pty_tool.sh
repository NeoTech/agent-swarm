#!/bin/sh
# Fake tool of the `coor wrap` pty tests (pty_tests.rs, #446, #449, #451): it draws a claude-like input field and writes each line that it reads to "$dir/got".
dir="$1"; mode="$2"
( while [ ! -e "$dir/stop" ]; do sleep 0.05; done; kill $$ ) &
watch=$!
frame='──────────────────────────────'
if [ "$mode" = wrapped ]; then
  stty -icanon -echo min 1 time 0
  nl=$(printf '\n.'); nl=${nl%.}; cr=$(printf '\r'); esc=$(printf '\033')
  buf=''
  redraw() {
    printf '\033[2J\033[H%s\r\n%s\r\n' 'fake tool' "$frame"
    printf '❯ %s\r\n%s' "$buf" "$frame"
  }
  redraw
  while :; do
    c=$(dd bs=4096 count=1 2>/dev/null; echo .); c=${c%.}
    [ -z "$c" ] && break
    c=${c%%"$esc"*}
    case "$c" in
      *"$nl"|*"$cr")
        buf="$buf${c%?}"
        printf '%s\n' "$buf" >> "$dir/got"
        if [ "$buf" = quit ]; then kill $watch; exit 7; fi
        buf='' ;;
      *) buf="$buf$c" ;;
    esac
    redraw
  done
  kill $watch
  exit 9
fi
draw() {
  printf '\033[2J\033[H'
  if [ "$mode" = dialog ]; then
    printf '%s\r\n' 'Do you want to allow this edit?' ' 1. Yes' ' 2. No'
  elif [ "$mode" = dim ]; then
    printf '%s\r\n%s\r\n❯ \033[2m%s\033[0m\r\n%s\033[3;26H' 'fake tool' "$frame" 'some text already typed' "$frame"
  elif [ "$mode" = dialog_field ]; then
    printf '%s\r\n' 'Do you want to proceed?' '❯ 1. Yes' '  2. No' "$frame" "❯ " "$frame"
  else
    printf '%s\r\n' 'fake tool' "$frame" "❯ " "$frame"
    printf '\033[3;3H'
  fi
}
draw
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$dir/got"
  if [ "$line" = quit ]; then kill $watch; exit 7; fi
  draw
done
kill $watch
exit 9
