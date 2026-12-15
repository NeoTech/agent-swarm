//! Private Cloudflare credential entries and rotation state for issue #40; JSON per RFC 8259 and Unix file modes per POSIX.

#[cfg(unix)]
use std::fs::File;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::super::{cf_credentials, secret_file};
use crate::credentials::Token;
use crate::error::CoorError;

// These types carry secret text. Do not derive Debug.
#[derive(Clone, Serialize, Deserialize)]
pub struct Candidate {
    pub id: String,
    pub value: String,
    pub expires_on: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub api_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_on: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate: Option<Candidate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_token_id: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Entry {
    pub fn bootstrap(&self) -> bool {
        self.kind.as_deref() == Some("bootstrap")
    }

    pub fn token(&self) -> Result<Token, CoorError> {
        Token::new(&self.api_token).ok_or_else(bad_file)
    }
}

fn bad_file() -> CoorError {
    CoorError::Config("invalid Cloudflare credential entry".into())
}

pub struct Store {
    path: PathBuf,
    pub entries: Vec<Entry>,
    _lock: Option<crate::cursor::Lock>,
}

#[cfg(unix)]
fn check_permissions(home: &Path, path: &Path) -> Result<(), CoorError> {
    use std::os::unix::fs::PermissionsExt;

    for (item, mode, directory) in [(home, 0o700, true), (path, 0o600, false)] {
        let metadata = std::fs::symlink_metadata(item).map_err(|err| {
            CoorError::Config(format!(
                "cannot read Cloudflare credential permissions: {}",
                err.kind()
            ))
        })?;
        if metadata.permissions().mode() & 0o777 != mode
            || (directory && !metadata.is_dir())
            || (!directory && !metadata.is_file())
        {
            return Err(CoorError::Config("use a regular cloudflare.json file with mode 0600 and a settings folder with mode 0700".into()));
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_permissions(_home: &Path, _path: &Path) -> Result<(), CoorError> {
    Ok(())
}

fn lock(home: &Path) -> Result<crate::cursor::Lock, CoorError> {
    let path = home.join("cloudflare.lock");
    let file = match secret_file::open_new_private(&path) {
        Ok(file) => Ok(file),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            OpenOptions::new().write(true).open(&path)
        }
        Err(err) => Err(err),
    }
    .map_err(|err| {
        CoorError::Io(format!(
            "cannot open the Cloudflare credentials lock: {}",
            err.kind()
        ))
    })?;
    file.try_lock().map_err(|_| {
        CoorError::Io(
            "cannot lock the Cloudflare credentials; retry after the other command finishes".into(),
        )
    })?;
    Ok(crate::cursor::Lock { file })
}

impl Store {
    pub fn load(home: &Path, write: bool, diag: &mut dyn Write) -> Result<Self, CoorError> {
        let path = home.join(cf_credentials::CLOUDFLARE_FILE);
        check_permissions(home, &path)?;
        let lock = write.then(|| lock(home)).transpose()?;
        let text = secret_file::read_private(&path, diag)?.ok_or_else(|| {
            CoorError::Config("make cloudflare.json in the settings folder".into())
        })?;
        let entries: Vec<Entry> = serde_json::from_str(&text).map_err(|_| bad_file())?;
        let mut keys = std::collections::HashSet::new();
        for entry in &entries {
            let valid_id = |id: &String| cf_credentials::is_account_id(id);
            if !cf_credentials::is_entry_name(&entry.name)
                || !matches!(entry.kind.as_deref(), None | Some("bootstrap" | "deploy"))
                || !entry.account_id.as_ref().is_none_or(valid_id)
                || !entry.token_id.as_ref().is_none_or(valid_id)
                || !entry.previous_token_id.as_ref().is_none_or(valid_id)
                || !entry
                    .expires_on
                    .as_deref()
                    .is_none_or(super::super::clock::is_utc_text)
                || entry.previous_token_id.is_some() && entry.previous_token_id == entry.token_id
                || !entry.candidate.as_ref().is_none_or(|candidate| {
                    valid_id(&candidate.id)
                        && Token::new(&candidate.value).is_some()
                        && candidate.value != entry.api_token
                        && entry.token_id.as_ref() != Some(&candidate.id)
                        && super::super::clock::is_utc_text(&candidate.expires_on)
                })
                || !keys.insert((&entry.name, entry.bootstrap()))
            {
                return Err(bad_file());
            }
            entry.token()?;
        }
        Ok(Self {
            path,
            entries,
            _lock: lock,
        })
    }

    pub fn save(&self) -> Result<(), CoorError> {
        let text = serde_json::to_string_pretty(&self.entries).map_err(|_| bad_file())?;
        secret_file::replace_private(&self.path, &text)
    }

    // On Unix, make the rename durable before revoking the old credential.
    #[cfg(unix)]
    pub fn sync_directory(&self) -> Result<(), CoorError> {
        let folder = self.path.parent().ok_or_else(bad_file)?;
        File::open(folder)
            .and_then(|dir| dir.sync_all())
            .map_err(|err| {
                CoorError::Io(format!(
                    "cannot sync the Cloudflare credentials folder: {}",
                    err.kind()
                ))
            })
    }

    #[cfg(not(unix))]
    pub fn sync_directory(&self) -> Result<(), CoorError> {
        Ok(())
    }

    pub fn select(&self, wanted: Option<&str>, init: bool) -> Result<String, CoorError> {
        if let Some(name) = wanted {
            if self.entries.iter().any(|entry| entry.name == name) {
                return Ok(name.to_owned());
            }
            if init && self.entries.len() == 1 && self.entries[0].account_id.is_none() {
                return Ok(self.entries[0].name.clone());
            }
            return Err(CoorError::Config(
                "no credential entry matches --account".into(),
            ));
        }
        let mut names = self
            .entries
            .iter()
            .filter(|entry| init || !entry.bootstrap())
            .map(|entry| &entry.name);
        let first = names
            .next()
            .ok_or_else(|| CoorError::Config("no Cloudflare credential; run init first".into()))?;
        if names.any(|name| name != first) {
            return Err(CoorError::Config(
                "select a credential entry with --account; --interactive asks for it on a terminal"
                    .into(),
            ));
        }
        Ok(first.clone())
    }

    pub fn index(&self, name: &str, bootstrap: bool) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.name == name && entry.bootstrap() == bootstrap)
    }

    pub fn redact(&self, text: &str) -> String {
        self.entries
            .iter()
            .fold(text.to_owned(), |mut text, entry| {
                text = text.replace(&entry.api_token, "<token>");
                if let Some(candidate) = &entry.candidate {
                    text = text.replace(&candidate.value, "<token>");
                }
                text
            })
    }
}

// The tests copy a descriptor with `try_clone`; the copy that keeps a lock is
// a Unix behaviour.
#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    // A copy of the descriptor must not keep the lock after the lock ends (#193).
    #[test]
    fn a_copy_of_the_lock_descriptor_does_not_keep_the_lock_after_the_store_ends() {
        let home = std::env::temp_dir().join(format!("coor-cf-store-{}-copy", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let held = lock(&home).unwrap();
        let copy = held.file.try_clone().unwrap();
        drop(held);
        let again = lock(&home);
        drop(copy);
        assert!(again.is_ok(), "{:?}", again.err());
    }
}
