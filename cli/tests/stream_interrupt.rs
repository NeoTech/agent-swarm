//! A signal that interrupts the stream (NeoTech/agent-swarm#648): an interrupted read counts as idle, an interrupted handshake goes on, and the connection stays open; EINTR and `sigaction` by POSIX.1-2017, against the local test broker.
// Integration tests: AGENTS.md permits unwrap, expect and panic in tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
mod unix {
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use coor::channel::Channel;
    use coor::credentials::Token;
    use coor::endpoint::Endpoint;
    use coor::error::CoorError;
    use coor::stream::{Incoming, Stream};

    use super::common::Broker;

    /// Longer than each test needs: a wait that ends before it was interrupted.
    const WAIT: Duration = Duration::from_secs(20);

    extern "C" fn on_signal(_: libc::c_int) {}

    /// Run `work` while a second thread sends signals to this thread. One
    /// signal is not sufficient: it can come before `work` waits.
    fn with_signals<T>(work: impl FnOnce() -> T) -> T {
        // SAFETY: a zeroed `sigaction` is valid (an empty mask, and no flags:
        // without `SA_RESTART` a system call that waits ends with EINTR), the
        // handler does nothing, and `pthread_self` has no precondition.
        let reader = unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = on_signal as *const () as libc::sighandler_t;
            let done = libc::sigaction(libc::SIGUSR1, &action, std::ptr::null_mut());
            assert_eq!(done, 0, "sigaction");
            libc::pthread_self()
        };
        let ended = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                while !ended.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(20));
                    // SAFETY: the reader thread waits for this scope, so its id is valid.
                    unsafe { libc::pthread_kill(reader, libc::SIGUSR1) };
                }
            });
            let got = work();
            ended.store(true, Ordering::SeqCst);
            got
        })
    }

    fn connect(url: &str, token: &str, limit: Duration) -> Result<Stream, CoorError> {
        Stream::connect(
            &Endpoint::parse(url).unwrap(),
            &Channel::parse("NeoTech/Camcraft").unwrap(),
            &Token::new(token).unwrap(),
            limit,
            &Default::default(),
            None,
        )
    }

    #[test]
    fn a_read_that_a_signal_interrupts_is_idle_and_the_stream_stays_open() {
        let broker = Broker::start();
        let mut stream = connect(&broker.url(), broker.token(), WAIT).unwrap();
        stream
            .send_json(&serde_json::json!({"op": "subscribe", "after": 0}))
            .unwrap();
        let Incoming::Text(answer) = stream.read(WAIT).unwrap() else {
            panic!("no answer to the subscribe");
        };
        assert!(answer.contains("subscribed"), "{answer}");

        let start = Instant::now();
        let got = with_signals(|| stream.read(WAIT)).expect("a signal is not a failed connection");
        assert_eq!(got, Incoming::Idle);
        assert!(start.elapsed() < WAIT, "no signal interrupted the read");

        // The same connection still gives the next message.
        broker.push("lead", "all", "HOLD all");
        let Incoming::Text(message) = stream.read(WAIT).unwrap() else {
            panic!("no message on the same stream");
        };
        assert!(message.contains("HOLD all"), "{message}");
        assert_eq!(broker.subscribes(), [0], "one connection");
    }

    #[test]
    fn a_handshake_that_a_signal_interrupts_goes_on() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (tcp, _) = listener.accept().unwrap();
            // The client waits for the answer, and gets signals, for this time.
            std::thread::sleep(Duration::from_millis(500));
            tungstenite::accept(tcp).map(|_| ()).unwrap();
        });
        with_signals(|| connect(&url, "test-token", WAIT))
            .map(|_| ())
            .expect("a signal is not a failed connection");
        server.join().unwrap();
    }

    #[test]
    fn a_handshake_with_no_answer_ends_at_the_limit_also_with_signals() {
        // The system accepts the connection; no program answers it.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let start = Instant::now();
        let err = with_signals(|| connect(&url, "test-token", Duration::from_millis(500)))
            .map(|_| ())
            .unwrap_err();
        assert!(err.to_string().contains("in time"), "{err}");
        assert!(start.elapsed() >= Duration::from_millis(500));
        assert!(start.elapsed() < WAIT, "the signals moved the limit");
    }
}
