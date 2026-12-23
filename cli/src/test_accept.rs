//! Test helper: accept one loopback connection within a time limit (issue #205)
//! or while the client can still connect (issue #575).

use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

/// The longest wait for the next bytes of a connected client.
pub const LIMIT: Duration = Duration::from_secs(10);

/// Accept one connection or panic with a clear message after 10 seconds.
/// A client call that failed before it connected then fails the test
/// and does not hang it.
pub fn accept_within_limit(listener: &TcpListener) -> TcpStream {
    let start = Instant::now();
    accept_until(listener, || start.elapsed() >= LIMIT)
        .unwrap_or_else(|| panic!("mock server: no client connected within {LIMIT:?}"))
}

/// Accept one connection, or `None` when `ended` says that no client comes
/// any more. The wait has no time limit of its own: use it for a client with a
/// slow start, for example a different process (issue #575). A client that
/// connected and then sends nothing ends the read after [`LIMIT`].
pub fn accept_until(listener: &TcpListener, mut ended: impl FnMut() -> bool) -> Option<TcpStream> {
    listener.set_nonblocking(true).expect("set_nonblocking");
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false).expect("set_nonblocking");
                stream
                    .set_read_timeout(Some(LIMIT))
                    .expect("set_read_timeout");
                return Some(stream);
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                if ended() {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("mock server: accept failed: {error}"),
        }
    }
}
