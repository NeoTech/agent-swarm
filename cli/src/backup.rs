//! Private hourly channel exports and empty-channel restore from issue #20, in parts for a large channel (issue #630); Rust std files and broker HTTP protocol.

use crate::install::secret_file::{read_private_limit, write_new_private};
use crate::{
    args::{self, Word, Words},
    credentials,
    error::CoorError,
    http::Client,
    settings::{self, Overrides},
};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

const USAGE: &str = "Usage: coor backup <export|watch|restore> <path> [settings]\n\nexport writes a new private snapshot file.\nwatch writes a new snapshot in the folder now and each hour.\nrestore loads a private snapshot into an empty channel.\nA channel over 8 MiB is exported in parts, into one file.\nUse a separate admin credential and a private backup disk.\n";

/// The format of a snapshot in parts (docs/protocol.md, "Recovery and backup operations").
const PARTS_FORMAT: u64 = 3;
/// The largest snapshot file that `restore` reads.
const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;

pub fn run(words: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<String, CoorError> {
    let mut flags = Overrides::default();
    let mut plain = Vec::new();
    let mut words = Words::new(words);
    while let Some(word) = words.next() {
        match word {
            Word::Plain(word) => plain.push(word),
            Word::Option(name, inline) => {
                if name == "help" {
                    return Ok(USAGE.into());
                }
                if !args::settings_option(&mut flags, &mut words, &name, inline)? {
                    return Err(args::unknown("backup", &name));
                }
            }
        }
    }
    if plain.len() != 2 || !["export", "watch", "restore"].contains(&plain[0].as_str()) {
        return Err(CoorError::Usage(USAGE.into()));
    }
    let settings = settings::load(&flags, env)?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    let client = Client::new(&settings.endpoint, &settings.channel, &token);
    let path = Path::new(&plain[1]);
    if plain[0] == "restore" {
        // Never print the snapshot content. The broker limits each request.
        let text = read_private_limit(path, &mut std::io::sink(), MAX_FILE_BYTES)?
            .ok_or_else(|| CoorError::Config("backup file does not exist".into()))?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|_| CoorError::Config("backup file is not JSON".into()))?;
        restore(&value, &mut |part| client.post_json("backup/restore", part))?;
        return Ok("restored the channel; check GitHub claims and reissue credentials\n".into());
    }
    loop {
        let value = match client.get_json("backup/export") {
            Err(CoorError::Refused { code, .. }) if code == "backup_too_large" => {
                export_parts(&mut |request| client.post_json("backup/export", request))?
            }
            answer => answer?,
        };
        let target = if plain[0] == "watch" {
            path.join(format!(
                "channel-{}-{}.json",
                crate::outbox::now_ms()?,
                crate::message::new_nonce().map_err(CoorError::Io)?
            ))
        } else {
            path.to_path_buf()
        };
        write_new_private(&target, &value.to_string())?;
        if plain[0] == "export" {
            return Ok("wrote the private channel backup\n".into());
        }
        eprintln!("coor backup: wrote the private channel backup");
        std::thread::sleep(Duration::from_secs(3600));
    }
}

/// One POST to the broker: the body goes in, the answer comes out.
type Call<'a> = dyn FnMut(&Value) -> Result<Value, CoorError> + 'a;

fn number(value: &Value, field: &str) -> Result<u64, CoorError> {
    value[field].as_u64().ok_or_else(|| {
        CoorError::Protocol(format!("the backup part has no whole number '{field}'"))
    })
}

/// The seq of the last message of a part, or `before` for a part with no message.
fn last_of(part: &Value, before: u64) -> Result<u64, CoorError> {
    let messages = part["messages"]
        .as_array()
        .ok_or_else(|| CoorError::Protocol("the backup part has no 'messages' list".into()))?;
    messages.last().map_or(Ok(before), |row| number(row, "seq"))
}

/// Get all parts of one snapshot. The first part fixes the last seq, so a
/// message that arrives during the export is not in it.
fn export_parts(call: &mut Call) -> Result<Value, CoorError> {
    let first = call(&json!({}))?;
    if first["format"].as_u64() != Some(PARTS_FORMAT) {
        return Err(CoorError::Protocol(
            "the broker did not answer with a backup part".into(),
        ));
    }
    let last_seq = number(&first, "last_seq")?;
    let exported_ms = number(&first, "exported_ms")?;
    let mut at = last_of(&first, number(&first, "purged_through")?)?;
    let mut parts = vec![first];
    while at < last_seq {
        let request = json!({"after": at, "last_seq": last_seq, "exported_ms": exported_ms});
        let part = call(&request)?;
        let next = last_of(&part, at)?;
        if next <= at {
            return Err(CoorError::Protocol(
                "the broker sent a backup part with no new message".into(),
            ));
        }
        at = next;
        parts.push(part);
    }
    Ok(json!({"format": PARTS_FORMAT, "parts": parts}))
}

/// Send a snapshot: in one request, or each part in its order. The broker
/// writes nothing into the channel before it has the last part.
fn restore(value: &Value, call: &mut Call) -> Result<(), CoorError> {
    let whole = std::slice::from_ref(value);
    let parts = match value.get("parts") {
        None => whole,
        Some(parts) => parts
            .as_array()
            .filter(|_| value["format"].as_u64() == Some(PARTS_FORMAT))
            .ok_or_else(|| CoorError::Config("backup file has no valid list of parts".into()))?,
    };
    let mut restored = false;
    for part in parts {
        if restored {
            return Err(CoorError::Config(
                "the channel is restored, but the backup file has more parts; compare the last sequence number".into(),
            ));
        }
        restored = call(part)?["restored"].as_bool() == Some(true);
    }
    if !restored {
        return Err(CoorError::Config(
            "the backup file is not complete: its last part is missing, and nothing is restored"
                .into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "backup_tests.rs"]
mod tests;
