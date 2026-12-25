//! Admin outage markers from issue #20; broker protocol and bounded HTTP requests.

use crate::{
    args::{self, Word, Words},
    credentials,
    error::CoorError,
    http::Client,
    settings::{self, Overrides},
};

const USAGE: &str = "Usage: coor recovery <begin|end> <id> [settings]\n\nUse an admin credential. The broker sets the time.\nBegin before a known outage. End after recovery to require manual claim checks.\nUse the same id for retries. Grace is at most four hours.\n";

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
                    return Err(args::unknown("recovery", &name));
                }
            }
        }
    }
    if plain.len() != 2
        || !["begin", "end"].contains(&plain[0].as_str())
        || !crate::message::is_nonce(&plain[1])
    {
        return Err(CoorError::Usage(USAGE.into()));
    }
    let settings = settings::load(&flags, env)?;
    let token = credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)?;
    Client::new(&settings.endpoint, &settings.channel, &token).post_json(
        &format!("recovery/{}", plain[0]),
        &serde_json::json!({"id": plain[1]}),
    )?;
    Ok("recorded the outage operation; GitHub claims remain the work record\n".into())
}
