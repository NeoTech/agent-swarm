//! The credentials of `<home>/credentials` that go to another server than the broker: the model key (NeoTech/agent-swarm#355) and the GitHub token of the runner repository (NeoTech/agent-swarm#304, decision Q1 in docs/decisions/304-runner-enrolment.md).

use std::path::Path;

use super::{invalid, read, store::store_scoped, Table, Token, CREDENTIALS_FILE};
use crate::channel::Channel;
use crate::error::CoorError;

/// The start of a fine-grained personal access token of GitHub. A classic
/// token has the rights of its owner on each repository, so it is refused.
const FINE_GRAINED: &str = "github_pat_";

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

fn fine_grained(value: &str) -> Result<Token, CoorError> {
    Token::new(value)
        .filter(|_| value.starts_with(FINE_GRAINED))
        .ok_or_else(|| {
            CoorError::Config(format!(
                "the GitHub token of a runner repository must be a fine-grained token ({FINE_GRAINED}...) for this one repository"
            ))
        })
}

/// Read the GitHub token for the runners of a channel. `None`: this settings
/// folder is not the one of the creating agent.
pub fn load_runner(home: &Path, channel: &Channel) -> Result<Option<Token>, CoorError> {
    if !home.join(CREDENTIALS_FILE).exists() {
        return Ok(None);
    }
    let (_, parsed) = read(home)?;
    parsed
        .runner_tokens
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(&channel.key()))
        .map(|(_, value)| fine_grained(value))
        .transpose()
}

/// Store the GitHub token for the runners of a channel.
pub fn store_runner(home: &Path, channel: &Channel, value: &str) -> Result<(), CoorError> {
    store_scoped(home, channel, None, &fine_grained(value)?, Table::Runner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_runner_token_is_for_one_channel_and_stays_beside_the_other_credentials() {
        let home = std::env::temp_dir().join(format!("coor-runner-token-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let (one, two) = (
            Channel::parse("Example/One").unwrap(),
            Channel::parse("example/two").unwrap(),
        );
        let broker = crate::endpoint::Endpoint::parse("https://broker.example").unwrap();
        assert_eq!(load_runner(&home, &one).unwrap(), None);
        super::super::store_channel(&home, &one, &broker, &Token::new("FAKE-agent").unwrap())
            .unwrap();
        // Made here from parts: no text in the form of a token is in the source.
        let value = format!("{FINE_GRAINED}FAKE_{}", "a".repeat(24));
        store_runner(&home, &one, &value).unwrap();
        // A later login keeps the runner token.
        super::super::store_channel(&home, &two, &broker, &Token::new("FAKE-other").unwrap())
            .unwrap();
        assert_eq!(load_runner(&home, &one).unwrap(), Token::new(&value));
        assert_eq!(load_runner(&home, &two).unwrap(), None);
        assert_eq!(
            super::super::load_channel(&home, &one, &broker).unwrap(),
            Token::new("FAKE-agent").unwrap()
        );
        for bad in ["", "ghp_FAKE", "FAKE"] {
            let err = store_runner(&home, &one, bad).unwrap_err();
            assert!(!err.to_string().contains("FAKE"), "{err}");
        }
        std::fs::remove_dir_all(home).unwrap();
    }
}
