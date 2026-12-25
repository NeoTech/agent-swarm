//! Error type and exit codes of the coor CLI; exit rule from NeoTech/agent-swarm#3 ("non-zero exit and one stderr line").

use std::fmt;

/// Exit code for a refused command line or a bad setting.
pub const EXIT_USAGE: u8 = 2;
/// Exit code for a failure at run time (network, broker, file).
pub const EXIT_FAILURE: u8 = 1;
/// Exit code of `coor lease` when the caller does not hold the lease: a
/// different agent holds the key, or the lease of the caller is gone.
pub const EXIT_NOT_HOLDER: u8 = 4;
/// Exit code of `coor next` when no issue is free. The broker and GitHub
/// answered: this is not a failure.
pub const EXIT_NO_WORK: u8 = 5;
/// Exit code when the broker does not list a feature that the command needs
/// (docs/protocol.md, section 12). The command was skipped: a loop can go on.
pub const EXIT_UNSUPPORTED: u8 = 3;

/// Each way a coor command can fail. No variant holds a secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoorError {
    /// The command line was refused.
    Usage(String),
    /// A setting, the credentials file or the Worker address is bad.
    Config(String),
    /// The broker answered with an error (docs/protocol.md, "Errors").
    Refused {
        status: u16,
        code: String,
        message: String,
    },
    /// The connection failed or dropped.
    Transport(String),
    /// A broker request failed before a complete response.
    BrokerUnreachable(String),
    /// The broker sent data that the protocol does not permit.
    Protocol(String),
    /// A local file or the output stream failed.
    Io(String),
    /// The caller does not hold the lease (docs/protocol.md, section 7).
    NotHolder(String),
    /// `coor next` found no free issue (docs/protocol.md, section 14).
    NoWork(String),
    /// The broker does not list a feature in `/health`, so the command was
    /// skipped (docs/protocol.md, section 12).
    Unsupported(String),
    /// The broker sent a message of a protocol that this build does not
    /// read. Only a newer coor can read it, so the monitor stops.
    Version(String),
    /// `coor send` got no answer that confirms the message. The broker can
    /// have it in the log. A send with the same `nonce` makes no duplicate.
    Unconfirmed { nonce: String, cause: String },
    /// A command of more than one message stopped after the first one.
    /// `done` says what is in the log now and what to do.
    HalfSent { done: String, cause: Box<CoorError> },
    /// An outside service other than the broker and Cloudflare (the GitHub
    /// release lookup) answered with an error. The text names the cause and
    /// what to do. It is not a connection failure (issue #454).
    Service(String),
    /// The Cloudflare API refused a call of `coor install`. `code` is the
    /// first error code of the answer (0 when the answer has none).
    Cloudflare {
        status: u16,
        code: u64,
        message: String,
    },
}

impl CoorError {
    /// The process exit code for this error.
    pub fn exit_code(&self) -> u8 {
        match self {
            CoorError::Usage(_) | CoorError::Config(_) => EXIT_USAGE,
            CoorError::NotHolder(_) => EXIT_NOT_HOLDER,
            CoorError::NoWork(_) => EXIT_NO_WORK,
            CoorError::Unsupported(_) => EXIT_UNSUPPORTED,
            CoorError::BrokerUnreachable(_) | CoorError::Unconfirmed { .. } => 6,
            CoorError::Refused {
                status: 502..=504, ..
            } => 6,
            CoorError::HalfSent { cause, .. } => cause.exit_code(),
            _ => EXIT_FAILURE,
        }
    }

    /// True when a later attempt can succeed (broker down, connection lost).
    pub fn is_transient(&self) -> bool {
        match self {
            CoorError::Transport(_) | CoorError::BrokerUnreachable(_) | CoorError::Protocol(_) => {
                true
            }
            CoorError::Refused { status, .. } => {
                *status == 429 || (*status >= 500 && *status != 501)
            }
            CoorError::Unconfirmed { .. } | CoorError::Service(_) => true,
            CoorError::Cloudflare { status, .. } => *status == 429 || *status >= 500,
            CoorError::Usage(_)
            | CoorError::Config(_)
            | CoorError::Io(_)
            | CoorError::Version(_)
            | CoorError::NotHolder(_)
            | CoorError::NoWork(_)
            | CoorError::Unsupported(_)
            // A repeat of the command would send the first message again.
            | CoorError::HalfSent { .. } => false,
        }
    }
}

impl fmt::Display for CoorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            CoorError::Usage(m)
            | CoorError::Config(m)
            | CoorError::Io(m)
            | CoorError::Version(m)
            | CoorError::NotHolder(m)
            | CoorError::NoWork(m)
            | CoorError::Service(m)
            | CoorError::Unsupported(m) => m.clone(),
            // The retry key comes first: the 300-character limit of the
            // line can cut the cause, but not the key.
            CoorError::Unconfirmed { nonce, cause } => format!(
                "the broker did not confirm the message, and it can be in the log; \
                 to send it again with no duplicate, add --nonce {nonce}; cause: {cause}"
            ),
            // What to do comes first: the limit of the line can cut the cause.
            CoorError::HalfSent { done, cause } => format!("{done}; cause: {cause}"),
            CoorError::Cloudflare {
                status,
                code,
                message,
            } => format!(
                "the Cloudflare API refused the call: HTTP {status}, code {code}: {message}"
            ),
            CoorError::Transport(m) | CoorError::BrokerUnreachable(m) => {
                format!("connection failed: {m}")
            }
            CoorError::Protocol(m) => format!("bad broker data: {m}"),
            CoorError::Refused {
                status,
                code,
                message,
            } => format!("the broker refused the request: HTTP {status} {code}: {message}"),
        };
        f.write_str(&one_line(&text))
    }
}

impl std::error::Error for CoorError {}

/// Make a text safe for one diagnostic line: no control character, at most
/// 300 characters.
pub fn one_line(text: &str) -> String {
    let mut out: String = text
        .chars()
        .map(|c| {
            if c.is_control() || crate::shown::is_hidden(c) {
                ' '
            } else {
                c
            }
        })
        .take(300)
        .collect();
    if text.chars().count() > 300 {
        out.push_str("...");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_and_retry_classes() {
        assert_eq!(CoorError::Usage("x".into()).exit_code(), 2);
        assert_eq!(CoorError::Config("x".into()).exit_code(), 2);
        assert_eq!(CoorError::Transport("x".into()).exit_code(), 1);
        let refused = |status| CoorError::Refused {
            status,
            code: "c".into(),
            message: "m".into(),
        };
        assert!(refused(500).is_transient());
        assert!(refused(429).is_transient());
        assert!(!refused(501).is_transient());
        assert!(!refused(401).is_transient());
        assert!(CoorError::Transport("x".into()).is_transient());
        assert!(!CoorError::Io("x".into()).is_transient());
        assert_eq!(CoorError::NotHolder("x".into()).exit_code(), 4);
        assert!(!CoorError::NotHolder("x".into()).is_transient());
        assert_eq!(CoorError::NoWork("x".into()).exit_code(), 5);
        assert!(!CoorError::NoWork("x".into()).is_transient());
        let version = CoorError::Version("x".into());
        assert_eq!(version.exit_code(), 1);
        assert!(
            !version.is_transient(),
            "a new attempt cannot read a newer protocol"
        );
    }

    #[test]
    fn an_unconfirmed_send_always_shows_its_retry_key() {
        let err = CoorError::Unconfirmed {
            nonce: "retry-key-0001".into(),
            cause: "x".repeat(1000),
        };
        assert_eq!(err.exit_code(), 6);
        assert!(err.is_transient());
        let line = err.to_string();
        assert!(line.contains("--nonce retry-key-0001"), "{line}");
        assert!(!line.contains('\n'));
    }

    #[test]
    fn display_is_one_line() {
        let err = CoorError::Transport("a\nb\r\nc".into());
        assert!(!err.to_string().contains('\n'));
        let long = CoorError::Io("x".repeat(1000));
        assert!(long.to_string().len() < 320);
    }
}
