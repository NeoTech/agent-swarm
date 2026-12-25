//! The console renews a replaced session from the credentials file (NeoTech/agent-swarm#382, docs/console.md).

use super::ended::ends_session;
use crate::credentials::Token;
use crate::error::CoorError;
use crate::send::SendOptions;
use crate::settings::Settings;
use std::sync::{Arc, Mutex};

/// The console token now in use. The worker writes it after a renewal; the main thread reads it
/// for the kept draft and the end note, so both use the outbox of the token that really ended.
pub(super) type Live = Arc<Mutex<Token>>;

pub(super) fn live_token(live: &Live) -> Token {
    live.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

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
        let fresh =
            crate::credentials::load_console(&settings.home, &settings.channel, &settings.endpoint)
                .ok()?;
        (!self.ended.contains(&fresh)).then_some(fresh)
    }
}

/// Send with renewal. One retry key serves all attempts, so the broker stores the message once.
/// After a renewed send succeeds, the `.refused` entries of the ended tokens are removed: the
/// broker has the message, and a manual recovery of the entry would post it again.
/// `token` and `live` hold the token in use when the function returns.
pub(super) fn send_renewing(
    settings: &Settings,
    token: &mut Token,
    live: &Live,
    renewal: &mut Renewal,
    options: &SendOptions,
    mut run: impl FnMut(&Token, &SendOptions) -> Result<(), CoorError>,
) -> Result<(), CoorError> {
    let mut options = options.clone();
    let nonce = match &options.nonce {
        Some(nonce) => nonce.clone(),
        None => crate::message::new_nonce().map_err(CoorError::Io)?,
    };
    options.nonce = Some(nonce.clone());
    let mut old = Vec::new();
    let mut result = run(token, &options);
    while let Err(err) = &result {
        let Some(fresh) = renewal.next(settings, token, err) else {
            break;
        };
        old.push(std::mem::replace(token, fresh.clone()));
        *live.lock().unwrap_or_else(|e| e.into_inner()) = fresh;
        result = run(token, &options);
    }
    if result.is_ok() {
        for ended in &old {
            if let Ok(queue) = crate::outbox::Outbox::open(settings, ended) {
                if queue.is_refused(&nonce) {
                    let _ = queue.remove_refused(&nonce);
                }
            }
        }
    }
    result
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
        crate::credentials::store_console(
            &settings.home,
            &settings.channel,
            &settings.endpoint,
            &token(),
        )
        .unwrap();
        assert!(renewal.next(&settings, &token(), &ended).is_none());
        // A new sign-in wrote a different token: continue with it.
        crate::credentials::store_console(
            &settings.home,
            &settings.channel,
            &settings.endpoint,
            &token_b(),
        )
        .unwrap();
        assert!(renewal.next(&settings, &token(), &ended) == Some(token_b()));
        // The new token ends too and the file did not change: stop. No loop back to the first token.
        assert!(renewal.next(&settings, &token_b(), &ended).is_none());
        crate::credentials::store_console(
            &settings.home,
            &settings.channel,
            &settings.endpoint,
            &token(),
        )
        .unwrap();
        assert!(renewal.next(&settings, &token_b(), &ended).is_none());
        std::fs::remove_dir_all(&settings.home).unwrap();
    }

    #[test]
    fn a_renewal_ignores_an_error_that_does_not_end_the_session_and_a_missing_file() {
        let settings = settings("renew-none");
        let mut renewal = Renewal::default();
        // A different token waits in the file: only the gate keeps these errors from using it.
        crate::credentials::store_console(
            &settings.home,
            &settings.channel,
            &settings.endpoint,
            &token_b(),
        )
        .unwrap();
        assert!(renewal.next(&settings, &token(), &suspension()).is_none());
        assert!(renewal
            .next(&settings, &token(), &CoorError::Transport("down".into()))
            .is_none());
        // The gate did not mark the live token as ended: the file token is not a repeat.
        assert!(renewal.ended.is_empty());
        // No credentials file: the console stops with the broker reason.
        std::fs::remove_file(settings.home.join("credentials")).unwrap();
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

    fn ended_error() -> CoorError {
        refused("session ended: revoked by github:me: replaced by a new sign-in")
    }

    fn live(token: Token) -> Live {
        Arc::new(Mutex::new(token))
    }

    fn options() -> SendOptions {
        SendOptions::new("all", "hello")
    }

    #[test]
    fn a_retried_send_keeps_one_retry_key_and_leaves_no_refused_entry() {
        let settings = settings("retry");
        crate::credentials::store_console(
            &settings.home,
            &settings.channel,
            &settings.endpoint,
            &token_b(),
        )
        .unwrap();
        let (mut current, shared) = (token(), live(token()));
        let mut nonces = Vec::new();
        let result = send_renewing(
            &settings,
            &mut current,
            &shared,
            &mut Renewal::default(),
            &options(),
            |used, options| {
                let nonce = options.nonce.clone().unwrap();
                nonces.push(nonce.clone());
                if *used == token() {
                    // The refused send of `send::run`: a `.refused` entry stays.
                    let queue = crate::outbox::Outbox::open(&settings, used).unwrap();
                    queue.save("all", "hello", &nonce, false).unwrap();
                    queue.refuse(&nonce).unwrap();
                    return Err(ended_error());
                }
                Ok(())
            },
        );
        assert!(result.is_ok());
        assert_eq!(nonces.len(), 2);
        assert_eq!(nonces[0], nonces[1]);
        let old = crate::outbox::Outbox::open(&settings, &token()).unwrap();
        assert!(!old.is_refused(&nonces[0]));
        assert!(current == token_b() && live_token(&shared) == token_b());
        std::fs::remove_dir_all(&settings.home).unwrap();
    }

    #[test]
    fn after_a_renewal_the_kept_draft_uses_the_outbox_of_the_new_token() {
        let settings = settings("kept");
        crate::credentials::store_console(
            &settings.home,
            &settings.channel,
            &settings.endpoint,
            &token_b(),
        )
        .unwrap();
        let (mut current, shared) = (token(), live(token()));
        let mut options = options();
        options.nonce = Some("nonce-0001".into());
        // Token A ends, then token B ends too, and the file does not change: the send fails.
        let result = send_renewing(
            &settings,
            &mut current,
            &shared,
            &mut Renewal::default(),
            &options,
            |used, options| {
                let nonce = options.nonce.clone().unwrap();
                let queue = crate::outbox::Outbox::open(&settings, used).unwrap();
                queue.save("all", "hello", &nonce, false).unwrap();
                queue.refuse(&nonce).unwrap();
                Err(ended_error())
            },
        );
        assert!(result.is_err());
        assert!(live_token(&shared) == token_b());
        let draft = super::super::ended::Draft {
            target: "all".into(),
            body: "hello".into(),
            nonce: Some("nonce-0001".into()),
        };
        super::super::ended::keep_note(&settings, &live_token(&shared), &draft).unwrap();
        // The entry of token B is found: no second copy under token A.
        let old = crate::outbox::Outbox::open(&settings, &token()).unwrap();
        let new = crate::outbox::Outbox::open(&settings, &token_b()).unwrap();
        assert!(new.is_refused("nonce-0001"));
        assert!(old.is_refused("nonce-0001"));
        let copies = std::fs::read_dir(settings.home.join("outbox"))
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.path().extension().is_some_and(|e| e == "refused"))
            .count();
        assert_eq!(copies, 2, "keep wrote a third entry");
        std::fs::remove_dir_all(&settings.home).unwrap();
    }
}
