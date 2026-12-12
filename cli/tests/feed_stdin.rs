//! The stdin helper of the CLI tests (#471): a child that exits before it reads its stdin does not make the test fail.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

#[cfg(unix)]
#[test]
fn a_child_that_exits_before_it_reads_stdin_keeps_its_result() {
    let mut child = std::process::Command::new("sh")
        .args(["-c", "exit 3"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // Wait until the child has exited, so its end of the pipe is closed.
    // The text is larger than a pipe buffer: a write cannot complete.
    let start = std::time::Instant::now();
    while child.try_wait().unwrap().is_none() {
        assert!(start.elapsed().as_secs() < 10, "the child did not exit");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    common::run::feed_stdin(&mut child, &vec![b'x'; 1 << 20]);
    let run = common::run::finish(child);
    assert_eq!(run.code, Some(3));
}

#[cfg(unix)]
#[test]
fn a_child_that_reads_stdin_gets_all_of_the_text() {
    let mut child = std::process::Command::new("cat")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    common::run::feed_stdin(&mut child, b"token-text\n");
    let run = common::run::finish(child);
    assert_eq!(run.code, Some(0));
    assert_eq!(run.stdout.trim_end(), "token-text");
}
