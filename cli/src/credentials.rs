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

    /// The token id of a broker token (`coor1.<token id>.<secret>`). It is
    /// not a secret (docs/protocol.md, section 13).
    pub(crate) fn id(&self) -> Option<&str> {
        let (id, _) = self.0.strip_prefix("coor1.")?.split_once('.')?;
        (id.len() == 16
            && id
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
        .then_some(id)
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(<redacted>)")
    }
}

#[derive(Default, Deserialize)]
struct CredentialsFile {
    token: Option<String>,
    admin_secret: Option<String>,
    /// The API key of a local model server (#355). Sent only to that server, never to the broker.
    model_key: Option<String>,
    #[serde(default)]
    tokens: BTreeMap<String, String>,
    #[serde(default)]
    console_tokens: BTreeMap<String, String>,
}

/// Read `<home>/credentials`. No error text holds a part of the file content.
fn read(home: &Path) -> Result<(PathBuf, CredentialsFile), CoorError> {
    let path = home.join(CREDENTIALS_FILE);
    let file = std::fs::File::open(&path).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            CoorError::Config(format!(
                "no credentials file: write the line token = \"...\" to {} and {}",
                path.display(),
                crate::install::secret_file::private_hint(&path)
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
    crate::secret_permissions::check(&path, &file, &meta)?;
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

/// Replace just the credential for this channel. A lock serializes CLI writers.
pub(crate) fn store_channel(
    home: &Path,
    channel: &Channel,
    token: &Token,
) -> Result<(), CoorError> {
    store_scoped(home, channel, token, false)
}

/// Save the console session separately from agent credentials.
pub(crate) fn store_console(
    home: &Path,
    channel: &Channel,
    token: &Token,
) -> Result<(), CoorError> {
    store_scoped(home, channel, token, true)
}

/// Load only an OAuth console session. Never fall back to an agent token.
pub fn load_console(home: &Path, channel: &Channel) -> Result<Token, CoorError> {
    let (path, mut parsed) = read(home)?;
    parsed.tokens = std::mem::take(&mut parsed.console_tokens);
    parsed.token = None;
    agent_token(&path, &parsed, channel)
}

fn store_scoped(
    home: &Path,
    channel: &Channel,
    token: &Token,
    console: bool,
) -> Result<(), CoorError> {
    use crate::cursor::create_private_dir;
    use crate::install::secret_file::replace_private;
    use std::fmt::Write as _;

    create_private_dir(home)?;
    let path = home.join(CREDENTIALS_FILE);
    let failed = |err: std::io::Error| {
        CoorError::Io(format!(
            "cannot lock credentials in {}: {}",
            home.display(),
            err.kind()
        ))
    };
    let lock = std::fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(home.join("credentials.lock"))
        .map_err(failed)?;
    lock.lock().map_err(failed)?;
    let mut file = match std::fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => read(home)?.1,
        Ok(_) => {
            return Err(CoorError::Config(
                "credentials must be a regular file".into(),
            ))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => CredentialsFile::default(),
        Err(err) => {
            return Err(CoorError::Io(format!(
                "cannot inspect credentials: {}",
                err.kind()
            )))
        }
    };
    let selected = if console {
        &mut file.console_tokens
    } else {
        &mut file.tokens
    };
    let mut keys = HashSet::new();
    for (name, value) in selected.iter() {
        let key = Channel::parse(name)
            .map_err(|_| invalid(&path, "tokens"))?
            .key();
        if !keys.insert(key) || Token::new(value).is_none() {
            return Err(invalid(&path, "tokens"));
        }
    }
    let key = channel.key();
    selected.retain(|name, _| !name.eq_ignore_ascii_case(&key));
    selected.insert(key, token.0.clone());

    // A validated visible ASCII string has the same quoted form in TOML and JSON.
    let mut text = String::new();
    let mut append = |key: &str, value: &str| -> Result<(), CoorError> {
        if Token::new(value).is_none() {
            return Err(invalid(&path, "token"));
        }
        writeln!(text, "{key} = {value:?}")
            .map_err(|_| CoorError::Io("cannot format credentials".into()))
    };
    for (key, value) in [
        ("token", file.token),
        ("admin_secret", file.admin_secret),
        ("model_key", file.model_key),
    ] {
        if let Some(value) = value {
            append(key, &value)?;
        }
    }
    for (name, tokens) in [
        ("tokens", file.tokens),
        ("console_tokens", file.console_tokens),
    ] {
        writeln!(text, "[{name}]")
            .map_err(|_| CoorError::Io("cannot format credentials".into()))?;
        for (key, value) in tokens {
            if Token::new(&value).is_none() {
                return Err(invalid(&path, name));
            }
            writeln!(text, "{key:?} = {value:?}")
                .map_err(|_| CoorError::Io("cannot format credentials".into()))?;
        }
    }
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(CoorError::Config(
            "updated credentials file is too large".into(),
        ));
    }
    replace_private(&path, &text)?;
    // The file holds the token: a later error must not revoke it (#254).
    crate::issued::stored(token);
    Ok(())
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

/// Read the optional API key of a local model server (`model_key`, #355). No credentials file gives `None`.
pub fn load_model_key(home: &Path) -> Result<Option<Token>, CoorError> {
    if !home.join(CREDENTIALS_FILE).exists() {
        return Ok(None);
    }
    let (path, parsed) = read(home)?;
    parsed
        .model_key
        .map(|key| Token::new(&key).ok_or_else(|| invalid(&path, "model_key")))
        .transpose()
}

/// Read the token for a channel, with the legacy token as a fallback.
pub fn load_channel(home: &Path, channel: &Channel) -> Result<Token, CoorError> {
    let (path, parsed) = read(home)?;
    agent_token(&path, &parsed, channel)
}

/// True when the credentials file has the broker admin secret and no agent token (NeoTech/agent-swarm#164).
pub fn has_only_admin_secret(home: &Path) -> bool {
    read(home).is_ok_and(|(_, parsed)| {
        parsed.admin_secret.is_some() && parsed.token.is_none() && parsed.tokens.is_empty()
    })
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
    fn a_login_replaces_one_channel_and_keeps_other_credentials_private() {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).unwrap();
        let suffix: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let home = std::env::temp_dir().join(format!("coor-login-credentials-{suffix}"));
        let path = home.join(CREDENTIALS_FILE);
        let legacy = format!("legacy-{suffix}");
        let admin = format!("admin-{suffix}");
        let other = format!("other-{suffix}");
        let value = format!("login-{suffix}");
        let prior = format!("token = {legacy:?}\nadmin_secret = {admin:?}\n[tokens]\n\"Test/Other\" = {other:?}\n\"TEST/REPO\" = {legacy:?}\n");
        crate::install::secret_file::write_new_private(&path, &prior).unwrap();

        let channel = Channel::parse("test/repo").unwrap();
        let token = Token::new(&value).unwrap();
        store_channel(&home, &channel, &token).unwrap();
        assert_eq!(load_channel(&home, &channel).unwrap(), token);
        assert_eq!(load(&home).unwrap(), Token::new(&legacy).unwrap());
        assert_eq!(
            load_admin(&home, &channel).unwrap(),
            Token::new(&admin).unwrap()
        );
        assert_eq!(
            load_channel(&home, &Channel::parse("test/other").unwrap()).unwrap(),
            Token::new(&other).unwrap()
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        std::fs::remove_dir_all(&home).unwrap();
    }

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

#[cfg(test)]
#[path = "credentials_console_tests.rs"]
mod console_tests;
