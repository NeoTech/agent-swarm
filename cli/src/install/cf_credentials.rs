//! The Cloudflare account entries of ~/.coor/cloudflare.json (file mode 0600); file form from NeoTech/agent-swarm#4, rules from NeoTech/agent-swarm#19 (item 2). JSON per RFC 8259.

use std::io::Write;
use std::path::Path;

use serde::Deserialize;

use super::secret_file;
use crate::credentials::Token;
use crate::error::CoorError;

/// The file with the Cloudflare accounts. It is never printed.
pub const CLOUDFLARE_FILE: &str = "cloudflare.json";

/// One Cloudflare account. `Debug` never shows the token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// The name that the person gave to the entry. It is not a secret.
    pub name: String,
    /// The Cloudflare account id: 32 hexadecimal digits. It is not a secret.
    pub account_id: String,
    pub token: Token,
}

// No `Debug`: a field holds the token text.
#[derive(Deserialize)]
struct Entry {
    name: Option<String>,
    account_id: Option<String>,
    api_token: Option<String>,
    kind: Option<String>,
}

/// True for an entry name: 1 to 64 characters of A-Z a-z 0-9 `.` `_` `-`.
pub fn is_entry_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// True for a Cloudflare account id: 32 hexadecimal digits. The check keeps
/// the id safe in a URL path.
pub fn is_account_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Read the entries of a file text. `path` is only for the error texts.
/// No error text holds a part of the file, so no error text holds a token.
fn parse(text: &str, path: &Path) -> Result<Vec<Account>, CoorError> {
    let shown = path.display();
    let form = "a JSON list of {\"name\": ..., \"account_id\": ..., \"api_token\": ...}";
    // The parser error can quote the file, so it is dropped here.
    let entries: Vec<Entry> = serde_json::from_str(text)
        .map_err(|_| CoorError::Config(format!("{shown} is not valid JSON: it must be {form}")))?;
    if entries.is_empty() {
        return Err(CoorError::Config(format!(
            "{shown} has no entry: it must be {form}"
        )));
    }
    let mut accounts: Vec<Account> = Vec::new();
    for (index, entry) in entries.into_iter().enumerate() {
        if entry.kind.as_deref() == Some("bootstrap") {
            continue;
        }
        let bad =
            |what: &str| CoorError::Config(format!("{shown}: entry {} has {what}", index + 1));
        let name = entry
            .name
            .filter(|name| is_entry_name(name))
            .ok_or_else(|| bad("no good \"name\" (1 to 64 characters of A-Z a-z 0-9 . _ -)"))?;
        let account_id = entry
            .account_id
            .filter(|id| is_account_id(id))
            .map(|id| id.to_ascii_lowercase())
            .ok_or_else(|| bad("no good \"account_id\" (32 hexadecimal digits)"))?;
        let token = entry
            .api_token
            .as_deref()
            .and_then(Token::new)
            .ok_or_else(|| bad("no good \"api_token\" (visible ASCII, no space)"))?;
        if accounts.iter().any(|a| a.name == name) {
            return Err(CoorError::Config(format!(
                "{shown} has two entries with the name '{name}'"
            )));
        }
        accounts.push(Account {
            name,
            account_id,
            token,
        });
    }
    if accounts.is_empty() {
        return Err(CoorError::Config(
            "no deploy credential; run coor admin cloudflare init".into(),
        ));
    }
    Ok(accounts)
}

fn names(accounts: &[Account]) -> String {
    accounts
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Load every non-bootstrap account from `<home>/cloudflare.json`.
pub fn list(home: &Path, diag: &mut dyn Write) -> Result<Vec<Account>, CoorError> {
    let path = home.join(CLOUDFLARE_FILE);
    let text = secret_file::read_private(&path, diag)?.ok_or_else(|| {
        CoorError::Config(format!(
            "no Cloudflare credentials file: make {} (a JSON list of {{\"name\", \"account_id\", \"api_token\"}}) and {}",
            path.display(),
            secret_file::private_hint(&path)
        ))
    })?;
    parse(&text, &path)
}

/// Load one account from `<home>/cloudflare.json`. `wanted` is the value of
/// `--account`. With one entry in the file, no name is necessary.
pub fn load(home: &Path, wanted: Option<&str>, diag: &mut dyn Write) -> Result<Account, CoorError> {
    let path = home.join(CLOUDFLARE_FILE);
    let mut accounts = list(home, diag)?;
    match wanted {
        Some(name) => {
            // The value of --account is not shown: it can be a mistake.
            let known = names(&accounts);
            accounts
                .into_iter()
                .find(|a| a.name == name)
                .ok_or_else(|| {
                    CoorError::Config(format!(
                        "{} has no entry with the name of --account; the names are: {known}",
                        path.display()
                    ))
                })
        }
        None if accounts.len() == 1 => Ok(accounts.remove(0)),
        None => Err(CoorError::Config(format!(
            "{} has {} entries; select one with --account <name>: {}; --interactive asks for it on a terminal",
            path.display(),
            accounts.len(),
            names(&accounts)
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID_A: &str = "0123456789abcdef0123456789abcdef";
    const ID_B: &str = "fedcba9876543210fedcba9876543210";
    const TOKEN: &str = "FAKE-cf-unit-token-0001";

    fn file(entries: &[(&str, &str, &str)]) -> String {
        let list: Vec<serde_json::Value> = entries
            .iter()
            .map(|(name, id, token)| serde_json::json!({"name": name, "account_id": id, "api_token": token}))
            .collect();
        serde_json::Value::Array(list).to_string()
    }

    fn path() -> std::path::PathBuf {
        std::path::PathBuf::from("/home/cloudflare.json")
    }

    #[test]
    fn good_entries_are_read_and_the_token_is_not_shown() {
        let accounts = parse(
            &file(&[("test", ID_A, TOKEN), ("prod", ID_B, TOKEN)]),
            &path(),
        )
        .unwrap();
        assert_eq!(accounts.len(), 2);
        assert_eq!(accounts[0].account_id, ID_A);
        assert_eq!(accounts[0].token.authorization(), format!("Bearer {TOKEN}"));
        assert!(!format!("{accounts:?}").contains(TOKEN));
    }

    #[test]
    fn bad_files_give_errors_with_no_file_content() {
        let two = file(&[("same", ID_A, TOKEN), ("same", ID_B, TOKEN)]);
        let cases = [
            format!("[{{\"name\": \"a\", \"api_token\": \"{TOKEN}\""),
            format!("{{\"api_token\": \"{TOKEN}\"}}"),
            "[]".to_string(),
            format!("[{{\"name\": \"a\", \"account_id\": \"{ID_A}\", \"api_token\": 7, \"x\": \"{TOKEN}\"}}]"),
            file(&[("bad name", ID_A, TOKEN)]),
            file(&[("a", "../../zones", TOKEN)]),
            file(&[("a", &ID_A[1..], TOKEN)]),
            file(&[("a", ID_A, "FAKE token with a space")]),
            file(&[("a", ID_A, "")]),
            two,
        ];
        for text in cases {
            let err = parse(&text, &path()).unwrap_err();
            assert_eq!(err.exit_code(), 2, "{text}");
            let line = err.to_string();
            assert!(!line.contains("FAKE"), "{line}");
            assert!(line.contains("cloudflare.json"), "{line}");
        }
    }

    #[test]
    fn names_and_account_ids() {
        assert!(is_entry_name("test-1.a_b"));
        assert!(!is_entry_name(""));
        assert!(!is_entry_name("a/b"));
        assert!(is_account_id(ID_A));
        assert!(!is_account_id("0123456789abcdef0123456789abcdeg"));
    }
}
