//! Durable pending sends from issue #20; Rust std filesystem locks and the protocol nonce retention rule.

use crate::install::secret_file::{read_private, write_new_private};
use crate::{credentials::Token, error::CoorError, message, settings::Settings};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const RETRY_MS: u64 = 13 * 24 * 60 * 60 * 1000;
const MAX_PENDING: usize = 256;
/// The folder of the pending sends in the settings folder.
const OUTBOX_DIR: &str = "outbox";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Pending {
    pub to: String,
    pub body: String,
    pub nonce: String,
    /// `coor send --notify` (NeoTech/agent-swarm#228). An entry of an older
    /// CLI has no field and is a plain message. A plain entry keeps no field,
    /// so an older CLI can still read it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub notify: bool,
    created_ms: u64,
}

fn is_false(value: &bool) -> bool {
    !*value
}

pub(crate) fn now_ms() -> Result<u64, CoorError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .map_err(|_| CoorError::Io("the local clock is before the Unix epoch".into()))
}

/// The queue name of a broker, a channel and a credential: the start of each file name.
fn prefix(settings: &Settings, token: &Token) -> Result<String, CoorError> {
    // Length-prefixed values prevent ambiguous combinations. Only the digest is stored.
    let values = [
        settings.endpoint.health_url()?,
        settings.channel.key(),
        token.authorization(),
    ];
    let mut context = ring::digest::Context::new(&ring::digest::SHA256);
    for value in values {
        context.update(&(value.len() as u64).to_be_bytes());
        context.update(value.as_bytes());
    }
    let digest = context.finish();
    Ok(digest.as_ref().iter().map(|b| format!("{b:02x}")).collect())
}

#[path = "outbox_count.rs"]
mod count;
pub(crate) use count::doctor_note;

pub(crate) struct Outbox {
    dir: PathBuf,
    prefix: String,
    _lock: crate::cursor::Lock,
}

impl Outbox {
    pub fn open(settings: &Settings, token: &Token) -> Result<Self, CoorError> {
        let prefix = prefix(settings, token)?;
        let dir = settings.home.join(OUTBOX_DIR);
        crate::cursor::create_private_dir(&dir)?;
        let path = dir.join(format!("{prefix}.lock"));
        if !path.exists() {
            match write_new_private(&path, "") {
                Ok(()) => (),
                Err(_) if path.exists() => (),
                Err(err) => return Err(err),
            }
        }
        let lock = File::options().write(true).open(&path).map_err(io_error)?;
        crate::secret_permissions::check(&path, &lock, &lock.metadata().map_err(io_error)?)?;
        let started = Instant::now();
        loop {
            match lock.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock)
                    if started.elapsed() < Duration::from_secs(2) =>
                {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(std::fs::TryLockError::WouldBlock) => {
                    return Err(CoorError::Io(
                        "another command uses this outbox; retry later".into(),
                    ));
                }
                Err(std::fs::TryLockError::Error(err)) => return Err(io_error(err)),
            }
        }
        Ok(Self {
            dir,
            prefix,
            _lock: crate::cursor::Lock { file: lock },
        })
    }

    fn path(&self, nonce: &str) -> PathBuf {
        self.dir.join(format!("{}-{nonce}.json", self.prefix))
    }

    pub fn entries(&self) -> Result<Vec<Pending>, CoorError> {
        let mut pending = Vec::new();
        for item in std::fs::read_dir(&self.dir).map_err(io_error)? {
            let item = item.map_err(io_error)?;
            let name = item.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with(&format!("{}-", self.prefix)) || !name.ends_with(".json") {
                continue;
            }
            let text = read_private(&item.path(), &mut std::io::sink())?
                .ok_or_else(|| CoorError::Io("a pending message disappeared".into()))?;
            let entry: Pending = serde_json::from_str(&text).map_err(|_| {
                CoorError::Config("invalid outbox entry; preserve it for manual recovery".into())
            })?;
            if !message::is_nonce(&entry.nonce)
                || !message::is_address(&entry.to)
                || message::check_body(&entry.body).is_err()
                || self.path(&entry.nonce) != item.path()
            {
                return Err(CoorError::Config("invalid outbox message".into()));
            }
            pending.push(entry);
            if pending.len() > MAX_PENDING {
                return Err(CoorError::Config("outbox has too many messages".into()));
            }
        }
        pending.sort_by(|a, b| (a.created_ms, &a.nonce).cmp(&(b.created_ms, &b.nonce)));
        Ok(pending)
    }

    pub fn save(&self, to: &str, body: &str, nonce: &str, notify: bool) -> Result<(), CoorError> {
        if self.path(nonce).with_extension("refused").exists() {
            return Err(CoorError::Usage(
                "this nonce has a refused outbox entry; inspect it and the broker log before manual recovery".into(),
            ));
        }
        let entries = self.entries()?;
        if let Some(prior) = entries.iter().find(|p| p.nonce == nonce) {
            if prior.to == to && prior.body == body && prior.notify == notify {
                return Ok(());
            }
            return Err(CoorError::Usage(
                "this nonce belongs to a different pending message".into(),
            ));
        }
        if entries.len() >= MAX_PENDING {
            return Err(CoorError::Io("outbox is full; flush it first".into()));
        }
        let entry = Pending {
            to: to.into(),
            body: body.into(),
            nonce: nonce.into(),
            notify,
            created_ms: now_ms()?,
        };
        let text = serde_json::to_string(&entry)
            .map_err(|_| CoorError::Io("cannot encode pending message".into()))?;
        write_new_private(&self.path(nonce), &text)
    }

    pub fn check_age(entry: &Pending, now: u64) -> Result<(), CoorError> {
        if now < entry.created_ms || now - entry.created_ms >= RETRY_MS {
            return Err(CoorError::Config("pending send is outside the safe retry window; check the log before manual recovery".into()));
        }
        Ok(())
    }

    /// True when the entry of this nonce is kept as `.refused` for manual recovery.
    pub fn is_refused(&self, nonce: &str) -> bool {
        self.path(nonce).with_extension("refused").exists()
    }

    pub fn refuse(&self, nonce: &str) -> Result<(), CoorError> {
        std::fs::rename(self.path(nonce), self.path(nonce).with_extension("refused"))
            .map_err(io_error)?;
        Ok(())
    }

    /// Remove the `.refused` entry of this nonce.
    pub fn remove_refused(&self, nonce: &str) -> Result<(), CoorError> {
        std::fs::remove_file(self.path(nonce).with_extension("refused")).map_err(io_error)
    }

    pub fn remove(&self, nonce: &str) -> Result<(), CoorError> {
        std::fs::remove_file(self.path(nonce)).map_err(io_error)
    }
}

fn io_error(err: std::io::Error) -> CoorError {
    CoorError::Io(format!("outbox file operation failed: {}", err.kind()))
}

/// Retry a bounded batch. A refused or uncertain message stays on disk.
pub fn flush(settings: &Settings, token: &Token, out: &mut dyn Write) -> Result<(), CoorError> {
    flush_limit(settings, token, out, usize::MAX)
}

pub(crate) fn flush_limit(
    settings: &Settings,
    token: &Token,
    out: &mut dyn Write,
    limit: usize,
) -> Result<(), CoorError> {
    let queue = Outbox::open(settings, token)?;
    let entries = queue.entries()?;
    if entries.is_empty() {
        return Ok(());
    }
    crate::http::compatible_health(&settings.endpoint)?;
    let client = crate::http::Client::new(&settings.endpoint, &settings.channel, token);
    let mut refused = None;
    let mut held = None;
    let mut left = limit;
    for entry in &entries {
        // An entry outside the retry window keeps its file for a person. It
        // does not stop the other entries and takes no place of the limit (#652).
        if let Err(err) = Outbox::check_age(entry, now_ms()?) {
            held.get_or_insert(err);
            continue;
        }
        if left == 0 {
            break;
        }
        left -= 1;
        let stored = match client.post_message(&entry.to, &entry.body, &entry.nonce, entry.notify) {
            Ok(stored) => stored,
            Err(err) if !err.is_transient() => {
                queue.refuse(&entry.nonce)?;
                eprintln!(
                    "coor: outbox entry {} kept as .refused for manual recovery: {err}",
                    entry.nonce
                );
                refused.get_or_insert(err);
                continue;
            }
            Err(err) => return Err(err),
        };
        if let Err(err) = confirm(&stored, &entry.to, &entry.body, &entry.nonce, entry.notify) {
            queue.refuse(&entry.nonce)?;
            eprintln!(
                "coor: outbox entry {} kept as .refused for manual recovery: {err}",
                entry.nonce
            );
            refused.get_or_insert(err);
            continue;
        }
        queue.remove(&entry.nonce)?;
        writeln!(out, "{stored}").map_err(io_error)?;
    }
    match refused.or(held) {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

pub(crate) fn confirm(
    stored: &serde_json::Value,
    to: &str,
    body: &str,
    nonce: &str,
    notify: bool,
) -> Result<(), CoorError> {
    // The broker keeps only `notify: true`. A stored message with a
    // different flag is a different message under the same retry key.
    if message::seq_of(stored).is_none()
        || stored["to"].as_str() != Some(to)
        || stored["body"].as_str() != Some(body)
        || stored["nonce"].as_str() != Some(nonce)
        || (stored["notify"].as_bool() == Some(true)) != notify
    {
        return Err(CoorError::Protocol(
            "the broker did not confirm the pending message; preserve the outbox".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod notify_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_entry_of_an_older_cli_reads_as_a_plain_message_and_a_plain_entry_has_no_field() {
        let old = r#"{"to":"all","body":"hello","nonce":"retry-key_0001","created_ms":1}"#;
        let entry: Pending = serde_json::from_str(old).unwrap();
        assert!(!entry.notify);
        assert_eq!(serde_json::to_string(&entry).unwrap(), old);
        let flagged: Pending = serde_json::from_str(
            r#"{"to":"all","body":"hello","nonce":"retry-key_0001","notify":true,"created_ms":1}"#,
        )
        .unwrap();
        assert!(flagged.notify);
        assert!(serde_json::to_string(&flagged)
            .unwrap()
            .contains(r#""notify":true"#));
    }

    #[test]
    fn confirm_compares_the_notify_flag() {
        let plain = json!({"seq": 1, "to": "all", "body": "b", "nonce": "retry-key_0001"});
        let flagged =
            json!({"seq": 1, "to": "all", "body": "b", "nonce": "retry-key_0001", "notify": true});
        assert!(confirm(&plain, "all", "b", "retry-key_0001", false).is_ok());
        assert!(confirm(&flagged, "all", "b", "retry-key_0001", true).is_ok());
        assert!(confirm(&plain, "all", "b", "retry-key_0001", true).is_err());
        assert!(confirm(&flagged, "all", "b", "retry-key_0001", false).is_err());
    }
}

// The tests copy a descriptor with `try_clone`; the copy that keeps a lock is
// a Unix behaviour.
#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::{channel::Channel, endpoint::Endpoint};

    fn settings(name: &str) -> Settings {
        let home = std::env::temp_dir().join(format!("coor-outbox-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        Settings {
            home,
            endpoint: Endpoint::parse("https://example.workers.dev").unwrap(),
            channel: Channel::parse("NeoTech/Camcraft").unwrap(),
            agent_id: None,
            groups: Vec::new(),
        }
    }

    // A process that another thread starts gets a copy of each open descriptor
    // until its exec. A clone of the descriptor makes the same copy (#193).
    #[test]
    fn a_copy_of_the_lock_descriptor_does_not_keep_the_lock_after_the_outbox_ends() {
        let settings = settings("copy");
        let token = Token::new("secret").unwrap();
        let outbox = Outbox::open(&settings, &token).unwrap();
        let copy = outbox._lock.file.try_clone().unwrap();
        drop(outbox);
        let again = Outbox::open(&settings, &token);
        drop(copy);
        assert!(again.is_ok(), "{:?}", again.err());
    }
}
