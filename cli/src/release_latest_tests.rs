//! Tests of the latest release lookup (issue #454) with recorded GitHub answers, replayed from memory and over a loopback socket (RFC 9112).

use super::*;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;

/// The answers of the issue #454 report, as GitHub sent them (only the read
/// headers and the body). 2026-12-12T21:00:00Z is `NOW`.
const NOW: u64 = 1_797_109_200;
const REDIRECT: &str = "HTTP/1.1 302 Found\r\nLocation: https://github.com/NeoTech/agent-swarm/releases/tag/v0.1.14\r\nConnection: close\r\n\r\n";
const RATE_LIMITED: &str = "HTTP/1.1 403 rate limit exceeded\r\nContent-Type: application/json; charset=utf-8\r\nx-ratelimit-limit: 60\r\nx-ratelimit-remaining: 0\r\nx-ratelimit-reset: 1797110640\r\nx-ratelimit-used: 60\r\nx-ratelimit-resource: core\r\nConnection: close\r\n\r\n{\"message\":\"API rate limit exceeded for 192.0.2.1.\",\"status\":\"403\"}";
const TOO_MANY: &str =
    "HTTP/1.1 429 Too Many Requests\r\nretry-after: 120\r\nConnection: close\r\n\r\n";
const FORBIDDEN: &str =
    "HTTP/1.1 403 Forbidden\r\nx-ratelimit-remaining: 41\r\nConnection: close\r\n\r\n";
const API_OK: &str = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nx-ratelimit-remaining: 59\r\nConnection: close\r\n\r\n{\"tag_name\":\"v0.1.14\",\"draft\":false}";
const NOT_FOUND: &str =
    "HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n{\"message\":\"Not Found\"}";

/// The `Answer` of a recorded HTTP text: the reference that `fetch` must match.
fn recorded(raw: &str) -> Answer {
    let (head, body) = raw.split_once("\r\n\r\n").unwrap();
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .unwrap()
        .split(' ')
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let mut answer = Answer {
        status,
        ..Answer::default()
    };
    for line in lines {
        let (name, value) = line.split_once(':').unwrap();
        let value = Some(value.trim().to_string());
        match name.to_ascii_lowercase().as_str() {
            "location" => answer.location = value,
            "x-ratelimit-remaining" => answer.remaining = value,
            "x-ratelimit-reset" => answer.reset = value,
            "retry-after" => answer.retry_after = value,
            _ => {}
        }
    }
    if status == 200 {
        answer.body = body.to_string();
    }
    answer
}

/// A fake request: the recorded answer of each URL, in the order asked. A URL
/// with no answer is a connection failure.
fn replay<'a>(
    answers: &'a [(&'a str, &'a str)],
    asked: &'a std::cell::RefCell<Vec<String>>,
) -> impl Fn(&str) -> Result<Answer, CoorError> + 'a {
    move |url: &str| {
        asked.borrow_mut().push(url.to_string());
        answers
            .iter()
            .find(|(at, _)| *at == url)
            .map(|(_, raw)| recorded(raw))
            .ok_or_else(|| CoorError::Transport("connection refused".into()))
    }
}

fn run(answers: &[(&str, &str)]) -> (Result<String, CoorError>, Vec<String>, String) {
    let sources = Sources::github().unwrap();
    let asked = std::cell::RefCell::new(Vec::new());
    let fetch = replay(answers, &asked);
    let mut diag = Vec::new();
    let result = latest_from(&sources, &fetch, NOW, &mut diag);
    drop(fetch);
    (result, asked.into_inner(), String::from_utf8(diag).unwrap())
}

fn web() -> String {
    Sources::github().unwrap().web
}

fn api() -> String {
    Sources::github().unwrap().api
}

#[test]
fn the_redirect_gives_the_tag_and_the_api_is_not_asked() {
    let (result, asked, diag) = run(&[(&web(), REDIRECT), (&api(), RATE_LIMITED)]);
    assert_eq!(result.unwrap(), "v0.1.14");
    assert_eq!(
        asked,
        [web()],
        "the limited API route is only a second source"
    );
    assert_eq!(diag, "");
}

#[test]
fn the_rate_limit_names_the_limit_the_reset_time_and_to() {
    let (result, asked, diag) = run(&[(&api(), RATE_LIMITED)]);
    let error = result.unwrap_err();
    assert_eq!(asked, [web(), api()]);
    assert!(
        diag.contains("note: cannot read the release page"),
        "{diag}"
    );
    let text = error.to_string();
    assert_eq!(
        text,
        "the GitHub API rate limit is reached (HTTP 403, no requests remain for this IP address); \
         it resets at 2026-12-12T21:24:00Z (in 24 min). Use --to vX.Y.Z to select a release now"
    );
    assert!(!text.contains("connection failed"), "{text}");
    assert!(matches!(error, CoorError::Service(_)), "{error:?}");
}

#[test]
fn a_429_with_a_wait_time_is_a_rate_limit_too() {
    let (result, _, _) = run(&[(&web(), NOT_FOUND), (&api(), TOO_MANY)]);
    let text = result.unwrap_err().to_string();
    assert!(
        text.contains("rate limit") && text.contains("HTTP 429"),
        "{text}"
    );
    assert!(text.contains("2026-12-12T21:02:00Z (in 2 min)"), "{text}");
    assert!(text.contains("--to vX.Y.Z"), "{text}");
}

#[test]
fn a_limit_without_a_reset_says_that_the_time_is_unknown() {
    let raw = "HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\n\r\n";
    let (result, _, _) = run(&[(&api(), raw)]);
    let text = result.unwrap_err().to_string();
    assert!(
        text.contains("reset time is unknown") && text.contains("--to"),
        "{text}"
    );
}

#[test]
fn a_403_with_requests_left_is_no_rate_limit() {
    let (result, _, _) = run(&[(&api(), FORBIDDEN)]);
    let text = result.unwrap_err().to_string();
    assert!(!text.contains("rate limit"), "{text}");
    assert!(
        text.contains("HTTP 403") && text.contains("--to vX.Y.Z"),
        "{text}"
    );
}

#[test]
fn no_redirect_falls_back_to_the_api() {
    let (result, asked, diag) = run(&[(&web(), NOT_FOUND), (&api(), API_OK)]);
    assert_eq!(result.unwrap(), "v0.1.14");
    assert_eq!(asked, [web(), api()]);
    assert!(
        diag.contains("note: the release page gave no release tag (HTTP 404)"),
        "{diag}"
    );
}

#[test]
fn no_release_and_a_failed_api_connection_name_to() {
    let (result, _, _) = run(&[(&web(), NOT_FOUND), (&api(), NOT_FOUND)]);
    assert!(result.unwrap_err().to_string().contains("no release"));
    let (result, _, _) = run(&[]);
    let text = result.unwrap_err().to_string();
    assert!(
        text.starts_with("connection failed:") && text.contains("--to vX.Y.Z"),
        "{text}"
    );
}

#[test]
fn only_a_valid_tag_of_this_repository_counts() {
    let sources = Sources::github().unwrap();
    let redirect = |status, location: &str| Answer {
        status,
        location: Some(location.into()),
        ..Answer::default()
    };
    let base = "https://github.com/NeoTech/agent-swarm/releases";
    assert_eq!(
        tag_from_redirect(&sources, &redirect(301, &format!("{base}/tag/v1.2.3"))),
        Some("v1.2.3".into())
    );
    for (status, location) in [
        (200, format!("{base}/tag/v1.2.3")),
        (302, format!("{base}/tag/v1.2.3-rc.1")),
        (302, format!("{base}/tag/v1.2.3/../x")),
        (302, base.to_string()),
        (302, format!("{base}/tag/")),
        (
            302,
            "https://github.com/Other/repo/releases/tag/v9.9.9".into(),
        ),
        (
            302,
            "https://example.com/NeoTech/agent-swarm/releases/tag/v1.2.3".into(),
        ),
    ] {
        assert_eq!(
            tag_from_redirect(&sources, &redirect(status, &location)),
            None,
            "{location}"
        );
    }
    let bad_tag = Answer {
        status: 200,
        body: "{\"tag_name\":\"v1.2.3/../x\"}".into(),
        ..Answer::default()
    };
    assert!(tag_from_api(&bad_tag, NOW).is_err());
}

/// One loopback server that sends one recorded answer and closes. It waits for
/// its client until this value is dropped, not for a fixed time: the first
/// start of PowerShell on a Windows runner can take more than 10 s (issue #575).
struct Server {
    base: String,
    client_can_connect: Arc<()>,
    thread: std::thread::JoinHandle<bool>,
}

impl Server {
    fn start(raw: &'static str) -> Self {
        Self::start_at(move |_| raw.to_string())
    }

    /// `start` with an answer that can name the address of the server.
    fn start_at(make: impl FnOnce(&str) -> String) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let raw = make(&base);
        let client_can_connect = Arc::new(());
        let client = Arc::downgrade(&client_can_connect);
        let thread = std::thread::spawn(move || {
            let ended = || client.strong_count() == 0;
            let Some(mut stream) = crate::test_accept::accept_until(&listener, ended) else {
                return false;
            };
            let mut request = Vec::new();
            let mut byte = [0];
            while !request.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            stream.write_all(raw.as_bytes()).unwrap();
            true
        });
        Self {
            base,
            client_can_connect,
            thread,
        }
    }

    /// Stop the server after its client ended. True when it sent its answer.
    fn answered(self) -> bool {
        drop(self.client_can_connect);
        self.thread.join().unwrap()
    }
}

/// The wait for a client has no clock: it ends only with a client or when no
/// client comes any more (issue #575).
#[test]
fn a_server_waits_until_its_client_connects_or_ends() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (mut polls, mut late) = (0, None);
    let stream = crate::test_accept::accept_until(&listener, || {
        polls += 1;
        if polls == 3 {
            late = Some(std::net::TcpStream::connect(address).unwrap());
        }
        false
    });
    assert!(late.is_some());
    // A client that connects and sends no full request cannot hang the test.
    let timeout = stream.expect("a client connected").read_timeout().unwrap();
    assert_eq!(timeout, Some(crate::test_accept::LIMIT));
    assert!(crate::test_accept::accept_until(&listener, || true).is_none());

    let server = Server::start(API_OK);
    assert!(!server.answered(), "no client connected");
}

/// The real request reads the same fields from the wire: it follows no
/// redirect and turns no status into a transport error.
#[test]
fn the_wire_answers_match_the_recorded_answers() {
    for raw in [REDIRECT, RATE_LIMITED, TOO_MANY, API_OK, NOT_FOUND] {
        let server = Server::start(raw);
        let url = format!("{}/NeoTech/agent-swarm/releases/latest", server.base);
        assert_eq!(fetch(&url).unwrap(), recorded(raw), "{raw}");
        assert!(server.answered());
    }
}

/// The Get-LatestTag function of scripts/install.ps1 against the same recorded
/// answers on loopback servers. Only Windows has powershell.exe.
#[cfg(windows)]
#[test]
fn the_windows_installer_reads_the_same_recorded_answers() {
    let script = include_str!("../../scripts/install.ps1");
    let start = script.find("$repository = ").unwrap();
    let end = script.find("# END Get-LatestTag").unwrap();
    let function = &script[start..end];
    let count = std::cell::Cell::new(0);
    let run = |page: &str, api: &str| {
        count.set(count.get() + 1);
        let dir = std::env::temp_dir().join(format!(
            "coor-454-ps-{}-{}",
            std::process::id(),
            count.get()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("latest.ps1");
        let text = format!(
            "$ErrorActionPreference = 'Stop'\n{function}\ntry {{ Write-Output (Get-LatestTag -Page '{page}' -Api '{api}') }} catch {{ [Console]::Error.WriteLine($_.Exception.Message); exit 1 }}\n"
        );
        std::fs::write(&file, text).unwrap();
        let output = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(&file)
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).trim().to_string(),
            String::from_utf8_lossy(&output.stderr).to_string(),
        )
    };
    let releases = "/NeoTech/agent-swarm/releases/";
    // Port 9 has no server: the API must not be asked after a good redirect.
    let page = Server::start_at(move |base| {
        format!("HTTP/1.1 302 Found\r\nLocation: {base}{releases}tag/v0.1.14\r\nConnection: close\r\n\r\n")
    });
    let (ok, out, err) = run(
        &format!("{}{releases}", page.base),
        "http://127.0.0.1:9/latest",
    );
    assert!(ok && out == "v0.1.14", "{out} {err}");
    assert!(page.answered());

    let run_both = |page: Server, api: Server| {
        let result = run(
            &format!("{}{releases}", page.base),
            &format!("{}/latest", api.base),
        );
        assert!(page.answered() && api.answered(), "{result:?}");
        result
    };
    let (ok, out, err) = run_both(Server::start(NOT_FOUND), Server::start(API_OK));
    assert!(ok && out == "v0.1.14", "{out} {err}");
    assert!(
        err.contains("Note: the release page gave no release tag (HTTP 404)"),
        "{err}"
    );

    let (ok, _, err) = run_both(Server::start(NOT_FOUND), Server::start(RATE_LIMITED));
    assert!(!ok, "{err}");
    assert!(err.contains("rate limit is reached (HTTP 403"), "{err}");
    assert!(err.contains("It resets at 2026-12-12T21:24:00Z."), "{err}");
    assert!(err.contains("coor self-update --to vX.Y.Z"), "{err}");
}
