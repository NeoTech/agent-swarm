//! The end of a console session (NeoTech/agent-swarm#154, #313): say why, and keep the unsent draft in the private outbox (docs/console.md).

use crate::credentials::Token;
use crate::error::CoorError;
use crate::outbox::Outbox;
use crate::settings::Settings;

/// The draft of the send field when the console stops.
pub(super) struct Draft {
    pub target: String,
    pub body: String,
    pub nonce: Option<String>,
}

/// True for a refusal that ends the session: the token is revoked, expired or no longer permitted.
/// A suspended session (#303) does not end: see [`suspended`].
pub(super) fn ends_session(err: &CoorError) -> bool {
    matches!(
        err,
        CoorError::Refused {
            status: 401 | 403,
            ..
        }
    ) && suspended(err).is_none()
}

/// The broker code of a refusal for a suspended console session (NeoTech/agent-swarm#303).
const SUSPENDED: &str = "session_suspended";

/// The broker text of a refusal for a suspended session, or None for a different error.
/// It starts with "session suspended: <reason>." and says what to do; the session stays.
pub(super) fn suspended(err: &CoorError) -> Option<&str> {
    match err {
        CoorError::Refused {
            status: 403,
            code,
            message,
        } if code == SUSPENDED => Some(message.trim_end()),
        _ => None,
    }
}

/// The status line of the running console while the session is suspended.
pub(super) fn suspended_status(text: &str) -> String {
    format!("{text} The console tries again every 30 seconds.")
}

/// Keep an unsent draft as a `.refused` outbox entry: a later session never
/// sends it again by itself, and the text stays for manual recovery.
/// Returns true when the draft is in the outbox.
fn keep(settings: &Settings, token: &Token, draft: &Draft) -> Result<bool, CoorError> {
    if draft.body.trim().is_empty() {
        return Ok(false);
    }
    // A secret goes to disk only in the credentials file.
    let secret = |text: &str| crate::message::contains_token(text) || token.scrub(text) != text;
    if secret(&draft.target) || secret(&draft.body) {
        return Err(CoorError::Usage(
            "the draft holds a token, so it is not written to disk".into(),
        ));
    }
    let nonce = match &draft.nonce {
        Some(nonce) => nonce.clone(),
        None => crate::message::new_nonce().map_err(CoorError::Io)?,
    };
    let queue = Outbox::open(settings, token)?;
    // A send that the broker refused is already a `.refused` entry with this nonce.
    if queue.is_refused(&nonce) {
        return Ok(true);
    }
    // A console message rings the bell without the notify flag.
    queue.save(&draft.target, &draft.body, &nonce, false)?;
    queue.refuse(&nonce)?;
    Ok(true)
}

/// Keep the draft and say where it is. `None` means there was no draft.
pub(super) fn keep_note(
    settings: &Settings,
    token: &Token,
    draft: &Draft,
) -> Result<Option<String>, CoorError> {
    Ok(keep(settings, token, draft)?.then(|| {
        format!(
            "The unsent message is kept in {} (a .refused file) for manual recovery.",
            settings.home.join("outbox").display()
        )
    }))
}

/// The error that `coor console` gives when the broker ends the session.
/// The text starts with "session ended: <reason>" and never holds the token.
pub(super) fn session_ended(
    err: CoorError,
    settings: &Settings,
    token: &Token,
    draft: &Draft,
) -> CoorError {
    if let Some(text) = suspended(&err) {
        // A suspended session is not ended: the draft stays in the console, and no `.refused` entry is made.
        return CoorError::Config(format!(
            "{}. The session is kept: run 'coor console' again after that.",
            token.scrub(text).trim_end_matches('.')
        ));
    }
    let CoorError::Refused {
        status, message, ..
    } = &err
    else {
        return err;
    };
    if !ends_session(&err) {
        return err;
    }
    let reason = token.scrub(message);
    let reason = reason.strip_prefix("session ended: ").unwrap_or(&reason);
    let reason = if *status == 403 {
        format!("access refused ({reason})")
    } else {
        reason.to_string()
    };
    let kept = match keep_note(settings, token, draft) {
        Ok(Some(note)) => format!(" {note}"),
        Ok(None) => String::new(),
        Err(err) => format!(" The unsent message could not be kept: {err}."),
    };
    CoorError::Config(format!(
        "session ended: {reason}. Sign in again with 'coor login --console'.{kept}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::Channel;
    use crate::endpoint::Endpoint;

    fn settings(name: &str) -> Settings {
        let home = std::env::temp_dir().join(format!("coor-ended-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        crate::cursor::create_private_dir(&home).unwrap();
        Settings {
            home,
            endpoint: Endpoint::parse("https://coor.example.workers.dev/").unwrap(),
            channel: Channel::parse("example/repo").unwrap(),
            agent_id: None,
            groups: vec![],
        }
    }

    fn token() -> Token {
        Token::new("coor1.0123456789abcdef.AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA").unwrap()
    }

    fn refused(message: &str) -> CoorError {
        CoorError::Refused {
            status: 401,
            code: "unauthorized".into(),
            message: message.into(),
        }
    }

    fn kept_files(settings: &Settings) -> Vec<String> {
        std::fs::read_dir(settings.home.join("outbox"))
            .map(|dir| {
                dir.filter_map(|item| item.ok())
                    .map(|item| item.path())
                    .filter(|path| path.extension().is_some_and(|ext| ext == "refused"))
                    .map(|path| std::fs::read_to_string(path).unwrap())
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn an_ended_session_says_why_and_keeps_the_unsent_draft() {
        let settings = settings("draft");
        let draft = Draft {
            target: "worker-one".into(),
            body: "please stop after this PR".into(),
            nonce: None,
        };
        let err = session_ended(
            refused("session ended: revoked by admin secret: laptop lost"),
            &settings,
            &token(),
            &draft,
        );
        let text = err.to_string();
        assert!(
            text.starts_with("session ended: revoked by admin secret: laptop lost."),
            "{text}"
        );
        assert!(text.contains("coor login --console") && text.contains(".refused"));
        assert!(!text.contains("AAAAAAAA"), "the token is never in the text");
        let kept = kept_files(&settings);
        assert_eq!(kept.len(), 1);
        assert!(kept[0].contains("please stop after this PR") && kept[0].contains("worker-one"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for item in std::fs::read_dir(settings.home.join("outbox")).unwrap() {
                let mode = item.unwrap().metadata().unwrap().permissions().mode();
                assert_eq!(mode & 0o077, 0, "outbox files are private");
            }
        }
        std::fs::remove_dir_all(&settings.home).unwrap();
    }

    #[test]
    fn a_refused_send_is_kept_once_and_an_empty_draft_writes_nothing() {
        let settings = settings("sent");
        let queue = Outbox::open(&settings, &token()).unwrap();
        let nonce = crate::message::new_nonce().unwrap();
        queue.save("all", "kept text", &nonce, false).unwrap();
        queue.refuse(&nonce).unwrap();
        drop(queue);
        let draft = Draft {
            target: "all".into(),
            body: "kept text".into(),
            nonce: Some(nonce),
        };
        let text = session_ended(
            refused("session ended: no request for 30 days"),
            &settings,
            &token(),
            &draft,
        )
        .to_string();
        assert!(
            text.starts_with("session ended: no request for 30 days."),
            "{text}"
        );
        assert_eq!(kept_files(&settings).len(), 1);
        let empty = Draft {
            target: String::new(),
            body: " ".into(),
            nonce: None,
        };
        let text =
            session_ended(refused("the token is revoked"), &settings, &token(), &empty).to_string();
        assert_eq!(
            text,
            "session ended: the token is revoked. Sign in again with 'coor login --console'."
        );
        assert_eq!(kept_files(&settings).len(), 1);
        std::fs::remove_dir_all(&settings.home).unwrap();
    }

    fn suspension() -> CoorError {
        CoorError::Refused {
            status: 403,
            code: "session_suspended".into(),
            message: "session suspended: GitHub reports no access to the repository. Ask a repository admin to give back the access: the session resumes after the next good GitHub check, with no new sign-in.".into(),
        }
    }

    #[test]
    fn a_suspended_session_does_not_end_and_says_why_and_what_to_do() {
        let err = suspension();
        assert!(!ends_session(&err), "a suspension keeps the console open");
        let text = suspended(&err).map(suspended_status).unwrap();
        assert!(
            text.starts_with("session suspended: GitHub reports no access to the repository."),
            "{text}"
        );
        assert!(text.contains("Ask a repository admin") && text.contains("every 30 seconds"));
        // A different 403 still ends the session; a suspension code with another status is not a suspension.
        let other = CoorError::Refused {
            status: 403,
            code: "forbidden".into(),
            message: "x".into(),
        };
        assert!(ends_session(&other) && suspended(&other).is_none());
        let wrong = CoorError::Refused {
            status: 401,
            code: "session_suspended".into(),
            message: "x".into(),
        };
        assert!(ends_session(&wrong) && suspended(&wrong).is_none());
    }

    #[test]
    fn a_suspension_at_start_keeps_the_session_and_writes_no_outbox_entry() {
        let settings = settings("suspended");
        let draft = Draft {
            target: "all".into(),
            body: "text".into(),
            nonce: None,
        };
        let text = session_ended(suspension(), &settings, &token(), &draft).to_string();
        assert!(
            text.starts_with("session suspended: GitHub reports no access to the repository."),
            "{text}"
        );
        assert!(text.ends_with("The session is kept: run 'coor console' again after that."));
        assert!(!text.contains("session ended"));
        assert!(kept_files(&settings).is_empty());
        std::fs::remove_dir_all(&settings.home).unwrap();
    }

    #[test]
    fn other_errors_pass_unchanged() {
        let settings = settings("other");
        let draft = Draft {
            target: "all".into(),
            body: "text".into(),
            nonce: None,
        };
        let err = CoorError::Transport("down".into());
        let text = session_ended(err, &settings, &token(), &draft).to_string();
        assert_eq!(text, "connection failed: down");
        assert!(kept_files(&settings).is_empty());
        std::fs::remove_dir_all(&settings.home).unwrap();
    }
}
