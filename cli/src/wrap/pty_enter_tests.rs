//! Tests of the key check under the writer lock before an Enter of `coor wrap`, also a late Enter (pty.rs, NeoTech/agent-swarm#476).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;

/// A writer that keeps each byte for the test.
struct Keep(Arc<Mutex<Vec<u8>>>);

impl Write for Keep {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The writer, its bytes and the shared state of one check.
type Parts = (
    Mutex<Box<dyn Write + Send>>,
    Arc<Mutex<Vec<u8>>>,
    Mutex<Shared>,
);

fn parts(last_key: Instant) -> Parts {
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let writer: Mutex<Box<dyn Write + Send>> = Mutex::new(Box::new(Keep(Arc::clone(&bytes))));
    let shared = Mutex::new(Shared {
        model: Model::new((80, 24)),
        last_output: last_key,
        last_key,
        last_key_kind: Kind::Text,
    });
    (writer, bytes, shared)
}

#[test]
fn a_key_after_the_typed_text_stops_the_enter_under_the_writer_lock() {
    let typed = Instant::now();
    // The key came after the text: no Enter, and the reason names the kind.
    let (writer, bytes, shared) = parts(typed + Duration::from_millis(10));
    let why = enter(&writer, &shared, Some(typed)).unwrap_err();
    assert_eq!(why, key_after_text(Kind::Text));
    assert!(bytes.lock().unwrap().is_empty());
    // The last key came before the text: Enter.
    let (writer, bytes, shared) = parts(typed - Duration::from_millis(10));
    enter(&writer, &shared, Some(typed)).unwrap();
    assert_eq!(*bytes.lock().unwrap(), b"\r");
}
