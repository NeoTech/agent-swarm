//! The files of coor runner in `<home>/runner/`: the X25519 key of this folder (mode 0600) and the pinned fingerprints (docs/decisions/304-runner-enrolment.md, condition C5); NeoTech/agent-swarm#304.

use std::collections::BTreeMap;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::seal::{from_hex, SecretKey};
use crate::channel::Channel;
use crate::cursor::{create_private_dir, Lock};
use crate::error::CoorError;
use crate::install::secret_file::{read_private, replace_private, write_new_private};
use crate::message::is_agent_id;

/// The creating agent that a host trusts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Creator {
    pub agent: String,
    pub fingerprint: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pins {
    /// On a runner host: the creating agent.
    pub creator: Option<Creator>,
    /// On the creating agent: the fingerprint of each host.
    #[serde(default)]
    pub hosts: BTreeMap<String, String>,
}

/// The folder of coor runner for one channel.
#[derive(Debug, Clone)]
pub(super) struct Store {
    folder: PathBuf,
    name: String,
}

/// True for a SHA-256 fingerprint in hex.
pub(super) fn is_fingerprint(text: &str) -> bool {
    from_hex(text).is_some_and(|bytes| bytes.len() == 32)
}

impl Store {
    pub(super) fn new(home: &Path, channel: &Channel) -> Store {
        Store {
            folder: home.join("runner"),
            // An owner name has no `.`, so two channels never share a file.
            name: channel.key().replacen('/', ".", 1),
        }
    }

    fn file(&self, kind: &str) -> PathBuf {
        self.folder.join(format!("{}.{kind}", self.name))
    }

    /// The folder for the directories of the running runners.
    pub(super) fn runs(&self) -> PathBuf {
        self.folder.join("run")
    }

    /// Read the key of this folder. `None`: there is no key yet.
    pub(super) fn key(&self) -> Result<Option<SecretKey>, CoorError> {
        let path = self.file("key");
        let Some(text) = read_private(&path, &mut std::io::sink())? else {
            return Ok(None);
        };
        let key = SecretKey::parse(text.trim_end()).ok_or_else(|| {
            CoorError::Config(format!(
                "{} is not a runner key; move it away and enrol again",
                path.display()
            ))
        })?;
        Ok(Some(key))
    }

    /// Read the key, or make it.
    pub(super) fn key_or_new(&self) -> Result<SecretKey, CoorError> {
        if let Some(key) = self.key()? {
            return Ok(key);
        }
        let key = SecretKey::generate()?;
        write_new_private(&self.file("key"), &key.file_text())?;
        Ok(key)
    }

    pub(super) fn pins(&self) -> Result<Pins, CoorError> {
        let path = self.file("pins");
        let Some(text) = read_private(&path, &mut std::io::sink())? else {
            return Ok(Pins::default());
        };
        let bad = || CoorError::Config(format!("{} is not a valid pin file", path.display()));
        let pins: Pins = serde_json::from_str(&text).map_err(|_| bad())?;
        let hosts_ok = pins
            .hosts
            .iter()
            .all(|(host, print)| is_agent_id(host) && is_fingerprint(print));
        let creator_ok = pins
            .creator
            .as_ref()
            .is_none_or(|c| is_agent_id(&c.agent) && is_fingerprint(&c.fingerprint));
        if hosts_ok && creator_ok {
            Ok(pins)
        } else {
            Err(bad())
        }
    }

    /// Change the pins. The lock keeps two commands from losing a pin.
    pub(super) fn change_pins(&self, change: impl FnOnce(&mut Pins)) -> Result<(), CoorError> {
        let Some(_lock) = self.lock("pins.lock", true)? else {
            return Err(CoorError::Io("cannot lock the pin file".into()));
        };
        let mut pins = self.pins()?;
        change(&mut pins);
        let text = serde_json::to_string_pretty(&pins)
            .map_err(|_| CoorError::Io("cannot write the pin file".into()))?;
        replace_private(&self.file("pins"), &format!("{text}\n"))
    }

    /// Take a lock of this channel. With `wait` false, `None` means that another process has it.
    pub(super) fn lock(&self, kind: &str, wait: bool) -> Result<Option<Lock>, CoorError> {
        create_private_dir(&self.folder)?;
        take_lock(&self.file(kind), wait)
    }
}

pub(super) fn take_lock(path: &Path, wait: bool) -> Result<Option<Lock>, CoorError> {
    let failed =
        |err: std::io::Error| CoorError::Io(format!("cannot lock {}: {err}", path.display()));
    let file = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(failed)?;
    if wait {
        file.lock().map_err(failed)?;
        return Ok(Some(Lock { file }));
    }
    match file.try_lock() {
        Ok(()) => Ok(Some(Lock { file })),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(err)) => Err(failed(err)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> (PathBuf, Store) {
        let home = std::env::temp_dir().join(format!("coor-runner-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let channel = Channel::parse("Example/Repo.One").unwrap();
        (home.clone(), Store::new(&home, &channel))
    }

    #[test]
    fn the_key_is_made_one_time_and_is_private() {
        let (home, store) = store("key");
        assert!(store.key().unwrap().is_none());
        let first = store.key_or_new().unwrap().fingerprint();
        assert_eq!(store.key_or_new().unwrap().fingerprint(), first);
        let path = home.join("runner").join("example.repo.one.key");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&path), 0o600);
            assert_eq!(mode(&home.join("runner")), 0o700);
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert!(store.key().is_err(), "a key that others can read");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        std::fs::write(&path, "FAKE-not-a-key").unwrap();
        let err = store.key_or_new().unwrap_err().to_string();
        assert!(!err.contains("FAKE"), "{err}");
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn pins_stay_and_a_bad_pin_file_is_refused() {
        let (home, store) = store("pins");
        assert_eq!(store.pins().unwrap(), Pins::default());
        let print = "ab".repeat(32);
        store
            .change_pins(|pins| {
                pins.hosts.insert("host-one".into(), print.clone());
            })
            .unwrap();
        store
            .change_pins(|pins| {
                pins.creator = Some(Creator {
                    agent: "maker".into(),
                    fingerprint: print.clone(),
                });
            })
            .unwrap();
        let pins = store.pins().unwrap();
        assert_eq!(pins.hosts.get("host-one"), Some(&print));
        assert_eq!(pins.creator.unwrap().agent, "maker");
        let held = store.lock("serve.lock", false).unwrap();
        assert!(held.is_some());
        assert!(store.lock("serve.lock", false).unwrap().is_none());
        for bad in [
            "{",
            r#"{"creator":null,"hosts":{"host-one":"short"}}"#,
            r#"{"creator":null,"hosts":{},"more":1}"#,
        ] {
            std::fs::write(home.join("runner").join("example.repo.one.pins"), bad).unwrap();
            assert!(store.pins().is_err(), "{bad}");
        }
        std::fs::remove_dir_all(home).unwrap();
    }
}
