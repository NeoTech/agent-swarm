//! The console renews a replaced session from the credentials file (NeoTech/agent-swarm#382, docs/console.md).

use super::ended::ends_session;
use crate::credentials::Token;
use crate::error::CoorError;
use crate::settings::Settings;

/// The console tokens that ended in this run (NeoTech/agent-swarm#382). When the broker ends the
/// session, the file `credentials` is read again for each ended token, one time. A different
/// console token that did not end yet replaces it; the same token, or a token that ended before,
/// lets the console stop. A token that ended is never used again, so there is no loop.
#[derive(Default)]
pub(super) struct Renewal {
    ended: Vec<Token>,
}

impl Renewal {
    /// The token to continue with after `err` ended the session of `token`, or None to stop.
    /// An unreadable file gives None: the console stops with the broker reason.
    pub(super) fn next(
        &mut self,
        settings: &Settings,
        token: &Token,
        err: &CoorError,
    ) -> Option<Token> {
        if !ends_session(err) {
            return None;
        }
        if !self.ended.contains(token) {
            self.ended.push(token.clone());
        }
        let fresh = crate::credentials::load_console(&settings.home, &settings.channel).ok()?;
        (!self.ended.contains(&fresh)).then_some(fresh)
    }
}

/// The error without the token in its text, for an error that leaves the worker thread.
pub(super) fn scrubbed(err: CoorError, token: &Token) -> CoorError {
    match err {
        CoorError::Refused {
            status,
            code,
            message,
        } => CoorError::Refused {
            status,
            code: token.scrub(&code),
            message: token.scrub(&message),
        },
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::Channel;
    use crate::endpoint::Endpoint;

    fn settings(name: &str) -> Settings {
        let home = std::env::temp_dir().join(format!("coor-renew-{name}-{}", std::process::id()));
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

    fn suspension() -> CoorError {
        CoorError::Refused {
            status: 403,
            code: "session_suspended".into(),
            message: "session suspended: x.".into(),
        }
    }

    fn token_b() -> Token {
        Token::new("coor1.fedcba9876543210.BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB").unwrap()
    }

    #[test]
    fn a_new_console_token_in_the_file_continues_and_the_same_token_stops() {
        let settings = settings("renew");
        let ended = refused(
            "session ended: revoked by github:me: replaced by a new sign-in of the same account",
        );
        let mut renewal = Renewal::default();
        // The file holds the ended token: stop.
        crate::credentials::store_console(&settings.home, &settings.channel, &token()).unwrap();
        assert!(renewal.next(&settings, &token(), &ended).is_none());
        // A new sign-in wrote a different token: continue with it.
        crate::credentials::store_console(&settings.home, &settings.channel, &token_b()).unwrap();
        assert!(renewal.next(&settings, &token(), &ended) == Some(token_b()));
        // The new token ends too and the file did not change: stop. No loop back to the first token.
        assert!(renewal.next(&settings, &token_b(), &ended).is_none());
        crate::credentials::store_console(&settings.home, &settings.channel, &token()).unwrap();
        assert!(renewal.next(&settings, &token_b(), &ended).is_none());
        std::fs::remove_dir_all(&settings.home).unwrap();
    }

    #[test]
    fn a_renewal_ignores_an_error_that_does_not_end_the_session_and_a_missing_file() {
        let settings = settings("renew-none");
        let mut renewal = Renewal::default();
        assert!(renewal.next(&settings, &token(), &suspension()).is_none());
        assert!(renewal
            .next(&settings, &token(), &CoorError::Transport("down".into()))
            .is_none());
        // No credentials file: the console stops with the broker reason.
        assert!(renewal
            .next(&settings, &token(), &refused("revoked"))
            .is_none());
        std::fs::remove_dir_all(&settings.home).unwrap();
    }

    #[test]
    fn an_error_that_leaves_the_worker_holds_no_token() {
        let err = refused(&format!(
            "revoked {}",
            token_b().authorization().trim_start_matches("Bearer ")
        ));
        let text = format!("{:?}", scrubbed(err, &token_b()));
        assert!(
            !text.contains("BBBBBBBB") && text.contains("<token>"),
            "{text}"
        );
    }
}
