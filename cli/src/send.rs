//! `coor send`: post one message with a retry key; behaviour from NeoTech/agent-swarm#3 and docs/protocol.md (sections 4 and 6).

use std::io::Write;
use std::time::Duration;

use crate::credentials::Token;
use crate::error::CoorError;
use crate::http::{self, Client};
use crate::message;
use crate::settings::Settings;

/// The body word of a direct message (`coor send --direct`, NeoTech/agent-swarm#446):
/// `coor wrap` of the receiver types such a message as it is.
pub const DIRECT_WORD: &str = "DIRECT ";

/// What `coor send` does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendOptions {
    /// The address: `all`, `group:<name>` or an agent id.
    pub to: String,
    pub message: String,
    /// The number of attempts. Each attempt has the same retry key, so the
    /// broker stores the message one time.
    pub attempts: u32,
    /// The wait before the second attempt. Each later wait is two times longer.
    pub retry_wait: Duration,
    /// The retry key of the caller (`--nonce`). `None` makes a new one. A
    /// caller gives the key of a send that failed, to send that message
    /// again with no duplicate.
    pub nonce: Option<String>,
    /// `--notify`: the console bell counts the message (NeoTech/agent-swarm#228).
    pub notify: bool,
}

impl SendOptions {
    /// The options of the command line: three attempts.
    pub fn new(to: &str, message: &str) -> SendOptions {
        SendOptions {
            to: to.to_string(),
            message: message.to_string(),
            attempts: 3,
            retry_wait: Duration::from_millis(500),
            nonce: None,
            notify: false,
        }
    }
}

/// Check the address, the retry key and the body before any network call.
pub fn check(options: &SendOptions) -> Result<(), CoorError> {
    if options
        .nonce
        .as_deref()
        .is_some_and(|nonce| !message::is_nonce(nonce))
    {
        return Err(CoorError::Usage(
            "bad --nonce: use 8 to 64 characters of A-Z a-z 0-9 _ -".into(),
        ));
    }
    if !message::is_address(&options.to) {
        return Err(CoorError::Usage(
            "bad --to address: use all, group:<name> or an agent id".into(),
        ));
    }
    message::check_body(&options.message).map_err(|reason| CoorError::Usage(reason.into()))
}

/// Send the message. On success the stored message goes to `out` as one
/// line of JSON with its `seq`. `Ok` means: the broker has the message in
/// its log. After a failure that leaves the result unknown (no answer, a
/// broker error), the error is `CoorError::Unconfirmed` with the retry key:
/// the caller sends again with that key and gets no duplicate.
pub fn run(
    settings: &Settings,
    token: &Token,
    options: &SendOptions,
    out: &mut dyn Write,
) -> Result<(), CoorError> {
    check(options)?;
    if token.scrub(&options.message) != options.message {
        return Err(CoorError::Usage(
            "a message must not contain the caller credential".into(),
        ));
    }
    let nonce = match &options.nonce {
        Some(nonce) => nonce.clone(),
        None => message::new_nonce().map_err(CoorError::Io)?,
    };
    let queue = crate::outbox::Outbox::open(settings, token)?;
    queue.save(&options.to, &options.message, &nonce, options.notify)?;
    let entry = queue
        .entries()?
        .into_iter()
        .find(|p| p.nonce == nonce)
        .ok_or_else(|| CoorError::Io("the pending message is missing".into()))?;
    crate::outbox::Outbox::check_age(&entry, crate::outbox::now_ms()?)?;
    // True after an attempt whose result is not known: the broker can
    // have the message in its log.
    let mut unknown = false;
    let client = Client::new(&settings.endpoint, &settings.channel, token);
    let mut wait = options.retry_wait;
    let mut attempt = 1;
    let stored = loop {
        let health = http::compatible_health(&settings.endpoint);
        let may_have_posted = health.is_ok();
        let result = health.and_then(|_| {
            let stored =
                client.post_message(&options.to, &options.message, &nonce, options.notify)?;
            if message::seq_of(&stored).is_none() {
                return Err(CoorError::Protocol(
                    "the answer does not have the 'seq' of the stored message".into(),
                ));
            }
            Ok(stored)
        });
        match result {
            Ok(stored) => break stored,
            Err(err) if err.is_transient() && attempt < options.attempts => {
                unknown |= may_have_posted;
                std::thread::sleep(wait);
                wait *= 2;
                attempt += 1;
            }
            Err(err) if unknown || (may_have_posted && err.is_transient()) => {
                return Err(CoorError::Unconfirmed {
                    nonce,
                    cause: err.to_string(),
                })
            }
            Err(err) => {
                if matches!(err, CoorError::Refused { .. }) && !err.is_transient() {
                    queue.refuse(&nonce)?;
                }
                return Err(err);
            }
        }
    };
    // A retry key of the caller can be the key of a different message. Then
    // the broker answers with that message and does not store this one.
    let same = |key: &str, sent: &str| stored.get(key).and_then(|v| v.as_str()) == Some(sent);
    let same_notify =
        (stored.get("notify").and_then(|v| v.as_bool()) == Some(true)) == options.notify;
    if options.nonce.is_some()
        && !(same("to", &options.to) && same("body", &options.message) && same_notify)
    {
        let err = CoorError::Usage(
            "the broker has a different message with this --nonce and did not store this one; use the key only for the message that it came from".into(),
        );
        queue.refuse(&nonce)?;
        return Err(err);
    }
    if let Err(err) = crate::outbox::confirm(
        &stored,
        &options.to,
        &options.message,
        &nonce,
        options.notify,
    ) {
        queue.refuse(&nonce)?;
        return Err(err);
    }
    queue.remove(&nonce)?;
    drop(queue);
    if let Some(note) = unmarked_note(&stored) {
        eprintln!("coor send: note: {note}");
    }
    writeln!(out, "{stored}")
        .and_then(|()| out.flush())
        .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))?;
    if let Err(err) = crate::outbox::flush(settings, token, &mut std::io::sink()) {
        eprintln!("coor: pending sends remain: {err}");
    }
    Ok(())
}

/// A note for a text FREEZE or UNFREEZE that the broker stored with no
/// freeze mark: a broker from before NeoTech/agent-swarm#523 does not check
/// the role of the sender, so the agents do not treat the word as a FREEZE.
fn unmarked_note(stored: &serde_json::Value) -> Option<String> {
    if stored["kind"] != "msg" || stored["may_freeze"] == true {
        return None;
    }
    let effect = match crate::status::first_word(stored["body"].as_str()?)? {
        "FREEZE" => "agent loops read it as HOLD all, which ends after 4 hours",
        "UNFREEZE" => "it ends only the stops of your own agent id",
        _ => return None,
    };
    Some(format!(
        "the broker did not mark this message, so {effect}; update the broker"
    ))
}

/// After `coor send --direct` (#463): a note on `diag` when the receiver has no `coor wrap`
/// stream, so it gets the line only in its log. The message is already sent; a failure here
/// is also only a note.
pub fn direct_note(settings: &Settings, token: &Token, to: &str, diag: &mut dyn Write) {
    let client = Client::new(&settings.endpoint, &settings.channel, token);
    let note = match client.get_json("presence") {
        Ok(presence) => crate::client_kind::direct_note(&presence, to),
        Err(err) => Some(format!(
            "cannot check for a coor wrap stream of {to}: {}",
            token.scrub(&err.to_string())
        )),
    };
    if let Some(note) = note {
        // A failed write to stderr does not change the result of the send.
        let _ = writeln!(diag, "coor send: note: {note}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_freeze_word_with_no_freeze_mark_has_a_note() {
        let stored = |body: &str| serde_json::json!({"kind": "msg", "body": body});
        let freeze = unmarked_note(&stored("FREEZE: now"));
        assert!(freeze.is_some_and(|note| note.contains("HOLD all")));
        let end = unmarked_note(&stored("UNFREEZE"));
        assert!(end.is_some_and(|note| note.contains("own agent id")));
        assert_eq!(unmarked_note(&stored("HOLD all")), None);
        let mut marked = stored("FREEZE");
        marked["may_freeze"] = true.into();
        assert_eq!(unmarked_note(&marked), None);
    }

    #[test]
    fn bad_input_is_a_usage_error_before_any_network_call() {
        let bad_to = SendOptions::new("Everyone!", "hello");
        assert_eq!(check(&bad_to).unwrap_err().exit_code(), 2);
        let empty = SendOptions::new("all", "");
        assert_eq!(check(&empty).unwrap_err().exit_code(), 2);
        let long = SendOptions::new("all", &"x".repeat(message::MAX_BODY_BYTES + 1));
        assert!(check(&long).is_err());
        assert!(check(&SendOptions::new("group:worker", "hello")).is_ok());
        let mut keyed = SendOptions::new("all", "hello");
        keyed.nonce = Some("short".into());
        assert_eq!(check(&keyed).unwrap_err().exit_code(), 2);
        keyed.nonce = Some("retry-key_0001".into());
        assert!(check(&keyed).is_ok());
    }
}
