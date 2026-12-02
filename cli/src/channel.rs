//! Channel name validation by the rule in docs/protocol.md ("Channel names"); GitHub `owner/repo` form from the GitHub REST API docs.

use std::fmt;

/// The longest permitted owner part (GitHub user and organisation limit).
pub const MAX_OWNER_LEN: usize = 39;
/// The longest permitted repository part (GitHub repository name limit).
pub const MAX_REPO_LEN: usize = 100;

/// A validated channel name, for example `NeoTech/Camcraft`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    display: String,
}

/// Why a channel name was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelError {
    /// The name has no `/`, or more than one.
    NotOwnerRepo,
    /// The owner part is empty, too long or has a bad character.
    BadOwner,
    /// The repository part is empty, too long or has a bad character.
    BadRepo,
    /// The name holds a text of the token form. The broker refuses it too
    /// (`bad_channel`), and the name goes into URLs and logs (#247).
    HoldsToken,
}

impl fmt::Display for ChannelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            ChannelError::NotOwnerRepo => "channel must have the form owner/repo",
            ChannelError::BadOwner => "channel owner must be 1-39 characters of A-Z a-z 0-9 -",
            ChannelError::BadRepo => {
                "channel repository must be 1-100 characters of A-Z a-z 0-9 . _ -"
            }
            ChannelError::HoldsToken => {
                "channel name must not hold a token; a token never goes into a URL"
            }
        };
        f.write_str(text)
    }
}

impl std::error::Error for ChannelError {}

impl Channel {
    /// Validate a channel name. The rule is the same as in the Worker.
    pub fn parse(name: &str) -> Result<Channel, ChannelError> {
        let mut parts = name.split('/');
        let (owner, repo) = match (parts.next(), parts.next(), parts.next()) {
            (Some(o), Some(r), None) => (o, r),
            _ => return Err(ChannelError::NotOwnerRepo),
        };
        let owner_ok = !owner.is_empty()
            && owner.len() <= MAX_OWNER_LEN
            && !owner.starts_with('-')
            && owner
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if !owner_ok {
            return Err(ChannelError::BadOwner);
        }
        let repo_ok = !repo.is_empty()
            && repo.len() <= MAX_REPO_LEN
            && repo != "."
            && repo != ".."
            && repo
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.');
        if !repo_ok {
            return Err(ChannelError::BadRepo);
        }
        if crate::message::contains_token(name) {
            return Err(ChannelError::HoldsToken);
        }
        Ok(Channel {
            display: name.to_string(),
        })
    }

    /// Validate the value of a command line option that takes `<owner/repo>`
    /// (`--repo`, `--channel`, `--confirm`). This is the one check for each such
    /// value (#251): the value goes into URLs, the `gh` argv and the output.
    /// The usage error names the option, never the value: it can hold a token.
    pub fn option(name: &str, value: &str) -> Result<Channel, crate::error::CoorError> {
        Channel::parse(value).map_err(|err| {
            crate::error::CoorError::Usage(format!("--{name} needs <owner>/<repo>: {err}"))
        })
    }

    /// The name as the user wrote it.
    pub fn as_str(&self) -> &str {
        &self.display
    }

    /// The key of the Durable Object: the name in ASCII lower case.
    /// GitHub names are case-insensitive, so `NeoTech/Camcraft` and
    /// `neotech/camcraft` are one channel.
    pub fn key(&self) -> String {
        self.display.to_ascii_lowercase()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_owner_repo() {
        let c = Channel::parse("NeoTech/Camcraft").unwrap();
        assert_eq!(c.as_str(), "NeoTech/Camcraft");
        assert_eq!(c.key(), "neotech/camcraft");
        assert!(Channel::parse("a/b.c_d-e").is_ok());
    }

    #[test]
    fn refuses_bad_names() {
        assert_eq!(Channel::parse("Camcraft"), Err(ChannelError::NotOwnerRepo));
        assert_eq!(Channel::parse("a/b/c"), Err(ChannelError::NotOwnerRepo));
        assert_eq!(Channel::parse("/repo"), Err(ChannelError::BadOwner));
        assert_eq!(Channel::parse("-x/repo"), Err(ChannelError::BadOwner));
        assert_eq!(Channel::parse("o_x/repo"), Err(ChannelError::BadOwner));
        assert_eq!(Channel::parse("owner/"), Err(ChannelError::BadRepo));
        assert_eq!(Channel::parse("owner/.."), Err(ChannelError::BadRepo));
        assert_eq!(Channel::parse("owner/r%2F"), Err(ChannelError::BadRepo));
        assert_eq!(Channel::parse("owner/ré"), Err(ChannelError::BadRepo));
        let long_owner = format!("{}/r", "a".repeat(MAX_OWNER_LEN + 1));
        assert_eq!(Channel::parse(&long_owner), Err(ChannelError::BadOwner));
        let long_repo = format!("o/{}", "r".repeat(MAX_REPO_LEN + 1));
        assert_eq!(Channel::parse(&long_repo), Err(ChannelError::BadRepo));
    }

    #[test]
    fn refuses_a_name_with_a_token_form() {
        // The broker answers `bad_channel` for such a name (docs/protocol.md
        // section 7); the CLI refuses it before any URL holds it (#247).
        let coor = format!("coor1.{}.{}", "0123456789abcdef", "A".repeat(43));
        let github = format!("gho_{}", "a1".repeat(18));
        for name in [
            format!("o/{coor}"),
            format!("o/{github}"),
            format!("o/x-{github}"),
        ] {
            let err = Channel::parse(&name).unwrap_err();
            assert_eq!(err, ChannelError::HoldsToken, "{name}");
            assert!(!err.to_string().contains("coor1."));
        }
        assert!(Channel::parse("o/gho_short").is_ok());
    }

    /// The vectors that the Worker tests also read, so the two rules stay the same.
    const SHARED_VECTORS: &str = include_str!("../../schema/channel-names.txt");

    #[test]
    fn agrees_with_shared_vectors() {
        let mut count = 0;
        for line in SHARED_VECTORS.lines() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let fields: Vec<&str> = line.split(' ').collect();
            match fields.as_slice() {
                ["ok", name, key] => {
                    let c = Channel::parse(name).unwrap_or_else(|e| panic!("{name}: {e}"));
                    assert_eq!(c.as_str(), *name);
                    assert_eq!(&c.key(), key, "{name}");
                }
                ["bad", name] => assert!(Channel::parse(name).is_err(), "{name}"),
                _ => panic!("bad vector line: {line}"),
            }
            count += 1;
        }
        assert!(count >= 20, "the vector file is not empty");
    }
}
