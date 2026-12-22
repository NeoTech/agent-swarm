//! End-to-end tests of the bracketed paste of `coor wrap` (NeoTech/agent-swarm#585): a `sh` fake tool in a real pseudo-terminal keeps each byte that it gets (Unix only, no network); the long-line screens are from the measurements in the issue.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use super::classify::{classify, Action, Receiver};
use super::deliver::Deliverer;
use super::feed::Feed;
use super::paste::{END, START};
use super::pty::{self, Run, Terminal};
use super::pty_tests::{dir, direct, start_as, timings, Dir, NoKeys, Notes, Output, Started};
use super::screen::Profile;

/// A fake tool in raw mode. Each byte that it gets goes to the file `raw`.
/// With `on`, it switches on mode 2004. A text of more than 800 bytes shows
/// as Claude Code shows it: a paste as the mark alone, fast keys as the mark
/// with old text behind it. The file `off` or `on` switches the mode later,
/// with no new drawing.
pub(super) const TOOL: &str = r#"#!/bin/sh
LC_ALL=C; export LC_ALL
dir="$1"
( while [ ! -e "$dir/stop" ]; do sleep 0.05; done; kill -9 $$ ) &
( while [ ! -e "$dir/stop" ]; do
    [ -e "$dir/off" ] && printf '\033[?2004l' && break
    [ -e "$dir/on" ] && printf '\033[?2004h' && break
    sleep 0.05
  done ) &
stty raw -echo
frame='──────────────────────────────'
esc=$(printf '\033'); cr=$(printf '\r')
draw() { printf '\033[2J\033[H%s\r\n%s\r\n❯\302\240%s\r\n%s' 'fake tool' "$frame" "$1" "$frame"; }
[ "$2" = on ] && printf '\033[?2004h'
draw ''
buf=''
while :; do
  c=$(dd bs=4096 count=1 2>/dev/null; echo .); c=${c%.}
  [ -z "$c" ] && break
  printf '%s' "$c" >> "$dir/raw"
  buf="$buf$c"
  case "$buf" in
    *"$cr") buf=''; draw ''; continue ;;
    "$esc[200~"*"$esc[201~") text=${buf#"$esc[200~"}; text=${text%"$esc[201~"}; rest='' ;;
    "$esc"*) continue ;;
    *) text=$buf; rest='d word word' ;;
  esac
  [ ${#text} -gt 800 ] && text="[Pasted text #1]$rest"
  draw "$text"
done
"#;

fn tool(name: &str, mode: &str, notes: &Notes, profile: Option<Profile>) -> (Dir, Started) {
    let dir = dir(name);
    std::fs::write(dir.0.join("tool.sh"), TOOL).unwrap();
    std::fs::write(dir.0.join("raw"), "").unwrap();
    let started = start_as(&dir.0, mode, Arc::clone(notes), 160, profile);
    (dir, started)
}

/// Wait up to 15 s for the tool to have `count` bytes, then a time in which
/// a further key would arrive.
pub(super) fn raw(dir: &Path, count: usize) -> String {
    let deadline = Instant::now() + Duration::from_secs(15);
    let read = || std::fs::read(dir.join("raw")).unwrap();
    while read().len() < count && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(400));
    String::from_utf8(read()).unwrap()
}

fn long_line() -> String {
    format!("[coor direct · from boss] {}end", "word ".repeat(240))
}

#[test]
fn a_long_line_goes_as_one_paste_and_gets_its_enter() {
    let notes = Notes::default();
    let claude = Profile::built_in("claude");
    let (dir, (feed, _keys, handle)) = tool("paste-long", "on", &notes, claude);
    let first = format!("{START}{}{END}\r", long_line());
    feed.send(direct(&long_line())).unwrap();
    assert_eq!(raw(&dir.0, first.len()), first, "{:?}", notes.lock());
    // The long line does not block the next one, and a short line is a
    // paste too.
    feed.send(direct("D2 short")).unwrap();
    let both = format!("{first}{START}D2 short{END}\r");
    assert_eq!(raw(&dir.0, both.len()), both, "{:?}", notes.lock());
    std::fs::write(dir.0.join("stop"), "").unwrap();
    let outcome = handle.join().unwrap().unwrap();
    assert_eq!((outcome.waiting, outcome.no_enter), (0, 0));
}

#[test]
fn hostile_text_stays_in_the_paste_and_gives_no_key() {
    let notes = Notes::default();
    let claude = Profile::built_in("claude");
    let (dir, (feed, _keys, handle)) = tool("paste-hostile", "on", &notes, claude);
    let me = Receiver {
        agent_id: "me".into(),
        now: jiff::Timestamp::now().as_second(),
        direct_from: vec!["boss".into()],
    };
    let mut want = String::new();
    for hostile in [
        "go \x1b[201~\r1\rrm",
        "go \x1b[20\x1b[201~1~\r\nrm",
        "go \x1b[20\x1b1~\nrm",
        "go \u{9b}201~\u{85}\rrm",
    ] {
        // Past the cleaning of the message: the write step alone must do.
        let spaces: String = hostile
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        feed.send(direct(hostile)).unwrap();
        want += &format!("{START}{spaces}{END}\r");
        assert_eq!(raw(&dir.0, want.len()), want, "{:?}", notes.lock());
        // The whole way of a message of the broker.
        let message = serde_json::json!({
            "kind": "msg", "seq": 7, "from": "boss", "to": "me",
            "ts": jiff::Timestamp::now().to_string(), "body": format!("DIRECT {hostile}"),
        });
        let action = classify(&message.to_string(), &me);
        let Action::Direct { line, .. } = &action else {
            panic!("{action:?}");
        };
        want += &format!("{START}{line}{END}\r");
        feed.send(Feed::Action(action)).unwrap();
        assert_eq!(raw(&dir.0, want.len()), want, "{:?}", notes.lock());
    }
    std::fs::write(dir.0.join("stop"), "").unwrap();
    assert_eq!(handle.join().unwrap().unwrap().no_enter, 0);
}

/// Mode 2004 is off, or the profile does not allow a paste: plain keys. The
/// text behind the mark of a long line still stops the Enter: the check of
/// the field is not weaker.
#[test]
fn a_tool_without_mode_2004_or_a_profile_without_paste_gets_keys() {
    let claude = || Profile::built_in("claude").unwrap();
    let no_paste = Profile {
        bracketed_paste: false,
        ..claude()
    };
    for (name, mode, profile) in [
        ("paste-off", "off", claude()),
        ("paste-profile", "on", no_paste),
    ] {
        let notes = Notes::default();
        let (dir, (feed, _keys, handle)) = tool(name, mode, &notes, Some(profile));
        feed.send(direct("D1 \x1b[201~\rshort")).unwrap();
        let first = "D1  [201~ short\r";
        assert_eq!(raw(&dir.0, first.len()), first, "{name} {:?}", notes.lock());
        feed.send(direct(&long_line())).unwrap();
        let both = format!("{first}{}", long_line());
        assert_eq!(raw(&dir.0, both.len()), both, "{name}");
        let stop = "coor wrap: no Enter for the typed line: the input field showed a text that \
                    is not the typed line";
        let deadline = Instant::now() + Duration::from_secs(15);
        while !notes.lock().unwrap().iter().any(|line| line == stop) {
            assert!(Instant::now() < deadline, "{name} {:?}", notes.lock());
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(raw(&dir.0, both.len()), both, "{name}: no Enter");
        std::fs::write(dir.0.join("stop"), "").unwrap();
        assert_eq!(handle.join().unwrap().unwrap().no_enter, 1);
    }
}

/// The tool changes the mode after the step of the deliverer and before the
/// write (review of PR #586). The trace line comes in this gap: its hook
/// waits until the wrapper has the change. The mode at the write counts.
#[test]
fn a_mode_change_just_before_the_write_counts() {
    for (mode, change, sequence, want) in [
        ("on", "off", "\x1b[?2004l", "hello\r".to_string()),
        ("off", "on", "\x1b[?2004h", format!("{START}hello{END}\r")),
    ] {
        let dir = dir(&format!("paste-late-{change}"));
        std::fs::write(dir.0.join("tool.sh"), TOOL).unwrap();
        std::fs::write(dir.0.join("raw"), "").unwrap();
        let path = |name: &str| dir.0.join(name).display().to_string();
        let program = [
            "sh".into(),
            path("tool.sh"),
            dir.0.display().to_string(),
            mode.into(),
        ];
        let (feed, feed_rx) = mpsc::channel();
        let (_keys, keys_rx) = mpsc::channel();
        let output = Output::default();
        let to_test = output.clone();
        let (flag, notes) = (dir.0.join(change), Arc::new(Mutex::new(Vec::new())));
        let seen = Arc::clone(&notes);
        let handle = std::thread::spawn(move || {
            let mut note = |line: &str| {
                if line.contains("trace before the typed line") {
                    std::fs::write(&flag, "").unwrap();
                    assert!(to_test.shows(sequence), "the tool changes the mode");
                    // The user gets the output just before the screen model.
                    std::thread::sleep(Duration::from_millis(200));
                }
                seen.lock().unwrap().push(line.to_string());
            };
            let run = Run {
                program: &program,
                env: &[],
                profile: Profile::built_in("claude"),
                deliverer: Deliverer::new(timings(), None),
                feed: feed_rx,
                note: &mut note,
                trace: true,
                before_enter: None,
                on_spawn: None,
            };
            let terminal = Terminal {
                input: Box::new(NoKeys(keys_rx)),
                output: Box::new(output),
                size: Box::new(|| Some((160, 24))),
            };
            pty::run(run, terminal)
        });
        feed.send(direct("hello")).unwrap();
        assert_eq!(raw(&dir.0, want.len()), want, "{:?}", notes.lock());
        std::fs::write(dir.0.join("stop"), "").unwrap();
        assert_eq!(handle.join().unwrap().unwrap().no_enter, 0);
    }
}
