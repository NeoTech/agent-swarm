//! The admin secret of the broker: made with the system random source, kept in ~/.coor/credentials-admin (file mode 0600); rules from NeoTech/agent-swarm#4 and NeoTech/agent-swarm#19 (item 2).

use std::io::Write;
use std::path::Path;

use serde::Deserialize;

use super::secret_file;
use crate::credentials::Token;
use crate::error::CoorError;

/// The file with the admin secret. It is never printed.
pub const ADMIN_FILE: &str = "credentials-admin";
/// The name of the Worker secret that holds the admin secret.
pub const ADMIN_SECRET_NAME: &str = "COOR_ADMIN_SECRET";
/// The random bytes of a new admin secret (256 bits, 64 hexadecimal digits).
const SECRET_BYTES: usize = 32;
/// The shortest admin secret that an existing file can have.
const MIN_SECRET_LEN: usize = 32;

// No `Debug`: the field holds the secret text.
#[derive(Deserialize)]
struct AdminFile {
    admin_secret: Option<String>,
}

/// Make a new admin secret from the random source of the operating system.
fn new_secret() -> Result<String, CoorError> {
    let mut bytes = [0u8; SECRET_BYTES];
    getrandom::fill(&mut bytes)
        .map_err(|err| CoorError::Io(format!("no random source for the admin secret: {err}")))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// The admin secret, and `true` if this call made it.
pub struct AdminSecret {
    pub secret: Token,
    pub created: bool,
}

/// Read the admin secret from `<home>/credentials-admin`. `Ok(None)`: there
/// is no such file. The file has one line: `admin_secret = "<value>"`.
/// A file that is not valid is an error: it is never replaced.
pub fn load(home: &Path, diag: &mut dyn Write) -> Result<Option<Token>, CoorError> {
    let path = home.join(ADMIN_FILE);
    let Some(text) = secret_file::read_private(&path, diag)? else {
        return Ok(None);
    };
    let invalid = || {
        CoorError::Config(format!(
            "{} is not valid: it must have the line admin_secret = \"...\" (32 or more visible ASCII characters). Correct it, or move it away to make a new admin secret",
            path.display()
        ))
    };
    // The parser error can quote the file, so it is dropped here.
    let parsed: AdminFile = toml::from_str(&text).map_err(|_| invalid())?;
    parsed
        .admin_secret
        .filter(|value| value.len() >= MIN_SECRET_LEN)
        .as_deref()
        .and_then(Token::new)
        .map(Some)
        .ok_or_else(invalid)
}

/// Make a new admin secret and write `<home>/credentials-admin`. An
/// existing file is not replaced.
pub fn create(home: &Path) -> Result<Token, CoorError> {
    let value = new_secret()?;
    let secret = Token::new(&value)
        .ok_or_else(|| CoorError::Io("the new admin secret is not valid".into()))?;
    secret_file::write_new_private(
        &home.join(ADMIN_FILE),
        &format!("admin_secret = \"{value}\"\n"),
    )?;
    Ok(secret)
}

/// Read the admin secret, or make a new one when there is no file.
pub fn load_or_create(home: &Path, diag: &mut dyn Write) -> Result<AdminSecret, CoorError> {
    match load(home, diag)? {
        Some(secret) => Ok(AdminSecret {
            secret,
            created: false,
        }),
        None => Ok(AdminSecret {
            secret: create(home)?,
            created: true,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_home(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("coor-admin-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn value_of(home: &Path) -> String {
        let text = std::fs::read_to_string(home.join(ADMIN_FILE)).unwrap();
        text.trim()
            .strip_prefix("admin_secret = \"")
            .unwrap()
            .strip_suffix('"')
            .unwrap()
            .to_string()
    }

    #[test]
    fn a_new_secret_is_random_and_a_second_call_keeps_it() {
        let home = temp_home("new");
        let first = load_or_create(&home, &mut Vec::new()).unwrap();
        assert!(first.created);
        let value = value_of(&home);
        assert_eq!(value.len(), 64);
        assert!(value.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(first.secret.authorization(), format!("Bearer {value}"));
        let second = load_or_create(&home, &mut Vec::new()).unwrap();
        assert!(!second.created);
        assert!(second.secret == first.secret);
        let other = temp_home("other");
        load_or_create(&other, &mut Vec::new()).unwrap();
        assert_ne!(value_of(&other), value);
    }

    #[test]
    fn a_bad_file_is_refused_and_not_replaced() {
        let home = temp_home("bad");
        for text in [
            "admin_secret = \"FAKE-short\"\n",
            "token = \"FAKE-0123456789012345678901234567890123\"\n",
            "FAKE not toml [",
        ] {
            let _ = std::fs::remove_dir_all(&home);
            secret_file::write_new_private(&home.join(ADMIN_FILE), text).unwrap();
            let err = load_or_create(&home, &mut Vec::new()).err().unwrap();
            assert_eq!(err.exit_code(), 2);
            assert!(!err.to_string().contains("FAKE"), "{err}");
            assert_eq!(
                std::fs::read_to_string(home.join(ADMIN_FILE)).unwrap(),
                text
            );
        }
    }
}
