//! End-to-end test of `coor wrap` with a resize that cuts a wide character: keys, output and window size pass through a real pseudo-terminal (Unix only, no network).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::deliver::Deliverer;
use super::pty::{self, Run, Terminal};
use super::pty_tests::{timings, NoKeys, Output};
use super::screen::Profile;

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
