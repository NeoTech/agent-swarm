//! Test helper: accept one loopback connection within a time limit (issue #205).

use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

/// Accept one connection or panic with a clear message after 10 seconds.
/// A client call that failed before it connected then fails the test
/// and does not hang it.
pub fn accept_within_limit(listener: &TcpListener) -> TcpStream {
    let limit = Duration::from_secs(10);
    let start = Instant::now();
    listener.set_nonblocking(true).expect("set_nonblocking");
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false).expect("set_nonblocking");
                stream
                    .set_read_timeout(Some(limit))
                    .expect("set_read_timeout");
                return stream;
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(
                    start.elapsed() < limit,
                    "mock server: no client connected within {limit:?}"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("mock server: accept failed: {error}"),
        }
    }
}
