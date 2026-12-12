//! End-to-end test of `coor wrap` with a fake tool: a `sh` script that draws a claude-like input field in a real pseudo-terminal (Unix only, no network).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::classify::Action;
use super::deliver::{Deliverer, Timings};
use super::feed::Feed;
use super::pty::{self, Outcome, Run, Terminal, MONITOR_ENDED};
use super::screen::Profile;

/// A fake tool. It draws the screen, reads one line, appends it to the file
/// `got` and draws again. It ends on the line `quit` (exit 7), or with a
/// signal when the file `stop` shows (the end of the test). In the mode
/// `wrapped` it echoes the input itself, as a full-screen tool does: the
/// text wraps at the terminal width and the closing frame is below it.
const TOOL: &str = r#"#!/bin/sh
dir="$1"; mode="$2"
( while [ ! -e "$dir/stop" ]; do sleep 0.05; done; kill $$ ) &
watch=$!
frame='──────────────────────────────'
if [ "$mode" = wrapped ]; then
  stty -icanon -echo min 1 time 0
  nl=$(printf '\n.'); nl=${nl%.}; cr=$(printf '\r')
  buf=''
  redraw() {
    printf '\033[2J\033[H%s\r\n%s\r\n' 'fake tool' "$frame"
    printf '❯ %s\r\n%s' "$buf" "$frame"
  }
  redraw
  while :; do
    c=$(dd bs=4096 count=1 2>/dev/null; echo .); c=${c%.}
    [ -z "$c" ] && break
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
"#;

/// A key reader that blocks until the test ends.
pub(super) struct NoKeys(pub(super) mpsc::Receiver<Vec<u8>>);

impl Read for NoKeys {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.0.recv() {
            Ok(bytes) => {
                let n = bytes.len().min(buf.len());
                buf[..n].copy_from_slice(&bytes[..n]);
                Ok(n)
            }
            Err(_) => Ok(0),
        }
    }
}

/// The folder of one test. A drop ends the fake tool and removes the folder.
pub(super) struct Dir(pub(super) PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::write(self.0.join("stop"), "");
        std::thread::sleep(Duration::from_millis(200));
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn dir(name: &str) -> Dir {
    let path = std::env::temp_dir().join(format!("coor-446-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    // The prompt of claude is `❯` and a no-break space.
    std::fs::write(path.join("tool.sh"), TOOL.replace("❯ ", "❯\u{a0}")).unwrap();
    std::fs::write(path.join("got"), "").unwrap();
    Dir(path)
}

/// A direct line of a message that was sent now.
pub(super) fn direct(line: &str) -> Feed {
    Feed::Action(Action::Direct {
        line: line.into(),
        sent: jiff::Timestamp::now().as_second(),
    })
}

pub(super) fn timings() -> Timings {
    let ms = Duration::from_millis;
    Timings {
        quiet: ms(100),
        keys_idle: ms(0),
        settle: ms(50),
        give_up: ms(3000),
        gap: ms(100),
        nudge_gap: ms(0),
    }
}

/// The feed, the keys and the thread of one wrapper.
type Started = (
    Sender<Feed>,
    Sender<Vec<u8>>,
    std::thread::JoinHandle<Result<Outcome, crate::error::CoorError>>,
);

/// Start the wrapper on the fake tool in a thread.
fn start(dir: &Path, mode: &str, notes: Arc<Mutex<Vec<String>>>, cols: u16) -> Started {
    let window = Arc::new(Mutex::new((cols, 24)));
    start_in(dir, mode, notes, window, Output::default())
}

/// The same with a window that the test changes and an output that it reads.
fn start_in(
    dir: &Path,
    mode: &str,
    notes: Arc<Mutex<Vec<String>>>,
    window: Arc<Mutex<(u16, u16)>>,
    output: Output,
) -> Started {
    let (feed_tx, feed_rx) = mpsc::channel();
    let (keys_tx, keys_rx) = mpsc::channel();
    let program = vec![
        "sh".to_string(),
        dir.join("tool.sh").display().to_string(),
        dir.display().to_string(),
        mode.to_string(),
    ];
    let handle = std::thread::spawn(move || {
        let mut note = |line: &str| notes.lock().unwrap().push(line.to_string());
        let run = Run {
            program: &program,
            env: &[],
            profile: Profile::built_in("claude"),
            deliverer: Deliverer::new(timings(), Some("NUDGE read the log".into())),
            feed: feed_rx,
            note: &mut note,
            trace: false,
            before_enter: None,
        };
        let terminal = Terminal {
            input: Box::new(NoKeys(keys_rx)),
            output: Box::new(output),
            size: Box::new(move || Some(*window.lock().unwrap())),
        };
        pty::run(run, terminal)
    });
    (feed_tx, keys_tx, handle)
}

pub(super) fn lines(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("got"))
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

/// Wait up to 15 s for the file to have `count` lines.
pub(super) fn wait_for(dir: &Path, count: usize) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let got = lines(dir);
        if got.len() >= count || Instant::now() > deadline {
            return got;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_nudge_and_a_direct_line_are_typed_in_order() {
    let dir = dir("field");
    let notes = Arc::new(Mutex::new(Vec::new()));
    let (feed, _keys, handle) = start(&dir.0, "field", Arc::clone(&notes), 120);
    feed.send(Feed::Action(Action::Nudge)).unwrap();
    assert_eq!(wait_for(&dir.0, 1), ["NUDGE read the log"]);
    let line = "[coor direct · from boss · seq 9] run the tests";
    feed.send(direct(line)).unwrap();
    assert_eq!(wait_for(&dir.0, 2), ["NUDGE read the log", line]);
    feed.send(direct("quit")).unwrap();
    let outcome = handle.join().unwrap().unwrap();
    assert_eq!(outcome.code, 7, "the exit code of the tool");
    assert_eq!((outcome.waiting, outcome.no_enter), (0, 0));
    assert_eq!(outcome.monitor_ended, None);
    assert_eq!(lines(&dir.0).len(), 3);
    let notes = notes.lock().unwrap();
    assert!(
        notes.iter().any(|n| n.contains("typed: NUDGE")),
        "{notes:?}"
    );
}

#[test]
fn nothing_is_typed_while_a_dialog_shows() {
    // `dialog_field`: an empty framed field shows below the dialog (#449).
    for mode in ["dialog", "dialog_field"] {
        let dir = dir(mode);
        let notes = Arc::new(Mutex::new(Vec::new()));
        let (feed, _keys, handle) = start(&dir.0, mode, Arc::clone(&notes), 120);
        feed.send(Feed::Action(Action::Nudge)).unwrap();
        feed.send(direct("quit")).unwrap();
        // Many times the delivery timings: a typed line would be in the file.
        let deadline = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < deadline && lines(&dir.0).is_empty() {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(lines(&dir.0).is_empty(), "{mode}");
        assert!(notes.lock().unwrap().is_empty(), "{mode}");
        // The end of the test ends the tool with a signal: exit code 1.
        std::fs::write(dir.0.join("stop"), "").unwrap();
        let outcome = handle.join().unwrap().unwrap();
        assert_eq!(outcome.code, 1);
        assert_eq!(outcome.waiting, 2, "the nudge and the direct line wait");
    }
}

#[test]
fn a_line_wider_than_the_terminal_gets_its_enter() {
    let dir = dir("wrapped");
    let notes = Arc::new(Mutex::new(Vec::new()));
    let (feed, _keys, handle) = start(&dir.0, "wrapped", Arc::clone(&notes), 40);
    let long = format!(
        "[coor direct from boss seq 9] {}",
        "run the tests ".repeat(6)
    );
    assert!(long.len() > 80, "three rows at 40 columns");
    feed.send(direct(&long)).unwrap();
    assert_eq!(
        wait_for(&dir.0, 1),
        [long.as_str()],
        "{:?}",
        notes.lock().unwrap()
    );
    feed.send(direct("quit")).unwrap();
    let outcome = handle.join().unwrap().unwrap();
    assert_eq!((outcome.code, outcome.no_enter), (7, 0));
}

#[test]
fn nothing_is_typed_after_text_that_a_smaller_window_cuts() {
    let dir = dir("cut");
    let (notes, output) = (Arc::new(Mutex::new(Vec::new())), Output::default());
    let window = Arc::new(Mutex::new((80, 24)));
    let (to_test, size) = (output.clone(), Arc::clone(&window));
    let (feed, keys, handle) = start_in(&dir.0, "field", Arc::clone(&notes), size, to_test);
    assert!(output.shows("fake tool"));
    // The text of the user starts behind column 40. The tool does not draw
    // again after the resize.
    let draft = format!("{}draft", " ".repeat(60));
    keys.send(draft.clone().into_bytes()).unwrap();
    assert!(output.shows("draft"));
    *window.lock().unwrap() = (40, 24);
    std::thread::sleep(Duration::from_millis(500));
    feed.send(Feed::Action(Action::Nudge)).unwrap();
    // Many times the delivery timings.
    std::thread::sleep(Duration::from_millis(1500));
    assert!(notes.lock().unwrap().is_empty(), "{:?}", notes.lock());
    // Enter of the user: the tool draws an empty field, and the nudge goes.
    keys.send(b"\n".to_vec()).unwrap();
    assert_eq!(wait_for(&dir.0, 2), [draft.as_str(), "NUDGE read the log"]);
    feed.send(direct("quit")).unwrap();
    assert_eq!(handle.join().unwrap().unwrap().code, 7);
}

#[test]
fn a_monitor_that_ends_gives_one_notice_first() {
    let dir = dir("ended");
    let notes = Arc::new(Mutex::new(Vec::new()));
    // The notice is wider than 120 columns: the tool must redraw it.
    let (feed, _keys, handle) = start(&dir.0, "wrapped", Arc::clone(&notes), 120);
    feed.send(direct("D1")).unwrap();
    feed.send(Feed::Ended("the token was refused".into()))
        .unwrap();
    let got = wait_for(&dir.0, 2);
    // D1 can go before the end arrives; the notice goes before each later line.
    assert!(got.contains(&MONITOR_ENDED.to_string()), "{got:?}");
    assert!(got.contains(&"D1".to_string()), "{got:?}");
    assert!(got.iter().all(|line| !line.contains("refused")), "{got:?}");
    std::fs::write(dir.0.join("stop"), "").unwrap();
    let outcome = handle.join().unwrap().unwrap();
    assert_eq!(
        outcome.monitor_ended.as_deref(),
        Some("the token was refused")
    );
    assert_eq!(outcome.waiting, 0);
}

/// The output of the wrapper, for the test to read.
#[derive(Clone, Default)]
struct Output(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Output {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Output {
    /// Wait up to 15 s for the text.
    fn shows(&self, text: &str) -> bool {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if String::from_utf8_lossy(&self.0.lock().unwrap()).contains(text) {
                return true;
            }
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Draws 40 wide characters (80 columns). For each input line it clears from
/// column 61 to the line end, then prints the window size and the line.
const WIDE: &str = r#"stty -echo
printf '漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢漢'
printf '\033[2;1Hready'
while IFS= read -r line; do
  printf '\033[1;61H\033[K\033[3;1H<%s:%s>' "$(stty size)" "$line"
  if [ "$line" = end ]; then exit 5; fi
done"#;

#[test]
fn keys_output_and_size_pass_through_when_a_resize_cuts_a_wide_character() {
    let (_feed, feed_rx) = mpsc::channel();
    let (keys, keys_rx) = mpsc::channel::<Vec<u8>>();
    let (output, window) = (Output::default(), Arc::new(Mutex::new((80u16, 24u16))));
    let (to_test, size) = (output.clone(), Arc::clone(&window));
    let (done_tx, done) = mpsc::channel();
    std::thread::spawn(move || {
        let program = ["sh", "-c", WIDE].map(String::from);
        let run = Run {
            program: &program,
            env: &[],
            profile: Profile::built_in("claude"),
            deliverer: Deliverer::new(timings(), None),
            feed: feed_rx,
            note: &mut |_| {},
            trace: false,
            before_enter: None,
        };
        let terminal = Terminal {
            input: Box::new(NoKeys(keys_rx)),
            output: Box::new(to_test),
            size: Box::new(move || Some(*size.lock().unwrap())),
        };
        let _ = done_tx.send(pty::run(run, terminal));
    });
    assert!(output.shows("ready"));
    // A size of 0 is not a size: the program keeps the last one.
    for (new, key, shown) in [
        ((61, 24), "one", "<24 61:one>"),
        ((0, 0), "two", "<24 61:two>"),
        ((1, 24), "three", "<24 1:three>"),
        ((70, 20), "end", "<20 70:end>"),
    ] {
        *window.lock().unwrap() = new;
        // Some checks of the wrapper loop, so that it sees the new size.
        std::thread::sleep(Duration::from_millis(500));
        keys.send(format!("{key}\n").into_bytes()).unwrap();
        assert!(output.shows(shown), "no {shown}");
    }
    let outcome = done.recv_timeout(Duration::from_secs(15));
    assert_eq!(outcome.expect("the run must end").unwrap().code, 5);
}
