//! Test of the terminal ends of `coor wrap` (NeoTech/agent-swarm#546): a program that started with no usable terminal is a failed start, so the start gate stays closed; uses the portable-pty crate (pty(7)).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;

use portable_pty::native_pty_system;

use super::{attach, pty_size, DEFAULT_SIZE};

#[test]
fn a_terminal_with_no_writer_does_not_report_the_start() {
    let pair = native_pty_system().openpty(pty_size(DEFAULT_SIZE)).unwrap();
    let started = Cell::new(0);
    let on_spawn = || started.set(started.get() + 1);
    let ends = attach(&*pair.master, Some(Box::new(on_spawn))).unwrap();
    assert_eq!(started.get(), 1);
    // The crate gives the writer one time: the second call is the failure.
    let Err(err) = attach(&*pair.master, Some(Box::new(on_spawn))) else {
        panic!("a second writer");
    };
    assert!(
        err.to_string().contains("write the pseudo-terminal"),
        "{err}"
    );
    assert_eq!(started.get(), 1, "a failed start must not open the gate");
    drop(ends);
}
