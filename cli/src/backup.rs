//! Private hourly channel exports and empty-channel restore from issue #20; Rust std files and broker HTTP protocol.

use crate::install::secret_file::{read_private_limit, write_new_private};
use crate::{
    args::{self, Word, Words},
    credentials,
    error::CoorError,
    http::Client,
    settings::{self, Overrides},
};
use std::path::Path;
use std::time::Duration;

const USAGE: &str = "Usage: coor backup <export|watch|restore> <path> [settings]\n\nexport writes a new private snapshot file.\nwatch writes a new snapshot in the folder now and each hour.\nrestore loads a private snapshot into an empty channel.\nUse a separate admin credential and a private backup disk.\n";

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
        // The same size cap as the Worker. Never print the snapshot content.
        let text = read_private_limit(path, &mut std::io::sink(), 8 * 1024 * 1024)?
            .ok_or_else(|| CoorError::Config("backup file does not exist".into()))?;
        let value = serde_json::from_str(&text)
            .map_err(|_| CoorError::Config("backup file is not JSON".into()))?;
        client.post_json("backup/restore", &value)?;
        return Ok("restored the channel; check GitHub claims and reissue credentials\n".into());
    }
    loop {
        let value = client.get_json("backup/export")?;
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
