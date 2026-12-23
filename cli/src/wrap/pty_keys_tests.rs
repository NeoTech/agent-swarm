//! Tests of the key thread of `coor wrap` (pty_keys.rs, NeoTech/agent-swarm#585): when an open paste of the user shows to the wrapper loop, compared with the write to the tool.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use super::*;
use crate::wrap::model::Model;

/// The input of the user: one part for each read.
struct Parts(Vec<&'static [u8]>);

impl Read for Parts {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.0.is_empty() {
            return Ok(0);
        }
        let part = self.0.remove(0);
        buf[..part.len()].copy_from_slice(part);
        Ok(part.len())
    }
}

/// A tool that keeps `paste_open` at the moment of each write.
struct Tool(Arc<Mutex<Shared>>, Arc<Mutex<Vec<bool>>>);

impl Write for Tool {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let open = lock(&self.0).keys.paste_open;
        self.1.lock().unwrap().push(open);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_paste_is_open_before_its_start_and_until_its_end_is_written() {
    let start = Instant::now();
    let shared = Arc::new(Mutex::new(Shared {
        model: Model::new((80, 24)),
        last_output: start,
        keys: Keys {
            last: start,
            kind: Kind::Text,
            paste_open: false,
            paste_mark: false,
        },
    }));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let tool = Tool(Arc::clone(&shared), Arc::clone(&seen));
    let writer: Writer = Mutex::new(Box::new(tool));
    let run = |parts| pass_on(Parts(parts), &shared, &writer, None);
    run(vec![b"a", b"\x1b[200~b", b"c", b"\x1b[201~", b"d"]);
    assert_eq!(*seen.lock().unwrap(), [false, true, true, true, false]);
    assert!(!lock(&shared).keys.paste_open);
    // The input ends in an open paste: it stays open.
    run(vec![b"\x1b[200~b"]);
    assert!(lock(&shared).keys.paste_open);
    assert!(!lock(&shared).keys.paste_mark);
}

#[test]
fn a_cut_start_mark_shows_as_a_mark_until_its_rest_is_written() {
    // #587: a cursor report cut after `ESC [ 20`. The loop sees the mark
    // until the bytes that end the report are written, then nothing.
    let start = Instant::now();
    let keys = Keys {
        last: start,
        kind: Kind::Text,
        paste_open: false,
        paste_mark: false,
    };
    let shared = Arc::new(Mutex::new(Shared {
        model: Model::new((80, 24)),
        last_output: start,
        keys,
    }));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let tool = Tool(Arc::clone(&shared), Arc::clone(&seen));
    let writer: Writer = Mutex::new(Box::new(tool));
    pass_on(Parts(vec![b"\x1b[20", b";5R"]), &shared, &writer, None);
    assert_eq!(*seen.lock().unwrap(), [true, true]);
    let keys = lock(&shared).keys;
    assert!(!keys.paste_open && !keys.paste_mark);
    assert_eq!(keys.last, start, "a report is no key");
}
