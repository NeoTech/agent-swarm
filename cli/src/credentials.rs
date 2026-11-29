//! The token and the admin secret from ~/.coor/credentials (file mode 0600); rule from AGENTS.md ("No secret in the log") and NeoTech/agent-swarm#11 (Research 3/7, 5/7).

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::channel::Channel;
use crate::error::CoorError;

/// The file with the token. It is never printed.
pub const CREDENTIALS_FILE: &str = "credentials";
/// The longest permitted credentials file.
const MAX_FILE_BYTES: u64 = 16 * 1024;
/// The longest permitted token.
const MAX_TOKEN_LEN: usize = 4096;

/// A broker token. `Debug` and `Display` never show the value.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);

impl Token {
    /// Check a token text: 1 to 4096 visible ASCII characters, no space.
    pub fn new(value: &str) -> Option<Token> {
        let ok = !value.is_empty()
            && value.len() <= MAX_TOKEN_LEN
            && value.bytes().all(|b| b.is_ascii_graphic());
        ok.then(|| Token(value.to_string()))
    }

    /// The value of the `Authorization` header. This is the only way out of
    /// the type: the token goes into that header and nowhere else.
    pub fn authorization(&self) -> String {
        format!("Bearer {}", self.0)
    }

    /// Replace each copy of the token in a text. Used on text that comes
    /// from the broker before it goes to stderr.
    pub fn scrub(&self, text: &str) -> String {
        text.replace(&self.0, "<token>")
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(<redacted>)")
    }
}

#[derive(Deserialize)]
struct CredentialsFile {
    token: Option<String>,
    admin_secret: Option<String>,
    #[serde(default)]
    tokens: BTreeMap<String, String>,
}

#[cfg(unix)]
fn check_mode(path: &Path, meta: &std::fs::Metadata) -> Result<(), CoorError> {
    use std::os::unix::fs::PermissionsExt;
    let mode = meta.permissions().mode() & 0o777;
    if mode & 0o077 != 0 {
        return Err(CoorError::Config(format!(
            "{} has file mode {mode:04o}; other users can read the token. Run: chmod 600 {}",
            path.display(),
            path.display()
        )));
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_mode(_path: &Path, _meta: &std::fs::Metadata) -> Result<(), CoorError> {
    // Windows has no file mode bits. The user profile folder gives the
    // protection there.
    Ok(())
}

/// Read `<home>/credentials`. No error text holds a part of the file content.
fn read(home: &Path) -> Result<(PathBuf, CredentialsFile), CoorError> {
    let path = home.join(CREDENTIALS_FILE);
    let file = std::fs::File::open(&path).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            CoorError::Config(format!(
                "no credentials file: write the line token = \"...\" to {} and set file mode 0600",
                path.display()
            ))
        } else {
            CoorError::Config(format!("cannot read {}: {err}", path.display()))
        }
    })?;
    let meta = file
        .metadata()
        .map_err(|err| CoorError::Config(format!("cannot read {}: {err}", path.display())))?;
    if !meta.is_file() {
        return Err(CoorError::Config(format!(
            "{} is not a regular file",
            path.display()
        )));
    }
    check_mode(&path, &meta)?;
    let mut text = String::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|err| {
            CoorError::Config(format!("cannot read {}: {}", path.display(), err.kind()))
        })?;
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(invalid(&path, "token"));
    }
    // The parser error can quote the file, so it is dropped here.
    let parsed: CredentialsFile = toml::from_str(&text).map_err(|_| invalid(&path, "token"))?;
    Ok((path, parsed))
}

fn invalid(path: &Path, key: &str) -> CoorError {
    CoorError::Config(format!(
        "{} is not valid: it must have the line {key} = \"...\" (visible ASCII, no space)",
        path.display()
    ))
}

/// Read the token from `<home>/credentials`. The file has one line:
/// `token = "<value>"`. No error text holds a part of the file content.
pub fn load(home: &Path) -> Result<Token, CoorError> {
    let (path, parsed) = read(home)?;
    parsed
        .token
        .as_deref()
        .and_then(Token::new)
        .ok_or_else(|| invalid(&path, "token"))
}

/// Read the token for a channel, with the legacy token as a fallback.
pub fn load_channel(home: &Path, channel: &Channel) -> Result<Token, CoorError> {
    let (path, parsed) = read(home)?;
    agent_token(&path, &parsed, channel)
}

/// Read the broker admin secret or the token for the selected channel.
pub fn load_admin(home: &Path, channel: &Channel) -> Result<Token, CoorError> {
    let (path, parsed) = read(home)?;
    match parsed.admin_secret.as_deref() {
        Some(secret) => Token::new(secret).ok_or_else(|| invalid(&path, "admin_secret")),
        None if parsed.token.is_some() || !parsed.tokens.is_empty() => {
            agent_token(&path, &parsed, channel)
        }
        None => Err(CoorError::Config(format!(
            "{} has no admin_secret or token; 'coor token' needs one of them",
            path.display()
        ))),
    }
}

fn agent_token(path: &Path, file: &CredentialsFile, channel: &Channel) -> Result<Token, CoorError> {
    let key = channel.key();
    let mut seen = HashSet::new();
    let mut selected = None;
    for (name, value) in &file.tokens {
        let name = Channel::parse(name)
            .map_err(|_| CoorError::Config(format!("invalid channel key in {}", path.display())))?
            .key();
        if name == key {
            selected = Some(value.as_str());
        }
        if !seen.insert(name) {
            return Err(CoorError::Config(format!(
                "repeated channel key in {}",
                path.display()
            )));
        }
    }
    if file.tokens.is_empty() {
        return file
            .token
            .as_deref()
            .and_then(Token::new)
            .ok_or_else(|| invalid(path, "token"));
    }
    selected
        .or(file.token.as_deref())
        .and_then(Token::new)
        .ok_or_else(|| {
            CoorError::Config(format!(
                "{} has no valid token for channel {}",
                path.display(),
                channel.as_str()
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_never_shown() {
        let token = Token::new("abc.DEF-123").unwrap();
        assert_eq!(format!("{token:?}"), "Token(<redacted>)");
        assert_eq!(token.authorization(), "Bearer abc.DEF-123");
        assert_eq!(token.scrub("bad abc.DEF-123 here"), "bad <token> here");
    }

    #[test]
    fn bad_tokens_are_refused() {
        assert!(Token::new("").is_none());
        assert!(Token::new("a b").is_none());
        assert!(Token::new("a\nb").is_none());
        assert!(Token::new("tök").is_none());
        assert!(Token::new(&"a".repeat(MAX_TOKEN_LEN + 1)).is_none());
    }
}
