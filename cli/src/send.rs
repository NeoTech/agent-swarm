//! `coor send`: post one message with a retry key; behaviour from NeoTech/agent-swarm#3 and docs/protocol.md (sections 4 and 6).

use std::io::Write;
use std::time::Duration;

use crate::credentials::Token;
use crate::error::CoorError;
use crate::http::Client;
use crate::message;
use crate::settings::Settings;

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
}

impl SendOptions {
    /// The options of the command line: three attempts.
    pub fn new(to: &str, message: &str) -> SendOptions {
        SendOptions {
            to: to.to_string(),
            message: message.to_string(),
            attempts: 3,
            retry_wait: Duration::from_millis(500),
        }
    }
}

/// Check the address and the body before any network call.
pub fn check(options: &SendOptions) -> Result<(), CoorError> {
    if !message::is_address(&options.to) {
        return Err(CoorError::Usage(
            "bad --to address: use all, group:<name> or an agent id".into(),
        ));
    }
    message::check_body(&options.message).map_err(|reason| CoorError::Usage(reason.into()))
}

/// Send the message. On success the stored message goes to `out` as one
/// line of JSON with its `seq`. `Ok` means: the broker has the message in
/// its log.
pub fn run(
    settings: &Settings,
    token: &Token,
    options: &SendOptions,
    out: &mut dyn Write,
) -> Result<(), CoorError> {
    check(options)?;
    let nonce = message::new_nonce().map_err(CoorError::Io)?;
    let client = Client::new(&settings.endpoint, &settings.channel, token);
    let mut wait = options.retry_wait;
    let mut attempt = 1;
    let stored = loop {
        let result = client
            .post_message(&options.to, &options.message, &nonce)
            .and_then(|stored| match message::seq_of(&stored) {
                Some(_) => Ok(stored),
                None => Err(CoorError::Protocol(
                    "the answer does not have the 'seq' of the stored message".into(),
                )),
            });
        match result {
            Ok(stored) => break stored,
            Err(err) if err.is_transient() && attempt < options.attempts => {
                std::thread::sleep(wait);
                wait *= 2;
                attempt += 1;
            }
            Err(err) => return Err(err),
        }
    };
    writeln!(out, "{stored}")
        .and_then(|()| out.flush())
        .map_err(|err| CoorError::Io(format!("cannot write to stdout: {err}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_input_is_a_usage_error_before_any_network_call() {
        let bad_to = SendOptions::new("Everyone!", "hello");
        assert_eq!(check(&bad_to).unwrap_err().exit_code(), 2);
        let empty = SendOptions::new("all", "");
        assert_eq!(check(&empty).unwrap_err().exit_code(), 2);
        let long = SendOptions::new("all", &"x".repeat(message::MAX_BODY_BYTES + 1));
        assert!(check(&long).is_err());
        assert!(check(&SendOptions::new("group:worker", "hello")).is_ok());
    }
}
